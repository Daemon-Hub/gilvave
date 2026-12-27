use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gilvave_core::uuid::Uuid;
use std::{
    cell::RefCell,
    sync::{Arc, LazyLock, Mutex},
};

use gilvave_core::{
    dto::{
        messages::MessageView,
        voice::{
            VideoCodecPreference, VideoStreamQuality, VoiceParticipantView, VoiceSignalData,
            VoiceVideoTrackKind,
        },
        ws::ServerRecieve,
    },
    ids::{ChannelId, MessageId, ServerId, UserId},
};

#[derive(Debug)]
pub enum ChatEvent {
    Connected,
    Disconnected,
    DirectChannelStatus {
        channel_id: ChannelId,
        exists: bool,
    },
    MessageNew(MessageView),
    MessageUpdate(MessageView),
    MessageDelete {
        channel_id: ChannelId,
        message_id: MessageId,
    },
    ChannelMessagesCleared {
        channel_id: ChannelId,
    },
    MessageAccepted {
        channel_id: ChannelId,
        client_id: MessageId,
        message_id: MessageId,
        created_at: time::OffsetDateTime,
    },
    MessageRejected {
        channel_id: ChannelId,
        client_id: MessageId,
    },
    HistoryPage {
        channel_id: ChannelId,
        request_id: Uuid,
        messages: Vec<MessageView>,
        has_more: bool,
        has_newer: bool,
    },
    HistoryFailed {
        channel_id: ChannelId,
        request_id: Uuid,
    },
}

// Only the active text channel or DM owns a feed. Move pages straight into that
// receiver instead of cloning the entire history for every presence/voice listener.
thread_local! {
    static CHAT: RefCell<Option<UnboundedSender<ChatEvent>>> = const { RefCell::new(None) };
}

pub fn subscribe_chat_events() -> UnboundedReceiver<ChatEvent> {
    let (tx, rx) = unbounded();
    CHAT.set(Some(tx));
    rx
}

fn dispatch_chat_event(event: ChatEvent) {
    CHAT.with_borrow(|sender| {
        if let Some(sender) = sender {
            let _ = sender.unbounded_send(event);
        }
    });
}

#[derive(Clone, Debug)]
pub enum GatewayEvent {
    Connected,
    Disconnected,
    ServerOnline {
        server_id: ServerId,
        online_users: Vec<UserId>,
    },
    UserOnline {
        user_id: UserId,
    },
    UserOffline {
        user_id: UserId,
    },
    VoiceRoomJoined {
        channel_id: ChannelId,
        participants: Vec<VoiceParticipantView>,
    },
    VoiceParticipantJoined {
        channel_id: ChannelId,
        participant: VoiceParticipantView,
    },
    VoiceParticipantLeft {
        channel_id: ChannelId,
        user_id: UserId,
    },
    VoiceCallMoved {
        channel_id: ChannelId,
    },
    VoiceStateUpdate {
        channel_id: ChannelId,
        user_id: UserId,
        is_muted: bool,
        is_deafened: bool,
    },
    VoiceSignal {
        channel_id: ChannelId,
        signal: VoiceSignalData,
    },
    VoiceSpeaking {
        channel_id: ChannelId,
        user_id: UserId,
        is_speaking: bool,
    },
    VoiceVideoState {
        channel_id: ChannelId,
        user_id: UserId,
        is_camera_on: bool,
        is_screen_sharing: bool,
    },
    VoiceTrackCodec {
        channel_id: ChannelId,
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        codec: VideoCodecPreference,
    },
    VoiceStreamQualityUpdate {
        channel_id: ChannelId,
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    },
    VoiceRoomReassigned {
        channel_id: ChannelId,
    },
}

static SUBSCRIBERS: LazyLock<Arc<Mutex<Vec<UnboundedSender<GatewayEvent>>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(Vec::new())));

pub fn subscribe_gateway_events() -> UnboundedReceiver<GatewayEvent> {
    let (tx, rx) = unbounded();
    if let Ok(mut subs) = SUBSCRIBERS.lock() {
        subs.push(tx);
    }
    rx
}

