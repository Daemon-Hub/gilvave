use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use sycamore::prelude::Signal;
use web_sys::{AnalyserNode, AudioContext, MediaStream, MediaStreamAudioSourceNode};

use gilvave_core::ids::ChannelId;

use crate::gateway::service::WsService;

pub struct VadController {
    is_active: Arc<AtomicBool>,
    suppress_trailing_ws: Arc<AtomicBool>,
    source: MediaStreamAudioSourceNode,
    analyser: AnalyserNode,
    owned_audio_ctx: Option<AudioContext>,
}

impl VadController {
    pub fn start(
        stream: &MediaStream,
        channel_id: ChannelId,
        is_speaking_signal: Signal<bool>,
        is_muted_signal: Signal<bool>,
        shared_audio_ctx: Option<&AudioContext>,
    ) -> Result<Self, String> {
        let (audio_ctx, owned_audio_ctx) = match shared_audio_ctx {
            Some(ctx) => (ctx.clone(), None),
            None => {
                let ctx = AudioContext::new().map_err(|e| format!("{e:?}"))?;
                (ctx.clone(), Some(ctx))
            }
        };
        let _ = audio_ctx.resume();

        let source = audio_ctx
            .create_media_stream_source(stream)
            .map_err(|e| format!("{e:?}"))?;

        let analyser = audio_ctx.create_analyser().map_err(|e| format!("{e:?}"))?;
        analyser.set_fft_size(256);
        analyser.set_smoothing_time_constant(0.2);

        source
            .connect_with_audio_node(&analyser)
            .map_err(|e| format!("{e:?}"))?;

        let is_active = Arc::new(AtomicBool::new(true));
        let suppress_trailing_ws = Arc::new(AtomicBool::new(false));
        let active_flag = is_active.clone();
        let suppress_flag = suppress_trailing_ws.clone();
        let analyser_for_loop = analyser.clone();

        wasm_bindgen_futures::spawn_local(async move {
            vad_loop(
                analyser_for_loop,
                channel_id,
                is_speaking_signal,
                is_muted_signal,
                active_flag,
                suppress_flag,
            )
            .await;
        });

        Ok(Self {
            is_active,
            suppress_trailing_ws,
            source,
            analyser,
            owned_audio_ctx,
        })
    }

    pub fn stop(&self) {
        self.suppress_trailing_ws.store(true, Ordering::Relaxed);
        self.is_active.store(false, Ordering::Relaxed);
        let _ = self.source.disconnect();
        let _ = self.analyser.disconnect();
        if let Some(ref ctx) = self.owned_audio_ctx {
            let _ = ctx.close();
        }
    }
}

impl Drop for VadController {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn vad_loop(
    analyser: AnalyserNode,
    channel_id: ChannelId,
    is_speaking_signal: Signal<bool>,
    is_muted_signal: Signal<bool>,
    active_flag: Arc<AtomicBool>,
    suppress_trailing_ws: Arc<AtomicBool>,
) {
    let bin_count = analyser.frequency_bin_count() as usize;
    let mut buffer = vec![0u8; bin_count];

    let mut current_speaking = false;
    let mut hangover_ticks: u8 = 0;
    const HANGOVER_MAX: u8 = 8;
    const VOLUME_THRESHOLD: u32 = 18;

    while active_flag.load(Ordering::Relaxed) {
        gloo_timers::future::TimeoutFuture::new(100).await;

        if !active_flag.load(Ordering::Relaxed) {
            break;
        }

        if is_muted_signal.get() {
            if current_speaking {
                current_speaking = false;
                hangover_ticks = 0;
                is_speaking_signal.set(false);
                let _ = WsService::send_voice_speaking(channel_id, false).await;
            }
            continue;
        }

        analyser.get_byte_frequency_data(&mut buffer);

        let sum: u32 = buffer.iter().map(|&x| u32::from(x)).sum();
        let avg = sum / (bin_count.max(1) as u32);

        if avg >= VOLUME_THRESHOLD {
            hangover_ticks = HANGOVER_MAX;
            if !current_speaking {
                current_speaking = true;
                is_speaking_signal.set(true);
                let _ = WsService::send_voice_speaking(channel_id, true).await;
            }
        } else if hangover_ticks > 0 {
            hangover_ticks -= 1;
        } else if current_speaking {
            current_speaking = false;
            is_speaking_signal.set(false);
            let _ = WsService::send_voice_speaking(channel_id, false).await;
        }
    }

    if current_speaking {
        is_speaking_signal.set(false);
        if !suppress_trailing_ws.load(Ordering::Relaxed) {
            let _ = WsService::send_voice_speaking(channel_id, false).await;
        }
    }
}
