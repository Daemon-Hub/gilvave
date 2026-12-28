use futures_channel::mpsc::unbounded;
use futures_util::{SinkExt, StreamExt};
use gilvave_core::{
    dto::{
        command::{CommandArgs, CommandResponse, CommandResult},
        ws::ServerSend,
    },
    error::ErrorInfo,
    settings::BASE_WS_URL,
};
use std::sync::atomic::Ordering;
use ws_stream_wasm::{WsMessage, WsMeta};

use crate::{
    gateway::handler::{ConnectionEvent, GatewayEvent, dispatch_gateway_event, handle},
    utils::invoke_command,
};

use super::{IS_LISTENING, LISTENER_GEN, SENDER, WsService};

impl WsService {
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
                let token = token.trim();
                let protocols = (!token.is_empty()).then(|| vec!["gilvave", token]);

                {
                    let mut state_sender = SENDER.lock().await;
                    if LISTENER_GEN.load(Ordering::SeqCst) != my_gen {
                        break;
                    }
                    *state_sender = None;
                }

                #[cfg(debug_assertions)]
                web_sys::console::log_1(&"[WS SERVICE] connecting...".into());

                match WsMeta::connect(BASE_WS_URL, protocols).await {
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
                            if LISTENER_GEN.load(Ordering::SeqCst) != my_gen {
                                break;
                            }
                            *state_sender = Some(sender);
                        }

                        dispatch_gateway_event(GatewayEvent::Connection(
                            ConnectionEvent::Connected,
                        ));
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
                            // A previous session can finish closing after a new login.
                            if LISTENER_GEN.load(Ordering::SeqCst) != my_gen {
                                break;
                            }
                            if let Some(s) = state_sender.take() {
                                s.close_channel();
                            }
                        }
                        if !IS_LISTENING.load(Ordering::SeqCst)
                            || LISTENER_GEN.load(Ordering::SeqCst) != my_gen
                        {
                            break;
                        }

                        dispatch_gateway_event(GatewayEvent::Connection(
                            ConnectionEvent::Disconnected,
                        ));
                        let _ = crate::http::api::Api::update_tokens().await;
                        gloo_timers::future::sleep(core::time::Duration::from_millis(1000)).await;
                    }
                    Err(e) => {
                        if !IS_LISTENING.load(Ordering::SeqCst)
                            || LISTENER_GEN.load(Ordering::SeqCst) != my_gen
                        {
                            break;
                        }
                        dispatch_gateway_event(GatewayEvent::Connection(
                            ConnectionEvent::Disconnected,
                        ));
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
