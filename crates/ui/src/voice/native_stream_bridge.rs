//! Browser-side WebCodecs (`VideoDecoder` + `AudioData`) to `MediaStreamTrackGenerator` bridge.
//!
//! Consumes H.264 Annex-B video packets and 48kHz stereo f32 PCM packets produced by
//! `crates/media-native` over the authenticated loopback WebSocket, feeding a standard
//! `web_sys::MediaStream` into WebView2 WebRTC without touching raw pixels in JSON IPC.

use std::rc::Rc;

use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};

#[wasm_bindgen(inline_js = r#"
export function supportsNativeStreamBridge() {
    return (
        typeof window !== 'undefined' &&
        typeof VideoDecoder === 'function' &&
        typeof EncodedVideoChunk === 'function' &&
        typeof MediaStreamTrackGenerator === 'function'
    );
}

function parseSpsCodec(annexB) {
    const len = annexB.length;
    for (let i = 0; i + 4 < len; i++) {
        let start = -1;
        if (annexB[i] === 0 && annexB[i + 1] === 0 && annexB[i + 2] === 1) {
            start = i + 3;
        } else if (
            i + 4 < len &&
            annexB[i] === 0 &&
            annexB[i + 1] === 0 &&
            annexB[i + 2] === 0 &&
            annexB[i + 3] === 1
        ) {
            start = i + 4;
        }
        if (start >= 0 && start + 3 < len && (annexB[start] & 0x1f) === 7) {
            const p = annexB[start + 1].toString(16).padStart(2, '0');
            const c = annexB[start + 2].toString(16).padStart(2, '0');
            const l = annexB[start + 3].toString(16).padStart(2, '0');
            return `avc1.${p}${c}${l}`;
        }
    }
    return null;
}

