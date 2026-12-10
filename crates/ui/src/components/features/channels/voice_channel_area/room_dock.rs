//! Connected voice channel room stage with participant cards, screen share theater, adaptive grid, and floating dock controls.

use crate::components::{
    common::{ServerContext, UserProfileContext, VoiceContext, classes, resolve_user_avatar},
    ui::{
        context_menu::{ContextMenuContext, ContextMenuItem},
        icons::{
            FullscreenIcon, GearIcon, HeadphonesIcon, HeadphonesOffIcon, MicIcon, MicOffIcon,
            PhoneOffIcon, PinIcon, ScreenShareIcon, ScreenShareOffIcon, VideoIcon, VideoOffIcon,
        },
    },
};
use gilvave_core::dto::voice::{VideoCodecPreference, VoiceParticipantView};
use std::rc::Rc;
use sycamore::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

#[component(inline_props)]
fn StreamVolumeIcon(is_muted: bool) -> View {
    if is_muted {
        view! {
            svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
                line(x1="23", y1="9", x2="17", y2="15")
                line(x1="17", y1="9", x2="23", y2="15")
            }
        }
    } else {
        view! {
            svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
                path(d="M15.54 8.46a5 5 0 0 1 0 7.07")
                path(d="M19.07 4.93a10 10 0 0 1 0 14.14")
            }
        }
    }
}

#[component]
fn ScreenVolumeControl() -> View {
    let voice_ctx = use_context::<VoiceContext>();
    let effective_pct = create_memo(move || {
        if voice_ctx.is_screen_muted.get() {
            0
        } else {
            (voice_ctx.screen_volume.get().clamp(0.0, 1.0) * 100.0).round() as i32
        }
    });

    let on_toggle_mute = move |_| {
        voice_ctx.is_screen_muted.update(|m| *m = !*m);
    };

    let on_volume_input = move |e: web_sys::Event| {
        if let Some(input) = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
            && let Ok(pct) = input.value().parse::<f64>()
        {
            let vol = (pct / 100.0).clamp(0.0, 1.0);
            voice_ctx.screen_volume.set(vol);
            voice_ctx.is_screen_muted.set(vol == 0.0);
            if let Some(storage) = web_sys::window()
                .and_then(|w| w.local_storage().ok())
                .flatten()
            {
                let _ = storage.set_item("gilvave_screen_volume", &format!("{vol:.2}"));
            }
        }
    };

    view! {
        div(class="screen-volume-control") {
            button(
                r#type="button",
                class=classes(vec![
                    "theater-action-btn screen-volume-btn".into(),
                    ("muted", voice_ctx.is_screen_muted.into()).into(),
                ]),
                title=move || if voice_ctx.is_screen_muted.get() {
                    "Включить звук трансляции"
                } else {
                    "Выключить звук трансляции"
                },
                aria-label=move || if voice_ctx.is_screen_muted.get() {
                    "Включить звук трансляции"
                } else {
                    "Выключить звук трансляции"
                },
                on:click=on_toggle_mute,
            ) {
                (move || {
                    let muted = voice_ctx.is_screen_muted.get();
                    view! { StreamVolumeIcon(is_muted=muted) }
                })
            }
            input(
                r#type="range",
                min="0",
                max="100",
                class="screen-volume-slider",
                aria-label="Громкость трансляции",
                prop:value=move || effective_pct.get().to_string(),
                on:input=on_volume_input,
            )
            span(class="screen-volume-pct") {
                (move || format!("{}%", effective_pct.get()))
            }
        }
    }
}

fn toggle_element_fullscreen(node_ref: NodeRef) {
    if let Some(elem) = node_ref
        .try_get()
        .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
        && let Some(doc) = web_sys::window().and_then(|w| w.document())
    {
        if doc.fullscreen_element().is_some() {
            doc.exit_fullscreen();
        } else {
            let _ = elem.request_fullscreen();
        }
    }
}

