use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gilvave_core::uuid::Uuid;
use std::cell::RefCell;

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
    Connection(ConnectionEvent),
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

// The app, signed-in workspace and current chat each own one receiver. Keep large
// presence lists, voice payloads and history pages out of the other queues.
thread_local! {
    static CHAT: RefCell<Option<UnboundedSender<ChatEvent>>> = const { RefCell::new(None) };
    static WORKSPACE: RefCell<Option<UnboundedSender<GatewayEvent>>> = const { RefCell::new(None) };
    static CONNECTION: RefCell<Option<UnboundedSender<ConnectionEvent>>> = const { RefCell::new(None) };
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionEvent {
    Connected,
    Disconnected,
}

#[derive(Debug)]
pub enum GatewayEvent {
    Connection(ConnectionEvent),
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

pub fn subscribe_connection_events() -> UnboundedReceiver<ConnectionEvent> {
    let (tx, rx) = unbounded();
    CONNECTION.set(Some(tx));
    rx
}

pub fn subscribe_gateway_events() -> UnboundedReceiver<GatewayEvent> {
    let (tx, rx) = unbounded();
    WORKSPACE.set(Some(tx));
    rx
}

pub fn dispatch_gateway_event(event: GatewayEvent) {
    if let GatewayEvent::Connection(change) = event {
        dispatch_chat_event(ChatEvent::Connection(change));
        CONNECTION.with_borrow(|sender| {
            if let Some(sender) = sender {
                let _ = sender.unbounded_send(change);
            }
        });
    }
    WORKSPACE.with_borrow(|sender| {
        if let Some(sender) = sender {
            let _ = sender.unbounded_send(event);
        }
    });
}

pub async fn handle(text: &str) {
    match serde_json::from_str::<ServerRecieve>(text) {
        Ok(msg) => match msg {
            ServerRecieve::HeartbeatAck => {
                #[cfg(debug_assertions)]
                web_sys::console::log_1(&"[WS] HeartbeatAck".into());
            }
            ServerRecieve::Hello => {
                #[cfg(debug_assertions)]
                web_sys::console::log_1(&"[WS] Hello received".into());
            }
            ServerRecieve::Error { message } => {
                web_sys::console::error_1(&format!("[WS] Server error: {message}").into());
            }
            ServerRecieve::JoinSuccess => {
                #[cfg(debug_assertions)]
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
                #[cfg(debug_assertions)]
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
                #[cfg(debug_assertions)]
                web_sys::console::log_1(&format!("[WS] UserOnline received: {user_id}").into());
                dispatch_gateway_event(GatewayEvent::UserOnline { user_id });
            }
            ServerRecieve::UserOffline { user_id } => {
                #[cfg(debug_assertions)]
                web_sys::console::log_1(&format!("[WS] UserOffline received: {user_id}").into());
                dispatch_gateway_event(GatewayEvent::UserOffline { user_id });
            }
            ServerRecieve::VoiceRoomJoined {
                channel_id,
                participants,
            } => {
                #[cfg(debug_assertions)]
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
                #[cfg(debug_assertions)]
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
                #[cfg(debug_assertions)]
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
                #[cfg(debug_assertions)]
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
                #[cfg(debug_assertions)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_session_replaces_the_previous_receiver_and_only_shares_connection_changes() {
        let mut app = subscribe_connection_events();
        let mut previous = subscribe_gateway_events();
        let mut signed_in = subscribe_gateway_events();
        let mut chat = subscribe_chat_events();
        let id = UserId::new();
        dispatch_gateway_event(GatewayEvent::UserOnline { user_id: id });
        assert!(previous.try_recv().is_err());
        assert!(
            matches!(signed_in.try_recv(), Ok(GatewayEvent::UserOnline { user_id }) if user_id == id)
        );
        assert!(app.try_recv().is_err());
        assert!(chat.try_recv().is_err());
        for change in [ConnectionEvent::Disconnected, ConnectionEvent::Connected] {
            dispatch_gateway_event(GatewayEvent::Connection(change));
            assert!(matches!(app.try_recv(), Ok(received) if received == change));
            assert!(
                matches!(chat.try_recv(), Ok(ChatEvent::Connection(received)) if received == change)
            );
            assert!(
                matches!(signed_in.try_recv(), Ok(GatewayEvent::Connection(received)) if received == change)
            );
        }
    }
}