export function openNativeScreenStream(port, token, includeAudio, onEndedCb) {
    return new Promise((resolve, reject) => {
        const wsUrl = `ws://127.0.0.1:${port}/?token=${encodeURIComponent(token)}`;
        const ws = new WebSocket(wsUrl);
        ws.binaryType = 'arraybuffer';

        const videoGen = new MediaStreamTrackGenerator({ kind: 'video' });
        const videoWriter = videoGen.writable.getWriter();

        const hasAudioBridge = Boolean(includeAudio && typeof AudioData === 'function');
        const audioGen = hasAudioBridge ? new MediaStreamTrackGenerator({ kind: 'audio' }) : null;
        const audioWriter = audioGen ? audioGen.writable.getWriter() : null;

        const tracks = audioGen ? [videoGen, audioGen] : [videoGen];
        const stream = new MediaStream(tracks);

        let stopped = false;
        let settled = false;
        let audioEnabled = hasAudioBridge;
        let decoderConfigured = false;
        let preferHardware = true;
        let awaitingKeyframe = true;
        let currentCodec = '';
        let currentWidth = 0;
        let currentHeight = 0;

        let decoder = null;
        const resetDecoder = () => {
            if (decoder) {
                try {
                    if (decoder.state !== 'closed') {
                        decoder.close();
                    }
                } catch (_) {}
                decoder = null;
            }
            decoderConfigured = false;
            awaitingKeyframe = true;
        };

        const ensureDecoder = () => {
            if (decoder && decoder.state !== 'closed') {
                return decoder;
            }
            decoder = new VideoDecoder({
                output: (frame) => {
                    if (stopped) {
                        frame.close();
                        return;
                    }
                    if (videoWriter.desiredSize !== null && videoWriter.desiredSize <= 0) {
                        frame.close();
                        return;
                    }
                    videoWriter.write(frame).then(
                        () => frame.close(),
                        () => frame.close()
                    );
                },
                error: (err) => {
                    console.warn('[NativeStreamBridge] VideoDecoder error:', err);
                    preferHardware = false;
                    decoderConfigured = false;
                    awaitingKeyframe = true;
                },
            });
            return decoder;
        };

        const cleanup = (notifyEnded) => {
            if (stopped) {
                return;
            }
            stopped = true;
            try {
                if (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING) {
                    ws.close();
                }
            } catch (_) {}
            resetDecoder();
            try {
                videoWriter.abort().catch(() => {});
            } catch (_) {}
            try {
                videoGen.stop();
            } catch (_) {}
            if (audioWriter) {
                try {
                    audioWriter.abort().catch(() => {});
                } catch (_) {}
            }
            if (audioGen) {
                try {
                    audioGen.stop();
                } catch (_) {}
            }
            if (notifyEnded && typeof onEndedCb === 'function') {
                try {
                    onEndedCb();
                } catch (_) {}
            }
        };

        ws.onopen = () => {
            if (!settled) {
                settled = true;
                resolve({
                    stream,
                    stop: () => cleanup(false),
                    setAudioEnabled: (enabled) => {
                        audioEnabled = Boolean(enabled);
                        if (audioGen) {
                            audioGen.enabled = audioEnabled;
                        }
                    },
                    currentDimensions: () =>
                        currentWidth > 0 && currentHeight > 0
                            ? [currentWidth, currentHeight]
                            : null,
                });
            }
        };

        ws.onerror = () => {
            if (!settled) {
                settled = true;
                cleanup(false);
                reject(new Error('Failed to connect to native loopback capture stream'));
            }
        };

        ws.onclose = () => {
            if (!settled) {
                settled = true;
                cleanup(false);
                reject(new Error('Native capture loopback closed before handshake'));
            } else if (!stopped) {
                cleanup(true);
            }
        };

        ws.onmessage = (evt) => {
            if (stopped || !(evt.data instanceof ArrayBuffer)) {
                return;
            }
            const bytes = new Uint8Array(evt.data);
            if (bytes.length < 2) {
                return;
            }
            const view = new DataView(evt.data);
            const tag = bytes[0];

            if (tag === 0x01 && bytes.length > 14) {
                const isKey = (bytes[1] & 0x01) !== 0;
                const width = view.getUint16(2, true);
                const height = view.getUint16(4, true);
                const tsUs = Number(view.getBigUint64(6, true));
                const annexB = bytes.subarray(14);

                const dec = ensureDecoder();
                if (isKey) {
                    const parsedCodec = parseSpsCodec(annexB) || currentCodec || 'avc1.42e01f';
                    if (
                        !decoderConfigured ||
                        parsedCodec !== currentCodec ||
                        width !== currentWidth ||
                        height !== currentHeight
                    ) {
                        currentCodec = parsedCodec;
                        currentWidth = width;
                        currentHeight = height;
                        try {
                            dec.configure({
                                codec: currentCodec,
                                codedWidth: width,
                                codedHeight: height,
                                optimizeForLatency: true,
                                hardwareAcceleration: preferHardware
                                    ? 'prefer-hardware'
                                    : 'prefer-software',
                            });
                            decoderConfigured = true;
                            awaitingKeyframe = true;
                        } catch (cfgErr) {
                            console.warn('[NativeStreamBridge] Decoder configure error:', cfgErr);
                            preferHardware = false;
                            decoderConfigured = false;
                            awaitingKeyframe = true;
                            return;
                        }
                    }
                }

                if (!decoderConfigured || dec.state !== 'configured') {
                    return;
                }
                if (awaitingKeyframe && !isKey) {
                    return;
                }
                if (dec.decodeQueueSize > 6 && !isKey) {
                    awaitingKeyframe = true;
                    return;
                }

                try {
                    const chunk = new EncodedVideoChunk({
                        type: isKey ? 'key' : 'delta',
                        timestamp: tsUs,
                        data: annexB,
                    });
                    dec.decode(chunk);
                    if (isKey) {
                        awaitingKeyframe = false;
                    }
                } catch (decErr) {
                    console.warn('[NativeStreamBridge] Decode chunk error:', decErr);
                    decoderConfigured = false;
                    awaitingKeyframe = true;
                }
            } else if (tag === 0x02 && audioWriter && audioEnabled && bytes.length > 14) {
                if (audioWriter.desiredSize !== null && audioWriter.desiredSize <= 0) {
                    return;
                }
                const channels = bytes[1];
                const sampleRate = view.getUint32(2, true);
                const tsUs = Number(view.getBigUint64(6, true));
                const pcmBytes = bytes.subarray(14);
                const byteStride = channels * 4;
                if (channels === 0 || pcmBytes.length < byteStride) {
                    return;
                }
                const alignedLen = pcmBytes.length - (pcmBytes.length % byteStride);
                const alignedCopy = new Uint8Array(alignedLen);
                alignedCopy.set(pcmBytes.subarray(0, alignedLen));
                const floats = new Float32Array(alignedCopy.buffer);
                const numberOfFrames = Math.floor(floats.length / channels);
                if (numberOfFrames === 0) {
                    return;
                }
                try {
                    const audioData = new AudioData({
                        format: 'f32',
                        sampleRate,
                        numberOfFrames,
                        numberOfChannels: channels,
                        timestamp: tsUs,
                        data: floats,
                    });
                    audioWriter.write(audioData).then(
                        () => audioData.close(),
                        () => audioData.close()
                    );
                } catch (_) {}
            } else if (tag === 0x03) {
                cleanup(true);
            }
        };
    });
}

