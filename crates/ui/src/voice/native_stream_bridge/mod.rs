//! Browser-side WebCodecs (`VideoDecoder` + `AudioData`) to `MediaStreamTrackGenerator` bridge.
//!
//! Consumes H.264 Annex-B video packets and 48kHz stereo f32 PCM packets produced by
//! `crates/media-native` over the authenticated loopback WebSocket, feeding a standard
//! `web_sys::MediaStream` into WebView2 WebRTC without touching raw pixels in JSON IPC.

mod js_interop;

use std::rc::Rc;

use wasm_bindgen::{JsCast, JsValue, closure::Closure};

use js_interop::{
    js_android_invoke_async, js_android_list_cameras, js_android_set_screen_audio,
    js_android_voice_service_start, js_android_voice_service_stop, js_enumerate_web_cameras,
    js_has_android_native_media, js_open_native_screen_stream, js_read_video_track_capabilities,
    js_supports_native_stream_bridge,
};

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
