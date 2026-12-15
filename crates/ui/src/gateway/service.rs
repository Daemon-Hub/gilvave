use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::{SinkExt, StreamExt, lock::Mutex};
use gilvave_core::{
    dto::{
        command::{CommandArgs, CommandResponse, CommandResult},
        ws::ServerSend,
    },
    error::{ErrorCode, ErrorInfo},
    ids::{ChannelId, MessageId, ServerId},
    settings::BASE_WS_URL,
};
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use ws_stream_wasm::{WsMessage, WsMeta};

use crate::{
    gateway::handler::{GatewayEvent, dispatch_gateway_event, handle},
    utils::invoke_command,
};

static IS_LISTENING: AtomicBool = AtomicBool::new(false);
static LISTENER_GEN: AtomicU64 = AtomicU64::new(0);
static SENDER: LazyLock<Arc<Mutex<Option<UnboundedSender<ServerSend>>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(None)));

pub struct WsService;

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
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => match sender.unbounded_send(ServerSend::JoinChannel { channel_id }) {
                Ok(_) => {
                    web_sys::console::log_1(&"[WS SERVICE] unbounded_send JoinChannel OK".into());
                    Ok(())
                }
                Err(e) => {
                    web_sys::console::error_1(
                        &format!("[WS SERVICE] unbounded_send JoinChannel ERR: {e}").into(),
                    );
                    Err(ErrorInfo::from_code(
                        ErrorCode::GatewaySendFailed,
                        e.to_string(),
                    ))
                }
            },
            None => {
                web_sys::console::error_1(&"[WS SERVICE] join_channel: SENDER is None!".into());
                Err(ErrorInfo::from_code(
                    ErrorCode::GatewayNotInitialized,
                    "WebSocket sender not initialized".to_string(),
                ))
            }
        }
    }

    pub async fn left_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] left_channel called: channel_id={channel_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::LeftChannel { channel_id })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn server_online(server_id: ServerId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] server_online called: server_id={server_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::ServerOnline { server_id })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    // ─── VOICE CALL SIGNALING (WS) ───────────────────────────────────────────

    pub async fn join_voice_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] join_voice_channel: channel_id={channel_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::JoinVoiceChannel { channel_id })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn resume_voice_channel(
        channel_id: ChannelId,
        session_epoch: u64,
    ) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::ResumeVoiceChannel {
                    channel_id,
                    session_epoch,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn update_voice_stream_quality(
        channel_id: ChannelId,
        track_kind: gilvave_core::dto::voice::VoiceVideoTrackKind,
        quality: gilvave_core::dto::voice::VideoStreamQuality,
    ) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::VoiceStreamQualityUpdate {
                    channel_id,
                    track_kind,
                    quality,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn left_voice_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] left_voice_channel: channel_id={channel_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::LeftVoiceChannel { channel_id })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn update_voice_state(
        channel_id: ChannelId,
        is_muted: bool,
        is_deafened: bool,
    ) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::VoiceStateUpdate {
                    channel_id,
                    is_muted,
                    is_deafened,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn send_voice_signal(
        channel_id: ChannelId,
        signal: gilvave_core::dto::voice::VoiceSignalData,
    ) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::VoiceSignal { channel_id, signal })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn send_voice_speaking(
        channel_id: ChannelId,
        is_speaking: bool,
    ) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::VoiceSpeaking {
                    channel_id,
                    is_speaking,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn update_voice_video_state(
        channel_id: ChannelId,
        is_camera_on: bool,
        is_screen_sharing: bool,
    ) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::VoiceVideoState {
                    channel_id,
                    is_camera_on,
                    is_screen_sharing,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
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
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => {
                match sender.unbounded_send(ServerSend::MessageCreate {
                    channel_id,
                    content,
                    reply_to_id,
                    forwarded_from,
                }) {
                    Ok(_) => {
                        web_sys::console::log_1(
                            &"[WS SERVICE] unbounded_send MessageCreate OK".into(),
                        );
                        Ok(())
                    }
                    Err(e) => {
                        web_sys::console::error_1(
                            &format!("[WS SERVICE] unbounded_send MessageCreate ERR: {e}").into(),
                        );
                        Err(ErrorInfo::from_code(
                            ErrorCode::GatewaySendFailed,
                            e.to_string(),
                        ))
                    }
                }
            }
            None => {
                web_sys::console::error_1(&"[WS SERVICE] message_create: SENDER is None!".into());
                Err(ErrorInfo::from_code(
                    ErrorCode::GatewayNotInitialized,
                    "WebSocket sender not initialized".to_string(),
                ))
            }
        }
    }

    pub async fn check_direct_channel(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] check_direct_channel called: channel_id={channel_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => {
                match sender.unbounded_send(ServerSend::CheckDirectChannel { channel_id }) {
                    Ok(_) => Ok(()),
                    Err(e) => Err(ErrorInfo::from_code(
                        ErrorCode::GatewaySendFailed,
                        e.to_string(),
                    )),
                }
            }
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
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
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => {
                match sender.unbounded_send(ServerSend::InitDirectByMessage {
                    channel_id,
                    content,
                    reply_to_id,
                    forwarded_from,
                }) {
                    Ok(_) => Ok(()),
                    Err(e) => Err(ErrorInfo::from_code(
                        ErrorCode::GatewaySendFailed,
                        e.to_string(),
                    )),
                }
            }
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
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
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::MessageUpdate {
                    channel_id,
                    message_id,
                    content,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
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
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::MessageDelete {
                    channel_id,
                    message_id,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn clear_channel_messages(channel_id: ChannelId) -> Result<(), ErrorInfo> {
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::ClearChannelMessages { channel_id })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn channel_history_before(
        channel_id: ChannelId,
        timestamp: time::OffsetDateTime,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] channel_history_before called: channel_id={channel_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::ChannelHistoryBefore {
                    channel_id,
                    timestamp,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn channel_history_after(
        channel_id: ChannelId,
        timestamp: time::OffsetDateTime,
    ) -> Result<(), ErrorInfo> {
        web_sys::console::log_1(
            &format!("[WS SERVICE] channel_history_after called: channel_id={channel_id}").into(),
        );
        let sender_ptr = SENDER.lock().await;
        match sender_ptr.as_ref() {
            Some(sender) => sender
                .unbounded_send(ServerSend::ChannelHistoryAfter {
                    channel_id,
                    timestamp,
                })
                .map_err(|e| ErrorInfo::from_code(ErrorCode::GatewaySendFailed, e.to_string())),
            None => Err(ErrorInfo::from_code(
                ErrorCode::GatewayNotInitialized,
                "WebSocket sender not initialized".to_string(),
            )),
        }
    }

    pub async fn listen_web_socket() -> Result<bool, ErrorInfo> {
        if IS_LISTENING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(true);
        }

        let my_gen = LISTENER_GEN.load(Ordering::SeqCst);
        wasm_bindgen_futures::spawn_local(async move {
            let mut retry_delay_secs = 2u64;

            loop {
                if !IS_LISTENING.load(Ordering::SeqCst)
                    || LISTENER_GEN.load(Ordering::SeqCst) != my_gen
                {
                    break;
                }

                let token = match invoke_command(CommandArgs::GetAccessToken.to_json()).await {
                    CommandResult::Ok(CommandResponse::GetAccessToken(t)) => t,
                    _ => String::new(),
                };
                let ws_url = if token.is_empty() {
                    BASE_WS_URL.to_string()
                } else {
                    format!("{BASE_WS_URL}?token={token}")
                };

                {
                    let mut state_sender = SENDER.lock().await;
                    *state_sender = None;
                }

                #[cfg(debug_assertions)]
                web_sys::console::log_1(&"[WS SERVICE] connecting...".into());

                match WsMeta::connect(&ws_url, None).await {
                    Ok((_meta, ws_stream)) => {
                        if !IS_LISTENING.load(Ordering::SeqCst)
                            || LISTENER_GEN.load(Ordering::SeqCst) != my_gen
                        {
                            break;
                        }

                        retry_delay_secs = 2;
                        let (sender, mut receiver) = unbounded::<ServerSend>();
                        let heartbeat_sender = sender.clone();
                        {
                            let mut state_sender = SENDER.lock().await;
                            *state_sender = Some(sender);
                        }

                        dispatch_gateway_event(GatewayEvent::Connected);
                        let (mut ws_sender, mut ws_receiver) = ws_stream.split();

                        let receive_task = async {
                            while let Some(msg) = ws_receiver.next().await {
                                if LISTENER_GEN.load(Ordering::SeqCst) != my_gen {
                                    break;
                                }
                                match msg {
                                    WsMessage::Text(text) => {
                                        handle(&text).await;
                                    }
                                    WsMessage::Binary(_bin) => {}
                                }
                            }
                        };

                        let send_task = async {
                            while let Some(msg) = receiver.next().await {
                                match serde_json::to_string(&msg) {
                                    Ok(json) => {
                                        if let Err(e) = ws_sender.send(WsMessage::Text(json)).await
                                        {
                                            web_sys::console::error_1(
                                                &format!("[WS SERVICE SEND ERR] {e:?}").into(),
                                            );
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        web_sys::console::error_1(
                                            &format!("[WS SERVICE JSON SERIALIZE ERR] {e:?}")
                                                .into(),
                                        );
                                    }
                                }
                            }
                        };

                        let heartbeat_task = async move {
                            loop {
                                gloo_timers::future::sleep(core::time::Duration::from_secs(20))
                                    .await;
                                if LISTENER_GEN.load(Ordering::SeqCst) != my_gen {
                                    break;
                                }
                                if heartbeat_sender
                                    .unbounded_send(ServerSend::Heartbeat)
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        };

                        let tasks: Vec<std::pin::Pin<Box<dyn futures_util::Future<Output = ()>>>> = vec![
                            Box::pin(receive_task),
                            Box::pin(send_task),
                            Box::pin(heartbeat_task),
                        ];
                        futures_util::future::select_all(tasks).await;

                        {
                            let mut state_sender = SENDER.lock().await;
                            if let Some(s) = state_sender.take() {
                                s.close_channel();
                            }
                        }
                        if !IS_LISTENING.load(Ordering::SeqCst)
                            || LISTENER_GEN.load(Ordering::SeqCst) != my_gen
                        {
                            break;
                        }

                        dispatch_gateway_event(GatewayEvent::Disconnected);
                        let _ = crate::http::api::Api::update_tokens().await;
                        gloo_timers::future::sleep(core::time::Duration::from_millis(1000)).await;
                    }
                    Err(e) => {
                        if !IS_LISTENING.load(Ordering::SeqCst)
                            || LISTENER_GEN.load(Ordering::SeqCst) != my_gen
                        {
                            break;
                        }
                        dispatch_gateway_event(GatewayEvent::Disconnected);
                        web_sys::console::error_1(
                            &format!(
                                "[WS SERVICE] WebSocket connection error: {e:?}. Retrying in {retry_delay_secs}s..."
                            )
                            .into(),
                        );
                        let _ = crate::http::api::Api::update_tokens().await;
                        gloo_timers::future::sleep(core::time::Duration::from_secs(
                            retry_delay_secs,
                        ))
                        .await;
                        retry_delay_secs = (retry_delay_secs * 2).min(15);
                    }
                }
            }

            if LISTENER_GEN.load(Ordering::SeqCst) == my_gen {
                IS_LISTENING.store(false, Ordering::SeqCst);
            }
        });

        Ok(true)
    }
}