function getAndroidMediaBridge() {
    if (typeof window === 'undefined') {
        return null;
    }
    const bridge = window.__GILVAVE_ANDROID_MEDIA__;
    if (!bridge || typeof bridge.isAvailable !== 'function') {
        return null;
    }
    try {
        return bridge.isAvailable() ? bridge : null;
    } catch (_) {
        return null;
    }
}

export function hasAndroidNativeMedia() {
    return getAndroidMediaBridge() !== null;
}

export function androidListCameras() {
    const bridge = getAndroidMediaBridge();
    if (!bridge) {
        return '[]';
    }
    try {
        return String(bridge.listCameras() || '[]');
    } catch (_) {
        return '[]';
    }
}

export function androidVoiceServiceStart(withCamera) {
    const bridge = getAndroidMediaBridge();
    if (bridge) {
        try {
            bridge.startVoiceService(Boolean(withCamera));
        } catch (_) {}
    }
}

export function androidVoiceServiceStop() {
    const bridge = getAndroidMediaBridge();
    if (bridge) {
        try {
            bridge.stopVoiceService();
        } catch (_) {}
    }
}

export function androidSetScreenAudio(enabled) {
    const bridge = getAndroidMediaBridge();
    if (bridge) {
        try {
            bridge.setScreenAudio(Boolean(enabled));
        } catch (_) {}
    }
}

export function androidInvokeAsync(method, argsJson) {
    return new Promise((resolve, reject) => {
        const bridge = getAndroidMediaBridge();
        if (!bridge || typeof bridge[method] !== 'function') {
            reject(new Error(`Android native media method ${method} is unavailable`));
            return;
        }
        if (!window.__gilvaveAndroidPending) {
            window.__gilvaveAndroidPending = new Map();
            window.__gilvaveAndroidSeq = 0;
            window.__gilvaveAndroidResolve = (reqId, resultJson, errorMsg) => {
                const entry = window.__gilvaveAndroidPending.get(reqId);
                if (!entry) {
                    return;
                }
                window.__gilvaveAndroidPending.delete(reqId);
                clearTimeout(entry.timer);
                if (errorMsg) {
                    entry.reject(new Error(errorMsg));
                } else {
                    entry.resolve(resultJson || '{}');
                }
            };
        }
        const reqId = `req_${++window.__gilvaveAndroidSeq}`;
        const timer = setTimeout(() => {
            if (window.__gilvaveAndroidPending && window.__gilvaveAndroidPending.has(reqId)) {
                window.__gilvaveAndroidPending.delete(reqId);
                reject(new Error(`Android native media timeout (${method})`));
            }
        }, 60000);
        window.__gilvaveAndroidPending.set(reqId, { resolve, reject, timer });
        try {
            const parsedArgs = argsJson ? JSON.parse(argsJson) : [];
            bridge[method](reqId, ...parsedArgs);
        } catch (err) {
            window.__gilvaveAndroidPending.delete(reqId);
            clearTimeout(timer);
            reject(err);
        }
    });
}

