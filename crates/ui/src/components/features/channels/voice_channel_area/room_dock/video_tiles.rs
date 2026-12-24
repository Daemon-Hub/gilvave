use std::rc::Rc;
use sycamore::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};

use crate::components::common::{UserProfileContext, VoiceContext, classes};

#[component(inline_props)]
pub(super) fn VideoTile(
    stream: web_sys::MediaStream,
    is_mirrored: bool,
    #[prop(default)] playback: Option<Signal<bool>>,
) -> View {
    let video_ref = create_node_ref();
    let stream_clone = stream.clone();
    let mounted_video: Rc<std::cell::RefCell<Option<web_sys::HtmlVideoElement>>> =
        Rc::new(std::cell::RefCell::new(None));
    let mounted_video_effect = mounted_video.clone();
    let mounted_video_cleanup = mounted_video;
    let on_loaded_holder = Rc::new(std::cell::RefCell::new(None::<Closure<dyn Fn()>>));
    let on_loaded_effect = on_loaded_holder.clone();
    let on_loaded_cleanup = on_loaded_holder;

    create_effect(move || {
        if let Some(video) = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
        {
            *mounted_video_effect.borrow_mut() = Some(video.clone());
            video.set_onloadedmetadata(None);
            *on_loaded_effect.borrow_mut() = None;

            video.set_muted(true);
            video.set_src_object(Some(&stream_clone));
            if video.ready_state() >= 2
                && let Some(playing) = playback
            {
                playing.set(true);
            }
            if video.ready_state() >= 1 {
                if let Ok(promise) = video.play() {
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                    });
                }
            } else {
                let v_clone = video.clone();
                let on_loaded = Closure::<dyn Fn()>::new(move || {
                    if let Ok(promise) = v_clone.play() {
                        wasm_bindgen_futures::spawn_local(async move {
                            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                        });
                    }
                });
                video.set_onloadedmetadata(Some(on_loaded.as_ref().unchecked_ref()));
                *on_loaded_effect.borrow_mut() = Some(on_loaded);
            }
        }
    });

    on_cleanup(move || {
        if let Some(video) = mounted_video_cleanup.borrow_mut().take() {
            let _ = video.pause();
            video.set_src_object(None);
            video.set_onloadedmetadata(None);
        }
        *on_loaded_cleanup.borrow_mut() = None;
    });

    view! {
        video(
            r#ref=video_ref,
            autoplay=true,
            playsinline=true,
            muted=true,
            on:loadeddata=move |_| { if let Some(playing) = playback { playing.set(true); } },
            on:canplay=move |_| { if let Some(playing) = playback { playing.set(true); } },
            on:playing=move |_| { if let Some(playing) = playback { playing.set(true); } },
            class=classes(vec![
                "video-tile-element".into(),
                "participant-video-stream".into(),
                ("mirrored", is_mirrored.into()).into(),
            ]),
        )
    }
}

#[component(inline_props)]
pub(super) fn ScreenShareVideo(
    sharer_id: gilvave_core::ids::UserId,
    is_local: bool,
    #[prop(!optional)] stream: Option<web_sys::MediaStream>,
) -> View {
    const SCREEN_PLAYBACK_TIMEOUT_MS: u32 = 12_000;
    let voice_ctx = use_context::<VoiceContext>();
    let user_profile = use_context::<UserProfileContext>();
    let playing = create_signal(false);
    let timed_out = create_signal(false);
    let audio_ref = create_node_ref();
    let mounted_audio: Rc<std::cell::RefCell<Option<web_sys::HtmlAudioElement>>> =
        Rc::new(std::cell::RefCell::new(None));
    let mounted_audio_effect = mounted_audio.clone();
    let mounted_audio_cleanup = mounted_audio;

    create_effect(move || {
        timed_out.set(false);
        if !playing.get() {
            let timer =
                gloo_timers::callback::Timeout::new(SCREEN_PLAYBACK_TIMEOUT_MS, move || {
                    timed_out.set(true)
                });
            on_cleanup(move || drop(timer));
        }
    });

    let remote_audio_stream = create_memo(move || {
        if is_local {
            None
        } else {
            voice_ctx
                .remote_screen_audio_streams
                .with(|map| map.get(&sharer_id).cloned())
        }
    });

    create_effect(move || {
        let stream_opt = remote_audio_stream.get_clone();
        if let Some(audio_el) = audio_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlAudioElement>().ok())
        {
            *mounted_audio_effect.borrow_mut() = Some(audio_el.clone());
            if let Some(ref audio_stream) = stream_opt {
                audio_el.set_src_object(Some(audio_stream));
                let target_vol = if user_profile.is_deafened.get_untracked()
                    || voice_ctx.is_screen_muted.get_untracked()
                {
                    0.0
                } else {
                    voice_ctx.screen_volume.get_untracked().clamp(0.0, 1.0)
                };
                audio_el.set_volume(target_vol);
                audio_el.set_muted(target_vol == 0.0);
                if let Ok(promise) = audio_el.play() {
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                    });
                }
            } else {
                let _ = audio_el.pause();
                audio_el.set_src_object(None);
            }
        }
    });

    create_effect(move || {
        let target_vol = if user_profile.is_deafened.get() || voice_ctx.is_screen_muted.get() {
            0.0
        } else {
            voice_ctx.screen_volume.get().clamp(0.0, 1.0)
        };
        if let Some(audio_el) = audio_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlAudioElement>().ok())
        {
            audio_el.set_volume(target_vol);
            audio_el.set_muted(target_vol == 0.0);
        }
    });

    on_cleanup(move || {
        if let Some(audio_el) = mounted_audio_cleanup.borrow_mut().take() {
            let _ = audio_el.pause();
            audio_el.set_src_object(None);
        }
    });

    let video = stream
        .map(|stream| view! { VideoTile(stream=stream, is_mirrored=false, playback=playing) });
    view! {
        div(class="screen-share-video-wrapper") {
            (video)
            audio(
                r#ref=audio_ref,
                autoplay=true,
                style="display:none;position:fixed;pointer-events:none;",
            )
            (move || if playing.get() { view! {} } else {
                view! {
                    div(class="screen-share-placeholder", role="status") {
                        (move || if timed_out.get() {
                            "Видео не поступает. Попросите участника перезапустить демонстрацию."
                        } else {
                            "Подключение к трансляции…"
                        })
                    }
                }
            })
        }
    }
}
