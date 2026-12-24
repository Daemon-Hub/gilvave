use gilvave_core::{
    dto::ws::ServerSend,
    error::{ErrorCode, ErrorInfo},
    ids::{ChannelId, MessageId, ServerId},
};
use std::sync::atomic::Ordering;

use super::{IS_LISTENING, LISTENER_GEN, SENDER, WsService};

async fn send_command(payload: ServerSend) -> Result<(), ErrorInfo> {
    let sender_ptr = SENDER.lock().await;
    match sender_ptr.as_ref() {
        Some(sender) => sender
            .unbounded_send(payload)
            .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
        None => Err(ErrorInfo::from_code(
            ErrorCode::GatewayNotInitialized,
            "WebSocket sender not initialized".to_string(),
        )),
    }
}

impl WsService {
    pub async fn stop_and_reset() {
        LISTENER_GEN.fetch_add(1, Ordering::SeqCst);
        IS_LISTENING.store(false, Ordering::SeqCst);
        let mut sender_guard = SENDER.lock().await;
        if let Some(sender) = sender_guard.take() {
            sender.close_channel();
        }
    }

    pub async fn join_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] join_channel called: channel_id={channel_id}").into(),
        );
        match send_command(ServerSend::JoinChannel { channel_id }).await {
            Ok(()) => {
                web_sys::console::log_1(&"[WS SERVICE] unbounded_send JoinChannel OK".into());
                Ok(())
            }
            Err(err) => {
                web_sys::console::error_1(
                    &format!("[WS SERVICE] join_channel ERR: {}", err.message()).into(),
                );
                Err(err)
            }
        }
    }

    pub async fn left_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] left_channel called: channel_id={channel_id}").into(),
        );
        send_command(ServerSend::LeftChannel { channel_id }).await
    }

    pub async fn server_online(server_id: ServerId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] server_online called: server_id={server_id}").into(),
        );
        send_command(ServerSend::ServerOnline { server_id }).await
    }

    pub async fn join_voice_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] join_voice_channel: channel_id={channel_id}").into(),
        );
        send_command(ServerSend::JoinVoiceChannel { channel_id }).await
    }

    pub async fn resume_voice_channel(
        channel_id: ChannelId,
        session_epoch: u64,
    ) -> Result<(), ErrorInfo> {
        send_command(ServerSend::ResumeVoiceChannel {
            channel_id,
            session_epoch,
        })
        .await
    }

    pub async fn update_voice_stream_quality(
        channel_id: ChannelId,
        track_kind: gilvave_core::dto::voice::VoiceVideoTrackKind,
        quality: gilvave_core::dto::voice::VideoStreamQuality,
    ) -> Result<(), ErrorInfo> {
        send_command(ServerSend::VoiceStreamQualityUpdate {
            channel_id,
            track_kind,
            quality,
        })
        .await
    }

    pub async fn left_voice_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] left_voice_channel: channel_id={channel_id}").into(),
        );
        send_command(ServerSend::LeftVoiceChannel { channel_id }).await
    }

    pub async fn update_voice_state(
        channel_id: ChannelId,
        is_muted: bool,
        is_deafened: bool,
    ) -> Result<(), ErrorInfo> {
        send_command(ServerSend::VoiceStateUpdate {
            channel_id,
            is_muted,
            is_deafened,
        })
        .await
    }

    pub async fn send_voice_signal(
        channel_id: ChannelId,
        signal: gilvave_core::dto::voice::VoiceSignalData,
    ) -> Result<(), ErrorInfo> {
        send_command(ServerSend::VoiceSignal { channel_id, signal }).await
    }

    pub async fn send_voice_speaking(
        channel_id: ChannelId,
        is_speaking: bool,
    ) -> Result<(), ErrorInfo> {
        send_command(ServerSend::VoiceSpeaking {
            channel_id,
            is_speaking,
        })
        .await
    }

    pub async fn update_voice_video_state(
        channel_id: ChannelId,
        is_camera_on: bool,
        is_screen_sharing: bool,
    ) -> Result<(), ErrorInfo> {
        send_command(ServerSend::VoiceVideoState {
            channel_id,
            is_camera_on,
            is_screen_sharing,
        })
        .await
    }

    pub async fn message_create(
        channel_id: ChannelId,
        content: String,
        reply_to_id: Option<MessageId>,
        forwarded_from: Option<serde_json::Value>,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!(
                "[WS SERVICE] message_create called: channel_id={channel_id}, content={content}, reply_to={reply_to_id:?}"
            )
            .into(),
        );
        match send_command(ServerSend::MessageCreate {
            channel_id,
            content,
            reply_to_id,
            forwarded_from,
        })
        .await
        {
            Ok(()) => {
                web_sys::console::log_1(&"[WS SERVICE] unbounded_send MessageCreate OK".into());
                Ok(())
            }
            Err(err) => {
                web_sys::console::error_1(
                    &format!("[WS SERVICE] message_create ERR: {}", err.message()).into(),
                );
                Err(err)
            }
        }
    }

    pub async fn check_direct_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] check_direct_channel called: channel_id={channel_id}").into(),
        );
        send_command(ServerSend::CheckDirectChannel { channel_id }).await
    }

    pub async fn init_direct_by_message(
        channel_id: ChannelId,
        content: String,
        reply_to_id: Option<MessageId>,
        forwarded_from: Option<serde_json::Value>,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!(
                "[WS SERVICE] init_direct_by_message called: channel_id={channel_id}, content={content}"
            )
            .into(),
        );
        send_command(ServerSend::InitDirectByMessage {
            channel_id,
            content,
            reply_to_id,
            forwarded_from,
        })
        .await
    }

    pub async fn message_update(
        channel_id: ChannelId,
        message_id: MessageId,
        content: String,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!(
                "[WS SERVICE] message_update called: channel_id={channel_id}, message_id={message_id}, content={content}"
            )
            .into(),
        );
        send_command(ServerSend::MessageUpdate {
            channel_id,
            message_id,
            content,
        })
        .await
    }

    pub async fn message_delete(
        channel_id: ChannelId,
        message_id: MessageId,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!(
                "[WS SERVICE] message_delete called: channel_id={channel_id}, message_id={message_id}"
            )
            .into(),
        );
        send_command(ServerSend::MessageDelete {
            channel_id,
            message_id,
        })
        .await
    }

    pub async fn clear_channel_messages(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        send_command(ServerSend::ClearChannelMessages { channel_id }).await
    }

    pub async fn channel_history_before(
        channel_id: ChannelId,
        timestamp: time::OffsetDateTime,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] channel_history_before called: channel_id={channel_id}").into(),
        );
        send_command(ServerSend::ChannelHistoryBefore {
            channel_id,
            timestamp,
        })
        .await
    }

    pub async fn channel_history_after(
        channel_id: ChannelId,
        timestamp: time::OffsetDateTime,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] channel_history_after called: channel_id={channel_id}").into(),
        );
        send_command(ServerSend::ChannelHistoryAfter {
            channel_id,
            timestamp,
        })
        .await
    }
}