export async function enumerateWebCameras() {
    if (typeof navigator === 'undefined' || !navigator.mediaDevices || typeof navigator.mediaDevices.enumerateDevices !== 'function') {
        return '[]';
    }
    try {
        const devices = await navigator.mediaDevices.enumerateDevices();
        const cams = [];
        let fallbackIdx = 1;
        for (const d of devices) {
            if (d.kind !== 'videoinput') {
                continue;
            }
            const rawLabel = (d.label || '').trim();
            const lower = rawLabel.toLowerCase();
            let facing = 'UNKNOWN';
            if (lower.includes('front') || lower.includes('user') || lower.includes('facetime') || lower.includes('селфи') || lower.includes('фронт')) {
                facing = 'FRONT';
            } else if (lower.includes('back') || lower.includes('rear') || lower.includes('environment') || lower.includes('основн') || lower.includes('задн')) {
                facing = 'BACK';
            }
            const label = rawLabel || `Камера ${fallbackIdx}`;
            fallbackIdx += 1;
            cams.push({
                id: d.deviceId || `cam_${fallbackIdx}`,
                label,
                facing,
                max_width: null,
                max_height: null,
                max_fps: null,
            });
        }
        return JSON.stringify(cams);
    } catch (_) {
        return '[]';
    }
}

export function readVideoTrackCapabilities(track) {
    if (!track || typeof track.getCapabilities !== 'function') {
        return null;
    }
    try {
        const caps = track.getCapabilities();
        if (!caps) {
            return null;
        }
        const maxW = caps.width && typeof caps.width.max === 'number' ? Math.round(caps.width.max) : 0;
        const maxH = caps.height && typeof caps.height.max === 'number' ? Math.round(caps.height.max) : 0;
        const maxFps = caps.frameRate && typeof caps.frameRate.max === 'number' ? Math.round(caps.frameRate.max) : 0;
        let facingCode = 0;
        if (Array.isArray(caps.facingMode) && caps.facingMode.length > 0) {
            const mode = String(caps.facingMode[0]).toLowerCase();
            if (mode === 'user') facingCode = 1;
            else if (mode === 'environment') facingCode = 2;
        }
        if (maxW <= 0 && maxH <= 0 && maxFps <= 0 && facingCode === 0) {
            return null;
        }
        return [maxW, maxH, maxFps, facingCode];
    } catch (_) {
        return null;
    }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = supportsNativeStreamBridge)]
    fn js_supports_native_stream_bridge() -> bool;

    #[wasm_bindgen(js_name = openNativeScreenStream)]
    fn js_open_native_screen_stream(
        port: u16,
        token: &str,
        include_audio: bool,
        on_ended: &js_sys::Function,
    ) -> js_sys::Promise;

    #[wasm_bindgen(js_name = hasAndroidNativeMedia)]
    fn js_has_android_native_media() -> bool;

    #[wasm_bindgen(js_name = androidListCameras)]
    fn js_android_list_cameras() -> String;

    #[wasm_bindgen(js_name = androidVoiceServiceStart)]
    fn js_android_voice_service_start(with_camera: bool);

    #[wasm_bindgen(js_name = androidVoiceServiceStop)]
    fn js_android_voice_service_stop();

    #[wasm_bindgen(js_name = androidSetScreenAudio)]
    fn js_android_set_screen_audio(enabled: bool);

    #[wasm_bindgen(js_name = androidInvokeAsync)]
    fn js_android_invoke_async(method: &str, args_json: &str) -> js_sys::Promise;

    #[wasm_bindgen(js_name = enumerateWebCameras)]
    fn js_enumerate_web_cameras() -> js_sys::Promise;

    #[wasm_bindgen(js_name = readVideoTrackCapabilities)]
    fn js_read_video_track_capabilities(track: &web_sys::MediaStreamTrack) -> JsValue;
}

#[must_use]
pub fn has_android_native_media() -> bool {
    js_has_android_native_media()
}

#[must_use]
pub fn android_list_cameras_json() -> String {
    js_android_list_cameras()
}

pub fn android_voice_service_start(with_camera: bool) {
    js_android_voice_service_start(with_camera);
}

pub fn android_voice_service_stop() {
    js_android_voice_service_stop();
}

pub fn android_set_screen_audio(enabled: bool) {
    js_android_set_screen_audio(enabled);
}

pub async fn android_invoke_async(method: &str, args_json: &str) -> Result<String, String> {
    let promise = js_android_invoke_async(method, args_json);
    let val = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|err| format!("{err:?}"))?;
    Ok(val.as_string().unwrap_or_else(|| "{}".to_string()))
}