pub fn dispatch_gateway_event(event: GatewayEvent) {
    match event {
        GatewayEvent::Connected => dispatch_chat_event(ChatEvent::Connected),
        GatewayEvent::Disconnected => dispatch_chat_event(ChatEvent::Disconnected),
        _ => {}
    }
    if let Ok(mut subs) = SUBSCRIBERS.lock() {
        subs.retain(|tx| tx.unbounded_send(event.clone()).is_ok());
    }
}

pub async fn handle(text: &str) {
    match serde_json::from_str::<ServerRecieve>(text) {
        Ok(msg) => match msg {
            ServerRecieve::HeartbeatAck => {
                web_sys::console::log_1(&"[WS] HeartbeatAck".into());
            }
            ServerRecieve::Hello => {
                web_sys::console::log_1(&"[WS] Hello received".into());
            }
            ServerRecieve::Error { message } => {
                web_sys::console::error_1(&format!("[WS] Server error: {message}").into());
            }
            ServerRecieve::JoinSuccess => {
                web_sys::console::log_1(&"[WS] JoinSuccess received".into());
            }
            ServerRecieve::DirectChannelStatus { channel_id, exists } => {
                dispatch_chat_event(ChatEvent::DirectChannelStatus { channel_id, exists });
            }
            ServerRecieve::MessageAccepted {
                channel_id,
                client_id,
                message_id,
                created_at,
            } => {
                dispatch_chat_event(ChatEvent::MessageAccepted {
                    channel_id,
                    client_id,
                    message_id,
                    created_at,
                });
            }
            ServerRecieve::MessageRejected {
                channel_id,
                client_id,
            } => {
                dispatch_chat_event(ChatEvent::MessageRejected {
                    channel_id,
                    client_id,
                });
            }
            ServerRecieve::MessageNew(message_view) => {
                #[cfg(target_arch = "wasm32")]
                if crate::utils::is_tauri() {
                    crate::cache::CacheService::save_cached_message(message_view.clone());
                }
                dispatch_chat_event(ChatEvent::MessageNew(message_view));
            }
            ServerRecieve::MessageUpdate(message_view) => {
                #[cfg(target_arch = "wasm32")]
                if crate::utils::is_tauri() {
                    crate::cache::CacheService::save_cached_message(message_view.clone());
                }
                dispatch_chat_event(ChatEvent::MessageUpdate(message_view));
            }
            ServerRecieve::MessageDelete {
                channel_id,
                message_id,
            } => {
                #[cfg(target_arch = "wasm32")]
                if crate::utils::is_tauri() {
                    crate::cache::CacheService::delete_cached_message(message_id);
                }
                dispatch_chat_event(ChatEvent::MessageDelete {
                    channel_id,
                    message_id,
                });
            }
            ServerRecieve::ChannelMessagesCleared { channel_id } => {
                #[cfg(target_arch = "wasm32")]
                if crate::utils::is_tauri() {
                    crate::cache::CacheService::clear_cached_messages(channel_id);
                }
                dispatch_chat_event(ChatEvent::ChannelMessagesCleared { channel_id });
            }
            ServerRecieve::ChannelHistoryPage {
                channel_id,
                request_id,
                messages,
                has_more,
                has_newer,
            } => {
                dispatch_chat_event(ChatEvent::HistoryPage {
                    channel_id,
                    request_id,
                    messages,
                    has_more,
                    has_newer,
                });
            }
            ServerRecieve::ChannelHistoryFailed {
                channel_id,
                request_id,
            } => {
                dispatch_chat_event(ChatEvent::HistoryFailed {
                    channel_id,
                    request_id,
                });
            }
            // A legacy array cannot be attributed to a channel after switching or reconnecting.
            ServerRecieve::ChannelHistoryBefore(_) | ServerRecieve::ChannelHistoryAfter(_) => {}
            ServerRecieve::ServerOnline {
                server_id,
                online_users,
            } => {
                web_sys::console::log_1(
                    &format!(
                        "[WS] ServerOnline received for server_id={server_id}, count={}",
                        online_users.len()
                    )
                    .into(),
                );
                dispatch_gateway_event(GatewayEvent::ServerOnline {
                    server_id,
                    online_users,
                });
            }
            ServerRecieve::UserOnline { user_id } => {
                web_sys::console::log_1(&format!("[WS] UserOnline received: {user_id}").into());
                dispatch_gateway_event(GatewayEvent::UserOnline { user_id });
            }
            ServerRecieve::UserOffline { user_id } => {
                web_sys::console::log_1(&format!("[WS] UserOffline received: {user_id}").into());
                dispatch_gateway_event(GatewayEvent::UserOffline { user_id });
            }
            ServerRecieve::VoiceRoomJoined {
                channel_id,
                participants,
            } => {
                web_sys::console::log_1(
                    &format!(
                        "[WS] VoiceRoomJoined received for channel_id={channel_id}, count={}",
                        participants.len()
                    )
                    .into(),
                );
                dispatch_gateway_event(GatewayEvent::VoiceRoomJoined {
                    channel_id,
                    participants,
                });
            }
            ServerRecieve::VoiceParticipantJoined {
                channel_id,
                participant,
            } => {
                web_sys::console::log_1(
                    &format!(
                        "[WS] VoiceParticipantJoined received for channel_id={channel_id}, user_id={}",
                        participant.user_id
                    )
                    .into(),
                );
                dispatch_gateway_event(GatewayEvent::VoiceParticipantJoined {
                    channel_id,
                    participant,
                });
            }
            ServerRecieve::VoiceParticipantLeft {
                channel_id,
                user_id,
            } => {
                web_sys::console::log_1(
                    &format!(
                        "[WS] VoiceParticipantLeft received for channel_id={channel_id}, user_id={user_id}"
                    )
                    .into(),
                );
                dispatch_gateway_event(GatewayEvent::VoiceParticipantLeft {
                    channel_id,
                    user_id,
                });
            }
            ServerRecieve::VoiceCallMoved { channel_id } => {
                dispatch_gateway_event(GatewayEvent::VoiceCallMoved { channel_id });
            }
            ServerRecieve::VoiceStateUpdate {
                channel_id,
                user_id,
                is_muted,
                is_deafened,
            } => {
                web_sys::console::log_1(
                    &format!(
                        "[WS] VoiceStateUpdate received: channel_id={channel_id}, user_id={user_id}, muted={is_muted}, deafened={is_deafened}"
                    )
                    .into(),
                );
                dispatch_gateway_event(GatewayEvent::VoiceStateUpdate {
                    channel_id,
                    user_id,
                    is_muted,
                    is_deafened,
                });
            }
            ServerRecieve::VoiceSignal { channel_id, signal } => {
                web_sys::console::log_1(
                    &format!("[WS] VoiceSignal received for channel_id={channel_id}").into(),
                );
                dispatch_gateway_event(GatewayEvent::VoiceSignal { channel_id, signal });
            }
            ServerRecieve::VoiceSpeaking {
                channel_id,
                user_id,
                is_speaking,
            } => {
                dispatch_gateway_event(GatewayEvent::VoiceSpeaking {
                    channel_id,
                    user_id,
                    is_speaking,
                });
            }
            ServerRecieve::VoiceVideoState {
                channel_id,
                user_id,
                is_camera_on,
                is_screen_sharing,
            } => {
                dispatch_gateway_event(GatewayEvent::VoiceVideoState {
                    channel_id,
                    user_id,
                    is_camera_on,
                    is_screen_sharing,
                });
            }
            ServerRecieve::VoiceTrackCodec {
                channel_id,
                user_id,
                track_kind,
                codec,
            } => {
                dispatch_gateway_event(GatewayEvent::VoiceTrackCodec {
                    channel_id,
                    user_id,
                    track_kind,
                    codec,
                });
            }
            ServerRecieve::VoiceStreamQualityUpdate {
                channel_id,
                user_id,
                track_kind,
                quality,
            } => {
                dispatch_gateway_event(GatewayEvent::VoiceStreamQualityUpdate {
                    channel_id,
                    user_id,
                    track_kind,
                    quality,
                });
            }
            ServerRecieve::VoiceRoomReassigned { channel_id } => {
                dispatch_gateway_event(GatewayEvent::VoiceRoomReassigned { channel_id });
            }
            ServerRecieve::VoiceIceServers { ice_servers } => {
                crate::voice::VoiceManager::set_ice_servers(ice_servers);
            }
        },
        Err(e) => {
            web_sys::console::error_1(&format!("[WS] parse ServerRecieve error: {e}").into());
        }
    }
}
