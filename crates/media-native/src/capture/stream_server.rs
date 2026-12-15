//! Token-authenticated localhost binary WebSocket stream server feeding WebCodecs in WebView2.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use futures_util::{SinkExt, StreamExt};
use gilvave_core::uuid::Uuid;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
    },
};

use crate::NativeMediaError;

/// Packet framing tags shared with `crates/ui/src/voice/native_stream_bridge.rs`.
pub const PACKET_VIDEO_ANNEX_B: u8 = 0x01;
pub const PACKET_AUDIO_PCM_F32: u8 = 0x02;
pub const PACKET_STREAM_ENDED: u8 = 0x03;

pub const END_REASON_TARGET_CLOSED: u8 = 1;
pub const END_REASON_STOPPED: u8 = 2;

#[derive(Clone)]
pub struct StreamServerSenders {
    pub video_tx: mpsc::Sender<Vec<u8>>,
    pub audio_tx: mpsc::Sender<Vec<u8>>,
    pub control_tx: mpsc::Sender<u8>,
    pub force_keyframe: Arc<AtomicBool>,
    pub latest_keyframe: Arc<Mutex<Option<Vec<u8>>>>,
}

pub struct NativeStreamServerHandle {
    pub ws_port: u16,
    pub auth_token: String,
    pub senders: StreamServerSenders,
    shutdown_tx: Option<oneshot::Sender<()>>,
    thread_handle: Option<std::thread::JoinHandle<()>>,
}

impl NativeStreamServerHandle {
    /// Starts the loopback server synchronously so the caller can immediately pass `ws_port`.
    pub fn start() -> Result<Self, NativeMediaError> {
        let auth_token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let (video_tx, video_rx) = mpsc::channel::<Vec<u8>>(4);
        let (audio_tx, audio_rx) = mpsc::channel::<Vec<u8>>(16);
        let (control_tx, control_rx) = mpsc::channel::<u8>(4);
        let force_keyframe = Arc::new(AtomicBool::new(true));
        let latest_keyframe = Arc::new(Mutex::new(None));

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<u16, String>>();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let token_clone = auth_token.clone();
        let keyframe_clone = Arc::clone(&force_keyframe);
        let latest_kf_clone = Arc::clone(&latest_keyframe);
        let thread_handle = std::thread::Builder::new()
            .name("gilvave-native-stream-ws".to_string())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(format!("Failed to build Tokio runtime: {err}")));
                        return;
                    }
                };

                rt.block_on(async move {
                    let listener = match TcpListener::bind("127.0.0.1:0").await {
                        Ok(l) => l,
                        Err(err) => {
                            let _ = ready_tx
                                .send(Err(format!("Failed to bind localhost WS stream: {err}")));
                            return;
                        }
                    };
                    let port = match listener.local_addr() {
                        Ok(addr) => addr.port(),
                        Err(err) => {
                            let _ =
                                ready_tx.send(Err(format!("Failed to query stream port: {err}")));
                            return;
                        }
                    };
                    if ready_tx.send(Ok(port)).is_err() {
                        return;
                    }

                    run_accept_loop(
                        listener,
                        &token_clone,
                        &keyframe_clone,
                        &latest_kf_clone,
                        StreamLoopChannels {
                            video_rx,
                            audio_rx,
                            control_rx,
                            shutdown_rx,
                        },
                    )
                    .await;
                });
            })
            .map_err(|err| {
                NativeMediaError::Internal(format!("Stream thread spawn failed: {err}"))
            })?;

        let ws_port = ready_rx
            .recv()
            .map_err(|_| NativeMediaError::Internal("Stream server exited before binding".into()))?
            .map_err(NativeMediaError::Internal)?;

        Ok(Self {
            ws_port,
            auth_token,
            senders: StreamServerSenders {
                video_tx,
                audio_tx,
                control_tx,
                force_keyframe,
                latest_keyframe,
            },
            shutdown_tx: Some(shutdown_tx),
            thread_handle: Some(thread_handle),
        })
    }

    pub fn stop(&mut self) {
        let _ = self.senders.control_tx.try_send(END_REASON_STOPPED);
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for NativeStreamServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[must_use]
pub fn encode_video_packet(
    is_keyframe: bool,
    width: u16,
    height: u16,
    timestamp_us: u64,
    annex_b: &[u8],
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(14 + annex_b.len());
    buf.push(PACKET_VIDEO_ANNEX_B);
    buf.push(u8::from(is_keyframe));
    buf.extend_from_slice(&width.to_le_bytes());
    buf.extend_from_slice(&height.to_le_bytes());
    buf.extend_from_slice(&timestamp_us.to_le_bytes());
    buf.extend_from_slice(annex_b);
    buf
}

#[must_use]
pub fn encode_audio_packet(
    channels: u8,
    sample_rate: u32,
    timestamp_us: u64,
    pcm_bytes: &[u8],
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(14 + pcm_bytes.len());
    buf.push(PACKET_AUDIO_PCM_F32);
    buf.push(channels);
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&timestamp_us.to_le_bytes());
    buf.extend_from_slice(pcm_bytes);
    buf
}