#[component(inline_props)]
fn VideoTile(
    stream: web_sys::MediaStream,
    is_mirrored: bool,
    #[prop(default)] playback: Option<Signal<bool>>,
) -> View {
    let video_ref = create_node_ref();
    let stream_clone = stream.clone();
    let mounted_video: std::rc::Rc<std::cell::RefCell<Option<web_sys::HtmlVideoElement>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let mounted_video_effect = mounted_video.clone();
    let mounted_video_cleanup = mounted_video;
    let on_loaded_holder = std::rc::Rc::new(std::cell::RefCell::new(None::<Closure<dyn Fn()>>));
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
fn ScreenShareVideo(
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

#[component(inline_props)]
fn ParticipantCard(
    participant: VoiceParticipantView,
    is_spotlight: bool,
    is_filmstrip: bool,
) -> View {
    let user_profile = use_context::<UserProfileContext>();
    let server_context = use_context::<ServerContext>();
    let voice_ctx = use_context::<VoiceContext>();
    let card_ref = create_node_ref();

    let user_id = participant.user_id;
    let is_me = user_profile.user_id.get() == Some(user_id);
    let username = if is_me {
        user_profile.username.get_clone()
    } else {
        participant.username.clone()
    };
    let avatar_memo =
        create_memo(move || resolve_user_avatar(user_id, user_profile, server_context));
    let initial = username
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();

    let p_muted = participant.is_muted;
    let p_deafened = participant.is_deafened;
    let p_speaking = participant.is_speaking;
    let p_camera_on = participant.is_camera_on;
    let p_screen_sharing = participant.is_screen_sharing;

    let live_participant = create_memo(move || {
        if is_me {
            None
        } else {
            voice_ctx
                .participants
                .with(|list| list.iter().find(|p| p.user_id == user_id).cloned())
        }
    });

    let is_muted = create_memo(move || {
        if is_me {
            user_profile.is_muted.get()
        } else {
            live_participant
                .with(|p| p.as_ref().map(|v| v.is_muted))
                .unwrap_or(p_muted)
        }
    });

    let is_deafened = create_memo(move || {
        if is_me {
            user_profile.is_deafened.get()
        } else {
            live_participant
                .with(|p| p.as_ref().map(|v| v.is_deafened))
                .unwrap_or(p_deafened)
        }
    });

    let is_speaking = create_memo(move || {
        if is_me {
            voice_ctx.is_speaking.get() && !is_muted.get()
        } else {
            live_participant
                .with(|p| p.as_ref().map(|v| v.is_speaking))
                .unwrap_or(p_speaking)
                && !is_muted.get()
        }
    });

    let is_camera_on = create_memo(move || {
        if is_me {
            voice_ctx.is_camera_on.get()
        } else {
            live_participant
                .with(|p| p.as_ref().map(|v| v.is_camera_on))
                .unwrap_or(p_camera_on)
        }
    });

    let is_screen_sharing = create_memo(move || {
        if is_me {
            voice_ctx.is_screen_sharing.get()
        } else {
            live_participant
                .with(|p| p.as_ref().map(|v| v.is_screen_sharing))
                .unwrap_or(p_screen_sharing)
        }
    });

    let cam_stream = create_memo(move || {
        if is_me {
            voice_ctx.local_camera_stream.get_clone()
        } else {
            voice_ctx
                .remote_video_streams
                .with(|map| map.get(&user_id).cloned())
        }
    });

    let has_video = create_memo(move || {
        if is_me {
            is_camera_on.get() && cam_stream.get_clone().is_some()
        } else {
            is_camera_on.get() || cam_stream.get_clone().is_some()
        }
    });
    let is_pinned = create_memo(move || voice_ctx.pinned_user_id.get() == Some(user_id));

    let initial_sig = create_signal(initial);
    let username_sig = create_signal(username);

    let on_card_click = move |_| {
        if is_filmstrip {
            let sharing = is_screen_sharing.get_untracked();
            if sharing {
                voice_ctx.selected_screen_user_id.set(Some(user_id));
            } else {
                voice_ctx.pinned_user_id.set(Some(user_id));
            }
        }
    };

    let on_toggle_pin = move |e: web_sys::MouseEvent| {
        e.stop_propagation();
        let pinned = is_pinned.get_untracked();
        let sharing = is_screen_sharing.get_untracked();
        sycamore::reactive::batch(|| {
            if pinned {
                if voice_ctx.selected_screen_user_id.get_untracked() == Some(user_id) {
                    voice_ctx.selected_screen_user_id.set(None);
                }
                voice_ctx.pinned_user_id.set(None);
            } else {
                if sharing {
                    voice_ctx.selected_screen_user_id.set(Some(user_id));
                }
                voice_ctx.pinned_user_id.set(Some(user_id));
            }
        });
    };

    let on_toggle_fullscreen = move |e: web_sys::MouseEvent| {
        e.stop_propagation();
        toggle_element_fullscreen(card_ref);
    };

    view! {
        div(
            r#ref=card_ref,
            class=classes(vec![
                "voice-participant-card".into(),
                ("has-video", has_video.into()).into(),
                ("spotlight", is_spotlight.into()).into(),
                ("filmstrip-card", is_filmstrip.into()).into(),
                ("is-speaking", is_speaking.into()).into(),
                ("is-pinned", is_pinned.into()).into(),
            ]),
            on:click=on_card_click,
        ) {
            // Top-right action overlay (Pin & Fullscreen buttons)
            div(class="tile-actions-overlay") {
                button(
                    class=classes(vec![
                        "tile-action-btn".into(),
                        ("active", is_pinned.into()).into(),
                    ]),
                    title=move || if is_pinned.get() { "Открепить" } else { "Закрепить в центре" },
                    on:click=on_toggle_pin,
                ) {
                    PinIcon()
                }

                (if has_video.get() {
                    view! {
                        button(
                            class="tile-action-btn",
                            title="Во весь экран",
                            on:click=on_toggle_fullscreen,
                        ) {
                            FullscreenIcon()
                        }
                    }
                } else {
                    view! {}
                })
            }

            // Video Stream or Avatar View (fully reactive dynamic closure)
            (move || {
                if has_video.get() && let Some(stream) = cam_stream.get_clone() {
                    view! {
                        div(class="participant-video-container") {
                            VideoTile(stream=stream, is_mirrored=is_me)
                        }
                        div(class="tile-info-bar") {
                            div(class="tile-info-user") {
                                (if !avatar_memo.get_clone().is_empty() {
                                    let src = avatar_memo.get_clone();
                                    view! { img(src=src, alt="", class="tile-mini-avatar") }
                                } else {
                                    let init = initial_sig.get_clone();
                                    view! { span(class="tile-mini-avatar-placeholder") { (init) } }
                                })
                                span(class="participant-username") { (username_sig.get_clone()) }
                                (if is_me {
                                    view! { span(class="me-tag") { " (Вы)" } }
                                } else {
                                    view! {}
                                })
                            }
                            div(class="tile-info-badges") {
                                (if is_muted.get() {
                                    view! { span(class="tile-badge muted", title="Микрофон выключен", aria-label="Микрофон выключен") { MicOffIcon() } }
                                } else {
                                    view! {}
                                })

                                (if is_deafened.get() {
                                    view! { span(class="tile-badge deafened", title="Звук выключен", aria-label="Звук выключен") { HeadphonesOffIcon() } }
                                } else {
                                    view! {}
                                })

                                (if is_screen_sharing.get() {
                                    view! { span(class="tile-badge screen", title="Транслирует экран", aria-label="Транслирует экран") { ScreenShareIcon() } }
                                } else {
                                    view! {}
                                })
                            }
                        }
                    }
                } else if is_camera_on.get() && !is_me {
                    view! {
                        div(class="participant-video-container connecting") {
                            div(class="voice-connecting-spinner")
                            span(class="video-connecting-text") { "Подключение камеры..." }
                        }
                        div(class="tile-info-bar") {
                            div(class="tile-info-user") {
                                (if !avatar_memo.get_clone().is_empty() {
                                    let src = avatar_memo.get_clone();
                                    view! { img(src=src, alt="", class="tile-mini-avatar") }
                                } else {
                                    let init = initial_sig.get_clone();
                                    view! { span(class="tile-mini-avatar-placeholder") { (init) } }
                                })
                                span(class="participant-username") { (username_sig.get_clone()) }
                            }
                            div(class="tile-info-badges") {
                                span(class="tile-badge video-active", title="Камера подключается", aria-label="Камера подключается") { VideoIcon() }
                            }
                        }
                    }
                } else {
                    view! {
                        div(class="participant-avatar-wrapper") {
                            div(
                                class=classes(vec![
                                    "speaking-pulse-ring".into(),
                                    ("speaking", is_speaking.into()).into(),
                                    ("muted", is_muted.into()).into(),
                                ])
                            ) {}
                            (if !avatar_memo.get_clone().is_empty() {
                                let src = avatar_memo.get_clone();
                                view! { img(src=src, alt="", class="participant-avatar-img") }
                            } else {
                                let init = initial_sig.get_clone();
                                view! {
                                    div(class="participant-avatar-placeholder") {
                                        span { (init) }
                                    }
                                }
                            })
                        }

                        div(class="participant-meta") {
                            div(class="participant-name-row") {
                                span(class="participant-username") { (username_sig.get_clone()) }
                                (if is_me {
                                    view! { span(class="me-tag") { " (Вы)" } }
                                } else {
                                    view! {}
                                })
                            }

                            div(class="participant-status-badges") {
                                (if is_muted.get() {
                                    view! {
                                        span(class="status-pill muted", title="Микрофон выключен", aria-label="Микрофон выключен") {
                                            MicOffIcon()
                                        }
                                    }
                                } else {
                                    view! {}
                                })

                                (if is_deafened.get() {
                                    view! {
                                        span(class="status-pill deafened", title="Звук выключен", aria-label="Звук выключен") {
                                            HeadphonesOffIcon()
                                        }
                                    }
                                } else {
                                    view! {}
                                })

                                (if is_camera_on.get() {
                                    view! {
                                        span(class="status-pill video-active", title="Камера включена", aria-label="Камера включена") {
                                            VideoIcon()
                                        }
                                    }
                                } else {
                                    view! {}
                                })

                                (if is_screen_sharing.get() {
                                    view! {
                                        span(class="status-pill screen-share-active", title="Транслирует экран", aria-label="Транслирует экран") {
                                            ScreenShareIcon()
                                        }
                                    }
                                } else {
                                    view! {}
                                })
                            }
                        }
                    }
                }
            })
        }
    }
}

#[component(inline_props)]
pub(crate) fn ConnectedRoom<F1, F2, F3, F4, F5>(
    on_toggle_mic: F1,
    on_toggle_deafen: F2,
    on_toggle_camera: F3,
    on_toggle_screen: F4,
    on_disconnect: F5,
) -> View
where
    F1: Fn(web_sys::MouseEvent) + Copy + 'static,
    F2: Fn(web_sys::MouseEvent) + Copy + 'static,
    F3: Fn(web_sys::MouseEvent) + Copy + 'static,
    F4: Fn(web_sys::MouseEvent) + Copy + 'static,
    F5: Fn(web_sys::MouseEvent) + Copy + 'static,
{
    let user_profile = use_context::<UserProfileContext>();
    let voice_ctx = use_context::<VoiceContext>();
    let context_menu = use_context::<ContextMenuContext>();
    let screen_stage_ref = create_node_ref();

    let is_codec_menu_open = create_signal(false);

    let all_participants = create_memo(move || {
        let list = voice_ctx.participants.get_clone();
        if !list.is_empty() {
            list
        } else {
            vec![VoiceParticipantView {
                user_id: user_profile.user_id.get().unwrap_or_else(|| {
                    gilvave_core::ids::UserId::from(gilvave_core::uuid::Uuid::nil())
                }),
                username: user_profile.username.get_clone(),
                is_muted: user_profile.is_muted.get(),
                is_deafened: user_profile.is_deafened.get(),
                is_speaking: voice_ctx.is_speaking.get(),
                is_camera_on: voice_ctx.is_camera_on.get(),
                is_screen_sharing: voice_ctx.is_screen_sharing.get(),
            }]
        }
    });

    // Speaking and mute updates must not remount a video that is already playing.
    let active_screen_sharers = create_selector(move || {
        let mut sharers: Vec<(
            gilvave_core::ids::UserId,
            String,
            Option<web_sys::MediaStream>,
            bool,
        )> = Vec::new();
        let me = user_profile.user_id.get();

        if voice_ctx.is_screen_sharing.get() {
            let my_id = me.unwrap_or_else(|| {
                gilvave_core::ids::UserId::from(gilvave_core::uuid::Uuid::nil())
            });
            sharers.push((
                my_id,
                user_profile.username.get_clone(),
                voice_ctx.local_screen_stream.get_clone(),
                true,
            ));
        }

        let participants = voice_ctx.participants.get_clone();
        voice_ctx.remote_screen_streams.with(|streams| {
            for p in &participants {
                if Some(p.user_id) == me {
                    continue;
                }
                let stream = streams.get(&p.user_id).cloned();
                if p.is_screen_sharing || stream.is_some() {
                    sharers.push((p.user_id, p.username.clone(), stream, false));
                }
            }
        });

        sharers
    });

    let screen_sharer = create_selector(move || {
        let sharers = active_screen_sharers.get_clone();
        if sharers.is_empty() {
            return None;
        }

        if let Some(selected_uid) = voice_ctx.selected_screen_user_id.get()
            && let Some(found) = sharers.iter().find(|(uid, _, _, _)| *uid == selected_uid)
        {
            return Some(found.clone());
        }

        if let Some(pinned_uid) = voice_ctx.pinned_user_id.get()
            && let Some(found) = sharers.iter().find(|(uid, _, _, _)| *uid == pinned_uid)
        {
            return Some(found.clone());
        }

        sharers
            .iter()
            .find(|(_, _, stream, is_me)| !*is_me && stream.is_some())
            .or_else(|| sharers.iter().find(|(_, _, _, is_me)| !*is_me))
            .or_else(|| sharers.first())
            .cloned()
    });

    // Clear spotlight pin once a pinned participant turns off both camera and screen share.
    let pinned_had_media = create_signal::<Option<gilvave_core::ids::UserId>>(None);
    create_effect(move || {
        let pinned_uid = voice_ctx.pinned_user_id.get();
        let my_uid = user_profile.user_id.get();
        let participants = all_participants.get_clone();
        let local_cam = voice_ctx.is_camera_on.get();
        let local_scr = voice_ctx.is_screen_sharing.get();

        match pinned_uid {
            Some(uid) => {
                let has_media = if Some(uid) == my_uid {
                    local_cam || local_scr
                } else {
                    participants
                        .iter()
                        .find(|p| p.user_id == uid)
                        .is_some_and(|p| p.is_camera_on || p.is_screen_sharing)
                };
                if has_media {
                    pinned_had_media.set(Some(uid));
                } else if pinned_had_media.get_untracked() == Some(uid) {
                    pinned_had_media.set(None);
                    voice_ctx.pinned_user_id.set(None);
                } else if pinned_had_media.get_untracked() != Some(uid) {
                    pinned_had_media.set(None);
                }
            }
            None => {
                if pinned_had_media.get_untracked().is_some() {
                    pinned_had_media.set(None);
                }
            }
        }
    });

    create_effect(move || {
        if let Some(selected_uid) = voice_ctx.selected_screen_user_id.get() {
            let still_sharing = active_screen_sharers
                .with(|sharers| sharers.iter().any(|(uid, _, _, _)| *uid == selected_uid));
            if !still_sharing {
                voice_ctx.selected_screen_user_id.set(None);
            }
        }
    });

    let pinned_participant = create_memo(move || {
        if let Some(pinned_uid) = voice_ctx.pinned_user_id.get() {
            all_participants
                .get_clone()
                .into_iter()
                .find(|p| p.user_id == pinned_uid)
        } else {
            None
        }
    });

    let remaining_participants = create_memo(move || {
        if let Some(pinned_uid) = voice_ctx.pinned_user_id.get() {
            all_participants
                .get_clone()
                .into_iter()
                .filter(|p| p.user_id != pinned_uid)
                .collect()
        } else {
            Vec::new()
        }
    });

    let grid_class = create_memo(move || match all_participants.with(|p| p.len()) {
        0 | 1 => "voice-participants-stage grid-1",
        2 => "voice-participants-stage grid-2",
        3 => "voice-participants-stage grid-3",
        4 => "voice-participants-stage grid-4",
        _ => "voice-participants-stage grid-multi",
    });

    let toggle_codec_menu = move |_| {
        is_codec_menu_open.update(|open| *open = !*open);
    };

    let set_codec = move |codec: VideoCodecPreference| {
        if !crate::voice::VoiceManager::supported_video_send_codecs().contains(&codec) {
            return;
        }
        let previous = voice_ctx.video_codec_preference.get_untracked();
        voice_ctx.video_codec_preference.set(codec);
        is_codec_menu_open.set(false);
        let save_codec = |c: VideoCodecPreference| {
            if let Some(storage) = web_sys::window()
                .and_then(|w| w.local_storage().ok())
                .flatten()
            {
                let val = match c {
                    VideoCodecPreference::Vp8 => "VP8",
                    VideoCodecPreference::H264 => "H264",
                    VideoCodecPreference::Vp9 => "VP9",
                    VideoCodecPreference::Av1 => "AV1",
                };
                let _ = storage.set_item("gilvave_video_codec", val);
            }
        };
        save_codec(codec);
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) = crate::voice::VoiceManager::update_active_video_codec(codec).await {
                web_sys::console::error_1(
                    &format!("[VoiceManager] Failed to switch active video codec: {err}").into(),
                );
                voice_ctx.video_codec_preference.set(previous);
                save_codec(previous);
            }
        });
    };

    let on_screen_fullscreen = move |_| {
        toggle_element_fullscreen(screen_stage_ref);
    };

    let on_toggle_focus_mode = move |_| {
        voice_ctx.is_focus_mode.update(|focus| *focus = !*focus);
    };

    let open_stream_context_menu = move |e: web_sys::MouseEvent| {
        e.prevent_default();
        e.stop_propagation();

        let audio_enabled = voice_ctx.is_screen_audio_enabled.get();
        let stream_muted = voice_ctx.is_screen_muted.get();
        let sharers = active_screen_sharers.get_clone();
        let current_selected = screen_sharer.get_clone().map(|(uid, _, _, _)| uid);

        let mut items = vec![
            ContextMenuItem {
                label: "Передавать звук системы".to_string(),
                icon: if audio_enabled { "check" } else { "square" },
                shortcut: None,
                danger: false,
                separator_above: false,
                on_click: Rc::new(move || {
                    let next = !audio_enabled;
                    wasm_bindgen_futures::spawn_local(async move {
                        if let Err(err) =
                            crate::voice::VoiceManager::set_screen_audio_enabled(voice_ctx, next)
                                .await
                        {
                            web_sys::console::error_1(
                                &format!("[VoiceManager] Screen audio toggle error: {err}").into(),
                            );
                        }
                    });
                }),
            },
            ContextMenuItem {
                label: if stream_muted {
                    "Включить звук трансляции".to_string()
                } else {
                    "Выключить звук трансляции".to_string()
                },
                icon: if stream_muted { "volume" } else { "volume_off" },
                shortcut: None,
                danger: false,
                separator_above: true,
                on_click: Rc::new(move || {
                    voice_ctx.is_screen_muted.update(|m| *m = !*m);
                }),
            },
        ];

        if sharers.len() > 1 {
            for (idx, (uid, name, _, is_me)) in sharers.into_iter().enumerate() {
                let is_current = current_selected == Some(uid);
                let label = if is_me {
                    format!("Смотреть: {name} (Вы)")
                } else {
                    format!("Смотреть: {name}")
                };
                items.push(ContextMenuItem {
                    label,
                    icon: if is_current { "check" } else { "screen" },
                    shortcut: None,
                    danger: false,
                    separator_above: idx == 0,
                    on_click: Rc::new(move || {
                        voice_ctx.selected_screen_user_id.set(Some(uid));
                    }),
                });
            }
        }

        context_menu.show(e.client_x(), e.client_y(), items);
    };

    let has_screen_share = create_selector(move || screen_sharer.with(|s| s.is_some()));

    view! {
        div(class="voice-connected-room") {
            div(class="voice-stage-viewport") {
                (move || {
                    if has_screen_share.get() {
                        view! {
                            div(class="voice-theater-layout") {
                                div(
                                    class="voice-screen-share-stage",
                                    r#ref=screen_stage_ref,
                                    on:contextmenu=open_stream_context_menu,
                                ) {
                                    div(class="screen-share-header") {
                                        div(class="screen-share-info") {
                                            ScreenShareIcon()
                                            (move || {
                                                if let Some((sharer_id, sharer_name, _, _)) =
                                                    screen_sharer.get_clone()
                                                {
                                                    view! {
                                                        span(class="sharer-name") { (format!("{sharer_name} транслирует экран")) }
                                                        span(class="live-badge") { "В ЭФИРЕ" }
                                                        (move || {
                                                            if active_screen_sharers.with(|s| s.len() > 1) {
                                                                view! {
                                                                    div(class="screen-sharer-tabs", role="tablist", aria-label="Активные трансляции") {
                                                                        (View::from(
                                                                            active_screen_sharers
                                                                                .get_clone()
                                                                                .into_iter()
                                                                                .map(|(uid, name, _, tab_is_me)| {
                                                                                    let is_active = uid == sharer_id;
                                                                                    let tab_label = if tab_is_me {
                                                                                        format!("{name} (Вы)")
                                                                                    } else {
                                                                                        name
                                                                                    };
                                                                                    view! {
                                                                                        button(
                                                                                            r#type="button",
                                                                                            class=classes(vec![
                                                                                                "screen-sharer-tab".into(),
                                                                                                ("active", is_active.into()).into(),
                                                                                            ]),
                                                                                            on:click=move |_| {
                                                                                                voice_ctx.selected_screen_user_id.set(Some(uid));
                                                                                            },
                                                                                        ) {
                                                                                            (tab_label)
                                                                                        }
                                                                                    }
                                                                                })
                                                                                .collect::<Vec<_>>(),
                                                                        ))
                                                                    }
                                                                }
                                                            } else {
                                                                view! {}
                                                            }
                                                        })
                                                    }
                                                } else {
                                                    view! {}
                                                }
                                            })
                                        }
                                        div(class="screen-share-actions") {
                                            ScreenVolumeControl()
                                            button(
                                                class=classes(vec![
                                                    "theater-action-btn".into(),
                                                    ("active", voice_ctx.is_focus_mode.into()).into(),
                                                ]),
                                                title=move || if voice_ctx.is_focus_mode.get() { "Показать участников" } else { "Режим кинотеатра" },
                                                on:click=on_toggle_focus_mode,
                                            ) {
                                                span { (move || if voice_ctx.is_focus_mode.get() { "Сетка" } else { "Кинотеатр" }) }
                                            }
                                            button(
                                                class="theater-action-btn",
                                                title="На весь экран",
                                                on:click=on_screen_fullscreen,
                                            ) {
                                                FullscreenIcon()
                                            }
                                        }
                                    }
                                    (move || {
                                        if let Some((sharer_id, _, screen_stream, is_local)) =
                                            screen_sharer.get_clone()
                                        {
                                            view! {
                                                ScreenShareVideo(
                                                    sharer_id=sharer_id,
                                                    is_local=is_local,
                                                    stream=screen_stream,
                                                )
                                            }
                                        } else {
                                            view! {}
                                        }
                                    })
                                }

                                (if !voice_ctx.is_focus_mode.get() {
                                    view! {
                                        div(class="voice-filmstrip-strip") {
                                            Keyed(
                                                list=all_participants,
                                                view=|p| view! {
                                                    ParticipantCard(
                                                        participant=p,
                                                        is_spotlight=false,
                                                        is_filmstrip=true,
                                                    )
                                                },
                                                key=|p| p.user_id,
                                            )
                                        }
                                    }
                                } else {
                                    view! {}
                                })
                            }
                        }
                    } else if let Some(pinned_p) = pinned_participant.get_clone() {
                        let has_remaining = create_memo(move || !remaining_participants.with(|r| r.is_empty()));
                        view! {
                            div(class="voice-spotlight-layout") {
                                div(class="voice-spotlight-stage") {
                                    ParticipantCard(
                                        participant=pinned_p,
                                        is_spotlight=true,
                                        is_filmstrip=false,
                                    )
                                }

                                (if has_remaining.get() {
                                    view! {
                                        div(class="voice-filmstrip-strip") {
                                            Keyed(
                                                list=remaining_participants,
                                                view=|p| view! {
                                                    ParticipantCard(
                                                        participant=p,
                                                        is_spotlight=false,
                                                        is_filmstrip=true,
                                                    )
                                                },
                                                key=|p| p.user_id,
                                            )
                                        }
                                    }
                                } else {
                                    view! {}
                                })
                            }
                        }
                    } else {
                        let active_grid_class = grid_class.get();
                        view! {
                            div(class=active_grid_class) {
                                Keyed(
                                    list=all_participants,
                                    view=|p| view! {
                                        ParticipantCard(
                                            participant=p,
                                            is_spotlight=false,
                                            is_filmstrip=false,
                                        )
                                    },
                                    key=|p| p.user_id,
                                )
                            }
                        }
                    }
                })
            }

            // Bottom Controls Floating Dock
            div(class="voice-dock-controls") {
                button(
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("off", user_profile.is_muted.into()).into(),
                    ]),
                    on:click=on_toggle_mic,
                    title=if user_profile.is_muted.get() { "Включить микрофон" } else { "Выключить микрофон" },
                ) {
                    (if user_profile.is_muted.get() {
                        view! { MicOffIcon() }
                    } else {
                        view! { MicIcon() }
                    })
                    span {
                        (if user_profile.is_muted.get() {
                            "Вкл. микрофон"
                        } else {
                            "Микрофон"
                        })
                    }
                }

                button(
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("off", user_profile.is_deafened.into()).into(),
                    ]),
                    on:click=on_toggle_deafen,
                    title=if user_profile.is_deafened.get() { "Включить звук" } else { "Выключить звук" },
                ) {
                    (if user_profile.is_deafened.get() {
                        view! { HeadphonesOffIcon() }
                    } else {
                        view! { HeadphonesIcon() }
                    })
                    span {
                        (if user_profile.is_deafened.get() {
                            "Вкл. звук"
                        } else {
                            "Звук"
                        })
                    }
                }

                // Camera Toggle
                button(
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("active", voice_ctx.is_camera_on.into()).into(),
                    ]),
                    on:click=on_toggle_camera,
                    title=if voice_ctx.is_camera_on.get() { "Выключить камеру" } else { "Включить камеру" },
                ) {
                    (if voice_ctx.is_camera_on.get() {
                        view! { VideoIcon() }
                    } else {
                        view! { VideoOffIcon() }
                    })
                    span {
                        (if voice_ctx.is_camera_on.get() {
                            "Камера вкл."
                        } else {
                            "Камера"
                        })
                    }
                }

                // Screen Share Toggle
                button(
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("active", voice_ctx.is_screen_sharing.into()).into(),
                    ]),
                    on:click=on_toggle_screen,
                    on:contextmenu=open_stream_context_menu,
                    title=if voice_ctx.is_screen_sharing.get() {
                        "Остановить демонстрацию (ПКМ: звук системы)"
                    } else {
                        "Демонстрация экрана (ПКМ: звук системы)"
                    },
                ) {
                    (if voice_ctx.is_screen_sharing.get() {
                        view! { ScreenShareIcon() }
                    } else {
                        view! { ScreenShareOffIcon() }
                    })
                    span {
                        (if voice_ctx.is_screen_sharing.get() {
                            "Экран вкл."
                        } else {
                            "Экран"
                        })
                    }
                }

                // Dynamic Codec Selector Popover
                div(class="voice-codec-selector-wrapper") {
                    button(
                        class=classes(vec![
                            "voice-control-btn codec-btn".into(),
                            ("active", is_codec_menu_open.into()).into(),
                        ]),
                        on:click=toggle_codec_menu,
                        title="Выбрать видеокодек для трансляций",
                    ) {
                        GearIcon()
                        span { (voice_ctx.video_codec_preference.get().short_name()) }
                    }

                    (if is_codec_menu_open.get() {
                        let codec_options = [
                            (
                                VideoCodecPreference::Vp8,
                                "VP8",
                                "recommended",
                                "Рекомендуется",
                                "Высокая совместимость со всеми браузерами",
                            ),
                            (
                                VideoCodecPreference::H264,
                                "H.264",
                                "hardware",
                                "GPU Ускорение",
                                "Минимальная нагрузка на процессор",
                            ),
                            (
                                VideoCodecPreference::Vp9,
                                "VP9",
                                "hd",
                                "HD Четкость",
                                "Улучшенное сжатие для высокого разрешения",
                            ),
                            (
                                VideoCodecPreference::Av1,
                                "AV1",
                                "modern",
                                "Новейший",
                                "Максимальная эффективность сжатия нового поколения",
                            ),
                        ];
                        let supported_snapshot = crate::voice::VoiceManager::supported_video_send_codecs();
                        view! {
                            div(class="voice-codec-popover") {
                                div(class="codec-popover-title") { "Видеокодек WebRTC" }
                                div(class="codec-popover-desc") { "Применяется сразу ко всем вашим трансляциям" }

                                (View::from(
                                    codec_options
                                        .into_iter()
                                        .map(|(pref, name, tag_class, tag_label, details)| {
                                            let is_supported = supported_snapshot.contains(&pref);
                                            let effective_tag_class = if is_supported {
                                                format!("codec-tag {tag_class}")
                                            } else {
                                                "codec-tag".to_string()
                                            };
                                            let effective_tag = if is_supported {
                                                tag_label
                                            } else {
                                                "Не поддерживается"
                                            };
                                            view! {
                                                button(
                                                    class=classes(vec![
                                                        "codec-option".into(),
                                                        ("selected", (voice_ctx.video_codec_preference.get() == pref).into()).into(),
                                                    ]),
                                                    disabled=!is_supported,
                                                    on:click=move |_| set_codec(pref),
                                                ) {
                                                    div(class="codec-option-header") {
                                                        span(class="codec-name") { (name) }
                                                        span(class=effective_tag_class) { (effective_tag) }
                                                    }
                                                    span(class="codec-details") { (details) }
                                                }
                                            }
                                        })
                                        .collect::<Vec<_>>(),
                                ))
                            }
                        }
                    } else {
                        view! {}
                    })
                }

                button(
                    class="voice-control-btn disconnect-btn",
                    on:click=on_disconnect,
                    title="Покинуть голосовой канал",
                ) {
                    PhoneOffIcon()
                    span { "Отключиться" }
                }
            }
        }
    }
}