pub async fn enumerate_web_cameras_json() -> String {
    let Ok(val) = wasm_bindgen_futures::JsFuture::from(js_enumerate_web_cameras()).await else {
        return "[]".to_string();
    };
    val.as_string().unwrap_or_else(|| "[]".to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebTrackCapabilities {
    pub max_dimensions: Option<(u32, u32)>,
    pub max_fps: Option<u16>,
    pub facing: Option<gilvave_core::dto::voice::CameraFacing>,
}

#[must_use]
pub fn read_web_track_capabilities(
    track: &web_sys::MediaStreamTrack,
) -> Option<WebTrackCapabilities> {
    let val = js_read_video_track_capabilities(track);
    let arr = val.dyn_into::<js_sys::Array>().ok()?;
    if arr.length() < 4 {
        return None;
    }
    let max_w = arr.get(0).as_f64().unwrap_or(0.0).round().max(0.0) as u32;
    let max_h = arr.get(1).as_f64().unwrap_or(0.0).round().max(0.0) as u32;
    let max_fps = arr.get(2).as_f64().unwrap_or(0.0).round().max(0.0) as u16;
    let facing_code = arr.get(3).as_f64().unwrap_or(0.0) as u32;

    let max_dimensions = (max_w > 0 && max_h > 0).then_some((max_w, max_h));
    let max_fps = (max_fps > 0).then_some(max_fps.min(240));
    let facing = match facing_code {
        1 => Some(gilvave_core::dto::voice::CameraFacing::Front),
        2 => Some(gilvave_core::dto::voice::CameraFacing::Back),
        _ => None,
    };
    Some(WebTrackCapabilities {
        max_dimensions,
        max_fps,
        facing,
    })
}

/// Returns true if WebCodecs `VideoDecoder` and `MediaStreamTrackGenerator` are available.
#[must_use]
pub fn supports_native_stream_bridge() -> bool {
    js_supports_native_stream_bridge()
}

pub struct NativeScreenStreamHandle {
    inner: JsValue,
    _on_ended: Rc<Closure<dyn Fn()>>,
}

impl NativeScreenStreamHandle {
    pub async fn open<F>(
        port: u16,
        token: &str,
        include_audio: bool,
        on_ended: F,
    ) -> Result<Self, String>
    where
        F: Fn() + 'static,
    {
        if !supports_native_stream_bridge() {
            return Err(
                "WebCodecs MediaStreamTrackGenerator is unavailable in this WebView".into(),
            );
        }
        let closure = Rc::new(Closure::<dyn Fn()>::new(on_ended));
        let promise = js_open_native_screen_stream(
            port,
            token,
            include_audio,
            closure.as_ref().as_ref().unchecked_ref(),
        );
        let inner = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|err| format!("Native loopback WebSocket failed: {err:?}"))?;
        Ok(Self {
            inner,
            _on_ended: closure,
        })
    }

    #[must_use]
    pub fn stream(&self) -> Option<web_sys::MediaStream> {
        js_sys::Reflect::get(&self.inner, &JsValue::from_str("stream"))
            .ok()
            .and_then(|val| val.dyn_into::<web_sys::MediaStream>().ok())
    }

    #[must_use]
    pub fn current_dimensions(&self) -> Option<(u32, u32)> {
        let func = js_sys::Reflect::get(&self.inner, &JsValue::from_str("currentDimensions"))
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Function>().ok())?;
        let res = func.call0(&self.inner).ok()?;
        let arr = res.dyn_into::<js_sys::Array>().ok()?;
        if arr.length() < 2 {
            return None;
        }
        let w = arr.get(0).as_f64()? as u32;
        let h = arr.get(1).as_f64()? as u32;
        (w > 0 && h > 0).then_some((w, h))
    }

    pub fn set_audio_enabled(&self, enabled: bool) {
        if let Ok(func) = js_sys::Reflect::get(&self.inner, &JsValue::from_str("setAudioEnabled"))
            && let Some(fn_ref) = func.dyn_ref::<js_sys::Function>()
        {
            let _ = fn_ref.call1(&self.inner, &JsValue::from_bool(enabled));
        }
    }

    pub fn stop(&self) {
        if let Ok(func) = js_sys::Reflect::get(&self.inner, &JsValue::from_str("stop"))
            && let Some(fn_ref) = func.dyn_ref::<js_sys::Function>()
        {
            let _ = fn_ref.call0(&self.inner);
        }
    }
}

impl Drop for NativeScreenStreamHandle {
    fn drop(&mut self) {
        self.stop();
    }
}