struct StreamLoopChannels {
    video_rx: mpsc::Receiver<Vec<u8>>,
    audio_rx: mpsc::Receiver<Vec<u8>>,
    control_rx: mpsc::Receiver<u8>,
    shutdown_rx: oneshot::Receiver<()>,
}

async fn run_accept_loop(
    listener: TcpListener,
    auth_token: &str,
    force_keyframe: &AtomicBool,
    latest_keyframe: &Mutex<Option<Vec<u8>>>,
    mut channels: StreamLoopChannels,
) {
    loop {
        let accepted = tokio::select! {
            biased;
            _ = &mut channels.shutdown_rx => return,
            maybe_end = channels.control_rx.recv() => {
                let _ = maybe_end;
                return;
            }
            res = listener.accept() => res,
        };

        let (stream, _) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                tracing::debug!(?err, "[MediaNative/StreamWS] Accept error");
                continue;
            }
        };

        let ws = match accept_authenticated_ws(stream, auth_token).await {
            Ok(ws) => ws,
            Err(err) => {
                tracing::debug!(?err, "[MediaNative/StreamWS] Handshake rejected or failed");
                continue;
            }
        };

        // Drain stale pre-connect packets so a newly attached client does not decode old delta frames.
        while channels.video_rx.try_recv().is_ok() {}
        while channels.audio_rx.try_recv().is_ok() {}

        let (mut ws_tx, _ws_rx) = ws.split();
        // Immediately flush cached IDR so even a 100% static window paints on connect.
        let cached_kf = latest_keyframe.lock().ok().and_then(|g| g.clone());
        if let Some(kf) = cached_kf
            && ws_tx.send(Message::Binary(kf.into())).await.is_err()
        {
            continue;
        }
        // Always follow with a fresh live IDR when the next compositor frame arrives.
        force_keyframe.store(true, Ordering::Release);

        loop {
            tokio::select! {
                biased;
                _ = &mut channels.shutdown_rx => {
                    let _ = ws_tx.send(Message::Binary(vec![PACKET_STREAM_ENDED, END_REASON_STOPPED].into())).await;
                    let _ = ws_tx.close().await;
                    return;
                }
                end_reason = channels.control_rx.recv() => {
                    let reason = end_reason.unwrap_or(END_REASON_STOPPED);
                    let _ = ws_tx.send(Message::Binary(vec![PACKET_STREAM_ENDED, reason].into())).await;
                    let _ = ws_tx.close().await;
                    return;
                }
                maybe_video = channels.video_rx.recv() => {
                    let Some(pkt) = maybe_video else { return; };
                    if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                        break;
                    }
                }
                maybe_audio = channels.audio_rx.recv() => {
                    let Some(pkt) = maybe_audio else { return; };
                    if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }
}

#[allow(clippy::result_large_err)]
async fn accept_authenticated_ws(
    stream: tokio::net::TcpStream,
    expected_token: &str,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    tokio_tungstenite::tungstenite::Error,
> {
    let expected = expected_token.to_string();
    accept_hdr_async(stream, move |req: &Request, resp: Response| {
        authorize_ws_handshake(req, resp, &expected)
    })
    .await
}

#[allow(clippy::result_large_err)]
fn authorize_ws_handshake(
    req: &Request,
    resp: Response,
    expected_token: &str,
) -> Result<Response, ErrorResponse> {
    let query = req.uri().query().unwrap_or("");
    let provided = extract_query_param(query, "token").unwrap_or("");
    if constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
        Ok(resp)
    } else {
        let mut err = ErrorResponse::new(Some("Unauthorized".to_string()));
        *err.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
        Err(err)
    }
}

fn extract_query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
