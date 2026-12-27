//! Connected voice channel room stage with participant cards, screen share theater, adaptive grid, and floating dock controls.

mod participant_card;
mod video_tiles;
mod volume_control;

use std::rc::Rc;
use sycamore::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};

use gilvave_core::dto::voice::{
    CameraDeviceInfo, VideoFpsPreset, VideoResolutionPreset, VideoStreamQuality,
    VoiceParticipantView, VoiceVideoTrackKind,
};

use crate::components::{
    common::{UiModalContext, UserProfileContext, VoiceConnectionStatus, VoiceContext, classes},
    ui::{
        context_menu::{ContextMenuContext, ContextMenuItem, show_toast},
        icons::{
            FullscreenIcon, GearIcon, HeadphonesIcon, HeadphonesOffIcon, MicIcon, MicOffIcon,
            PhoneOffIcon, ScreenShareIcon, ScreenShareOffIcon, VideoIcon, VideoOffIcon,
        },
    },
};

use participant_card::ParticipantCard;
use video_tiles::ScreenShareVideo;
use volume_control::ScreenVolumeControl;

#[component]
fn FlipCameraIcon() -> View {
    view! {
        svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
            path(d="M11 19H4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5")
            path(d="M13 5h7a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-5")
            circle(cx="12", cy="12", r="3")
            path(d="m18 22-3-3 3-3")
            path(d="m6 2 3 3-3 3")
        }
    }
}

pub(super) fn toggle_element_fullscreen(node_ref: NodeRef) {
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
    let modal_ctx = use_context::<UiModalContext>();
    let context_menu = use_context::<ContextMenuContext>();
    let screen_stage_ref = create_node_ref();
    let quality_popover_ref = create_node_ref();

    let is_codec_menu_open = voice_ctx.is_quality_menu_open;
    on_cleanup(move || {
        if is_codec_menu_open.is_alive() {
            is_codec_menu_open.set_silent(false);
        }
    });
    let settings_tab = create_signal(VoiceVideoTrackKind::Screen);
    let can_screen_share =
        crate::utils::is_tauri() || crate::voice::native_bridge::supports_web_display_media();
    let is_reconnecting = create_memo(move || {
        voice_ctx.connection_status.get() == VoiceConnectionStatus::Reconnecting
    });

    create_effect(move || {
        if !is_codec_menu_open.get() {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let on_keydown =
            Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
                if e.key() == "Escape" {
                    wasm_bindgen_futures::spawn_local(async move {
                        is_codec_menu_open.set(false);
                    });
                }
            });
        let on_mousedown =
            Closure::<dyn Fn(web_sys::MouseEvent)>::new(move |e: web_sys::MouseEvent| {
                let clicked_inside = quality_popover_ref
                    .try_get()
                    .and_then(|node| node.dyn_into::<web_sys::Node>().ok())
                    .zip(e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok()))
                    .is_some_and(|(wrapper, target)| wrapper.contains(Some(&target)));
                if !clicked_inside {
                    wasm_bindgen_futures::spawn_local(async move {
                        is_codec_menu_open.set(false);
                    });
                }
            });
        let _ =
            window.add_event_listener_with_callback("keydown", on_keydown.as_ref().unchecked_ref());
        let _ = window
            .add_event_listener_with_callback("mousedown", on_mousedown.as_ref().unchecked_ref());
        on_cleanup(move || {
            let _ = window.remove_event_listener_with_callback(
                "keydown",
                on_keydown.as_ref().unchecked_ref(),
            );
            let _ = window.remove_event_listener_with_callback(
                "mousedown",
                on_mousedown.as_ref().unchecked_ref(),
            );
        });
    });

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
                camera_quality: None,
                screen_quality: None,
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

    let grid_class = create_selector(move || match all_participants.with(|p| p.len()) {
        0 | 1 => "voice-participants-stage grid-1",
        2 => "voice-participants-stage grid-2",
        3 => "voice-participants-stage grid-3",
        4 => "voice-participants-stage grid-4",
        5 | 6 => "voice-participants-stage grid-multi grid-5-6",
        _ => "voice-participants-stage grid-multi",
    });

    let toggle_codec_menu = move |_| {
        let will_open = !is_codec_menu_open.get_untracked();
        is_codec_menu_open.set(will_open);
        if will_open {
            wasm_bindgen_futures::spawn_local(async move {
                crate::voice::VoiceManager::refresh_cameras(voice_ctx).await;
            });
        }
    };

    let on_cycle_camera = move |_| {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) = crate::voice::VoiceManager::cycle_camera(voice_ctx).await {
                web_sys::console::error_1(
                    &format!("[VoiceManager] Failed to cycle camera: {err}").into(),
                );
                show_toast(&modal_ctx, true, "Не удалось переключить камеру.".into());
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

    let active_screen_quality = create_memo(move || {
        let (sharer_id, _, _, is_local) = screen_sharer.get_clone()?;
        if is_local {
            Some(voice_ctx.screen_quality.get())
        } else {
            voice_ctx.participants.with(|list| {
                list.iter()
                    .find(|p| p.user_id == sharer_id)
                    .and_then(|p| p.screen_quality)
            })
        }
    });

    let apply_stream_quality = move |tab: VoiceVideoTrackKind,
                                     resolution: VideoResolutionPreset,
                                     fps: VideoFpsPreset| {
        let effective_fps = if resolution == VideoResolutionPreset::P480 {
            VideoFpsPreset::Fps30
        } else {
            fps
        };
        let next_quality = VideoStreamQuality {
            resolution,
            fps: effective_fps,
            max_bitrate_bps: VideoStreamQuality::recommended_bitrate_bps(
                tab,
                resolution,
                effective_fps,
            ),
        };
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) =
                crate::voice::VoiceManager::set_stream_quality(voice_ctx, tab, next_quality).await
            {
                web_sys::console::error_1(
                    &format!("[VoiceManager] Failed to update stream quality: {err}").into(),
                );
                show_toast(
                    &modal_ctx,
                    true,
                    "Не удалось переключить качество трансляции.".into(),
                );
            }
        });
    };

    let has_screen_share = create_selector(move || screen_sharer.with(|s| s.is_some()));

    view! {
        div(class="voice-connected-room") {
            (if is_reconnecting.get() {
                view! {
                    div(class="voice-reconnecting-banner", role="status", aria-live="polite") {
                        span(class="voice-reconnecting-dot") {}
                        span { "Переподключение к голосовому серверу..." }
                    }
                }
            } else {
                view! {}
            })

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
                                                if let Some((sharer_id, sharer_name, _, is_local)) =
                                                    screen_sharer.get_clone()
                                                {
                                                    let quality_opt = active_screen_quality.get();
                                                    view! {
                                                        span(class="sharer-name") { (format!("{sharer_name} транслирует экран")) }
                                                        span(class="live-badge") { "В ЭФИРЕ" }
                                                        (if is_local {
                                                            let q_label = if voice_ctx.is_switching_quality.get() {
                                                                "Применение...".to_string()
                                                            } else if let Some(q) = quality_opt {
                                                                format!("{} • {} FPS", q.resolution.label(), q.fps.as_u16())
                                                            } else {
                                                                "Настройки качества".to_string()
                                                            };
                                                            view! {
                                                                button(
                                                                    r#type="button",
                                                                    class="stream-quality-badge interactive",
                                                                    title="Изменить качество трансляции",
                                                                    on:click=move |_| {
                                                                        settings_tab.set(VoiceVideoTrackKind::Screen);
                                                                        is_codec_menu_open.update(|open| *open = !*open);
                                                                    },
                                                                ) {
                                                                    (q_label)
                                                                }
                                                            }
                                                        } else if let Some(q) = quality_opt {
                                                            let q_label = format!(
                                                                "{} • {} FPS",
                                                                q.resolution.label(),
                                                                q.fps.as_u16()
                                                            );
                                                            view! {
                                                                span(class="stream-quality-badge") { (q_label) }
                                                            }
                                                        } else {
                                                            view! {}
                                                        })
                                                        (move || {
                                                            if active_screen_sharers.with(|s| s.len() > 1) {
                                                                view! {
                                                                    div(class="screen-sharer-tabs", role="group", aria-label="Активные трансляции", data-no-swipe="") {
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
                                                                                    let tab_title = tab_label.clone();
                                                                                    view! {
                                                                                        button(
                                                                                            r#type="button",
                                                                                            title=tab_title,
                                                                                            aria-pressed=if is_active { "true" } else { "false" },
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
                                        div(class="voice-filmstrip-strip", data-no-swipe="") {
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
                                        div(class="voice-filmstrip-strip", data-no-swipe="") {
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
                    r#type="button",
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("off", user_profile.is_muted.into()).into(),
                    ]),
                    on:click=on_toggle_mic,
                    title=move || if user_profile.is_muted.get() { "Включить микрофон" } else { "Выключить микрофон" },
                    aria-label=move || if user_profile.is_muted.get() { "Включить микрофон" } else { "Выключить микрофон" },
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
                    r#type="button",
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("off", user_profile.is_deafened.into()).into(),
                    ]),
                    on:click=on_toggle_deafen,
                    title=move || if user_profile.is_deafened.get() { "Включить звук" } else { "Выключить звук" },
                    aria-label=move || if user_profile.is_deafened.get() { "Включить звук" } else { "Выключить звук" },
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
                    r#type="button",
                    class=classes(vec![
                        "voice-control-btn".into(),
                        ("active", voice_ctx.is_camera_on.into()).into(),
                    ]),
                    on:click=on_toggle_camera,
                    title=move || if voice_ctx.is_camera_on.get() { "Выключить камеру" } else { "Включить камеру" },
                    aria-label=move || if voice_ctx.is_camera_on.get() { "Выключить камеру" } else { "Включить камеру" },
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

                (if voice_ctx.is_camera_on.get() && voice_ctx.available_cameras.with(|c| c.len() >= 2) {
                    view! {
                        button(
                            r#type="button",
                            class="voice-control-btn camera-flip-btn",
                            on:click=on_cycle_camera,
                            title="Переключить камеру",
                            aria-label="Переключить камеру",
                        ) {
                            FlipCameraIcon()
                            span { "Ракурс" }
                        }
                    }
                } else {
                    view! {}
                })

                (if can_screen_share {
                    view! {
                        button(
                            r#type="button",
                            class=classes(vec![
                                "voice-control-btn".into(),
                                ("active", voice_ctx.is_screen_sharing.into()).into(),
                            ]),
                            on:click=on_toggle_screen,
                            on:contextmenu=open_stream_context_menu,
                            aria-label=move || if voice_ctx.is_screen_sharing.get() { "Остановить демонстрацию" } else { "Демонстрация экрана" },
                            title=move || if voice_ctx.is_screen_sharing.get() {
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
                    }
                } else {
                    view! {}
                })

                // Stream Quality Selector Popover
                div(class="voice-codec-selector-wrapper", r#ref=quality_popover_ref) {
                    button(
                        r#type="button",
                        class=classes(vec![
                            "voice-control-btn codec-btn".into(),
                            ("active", is_codec_menu_open.into()).into(),
                        ]),
                        on:click=toggle_codec_menu,
                        title="Настроить разрешение и частоту кадров",
                        aria-label="Качество видео",
                        aria-haspopup="dialog",
                        aria-expanded=move || if is_codec_menu_open.get() { "true" } else { "false" },
                    ) {
                        GearIcon()
                        span {
                            (if voice_ctx.is_screen_sharing.get() {
                                let q = voice_ctx.screen_quality.get();
                                format!("{} {}", q.resolution.label(), q.fps.as_u16())
                            } else {
                                "Качество".to_string()
                            })
                        }
                    }

                    (if is_codec_menu_open.get() {
                        let active_tab = settings_tab.get();
                        let current_quality = match active_tab {
                            VoiceVideoTrackKind::Screen => voice_ctx.screen_quality.get(),
                            VoiceVideoTrackKind::Camera => voice_ctx.camera_quality.get(),
                        };
                        let cameras = voice_ctx.available_cameras.get_clone();
                        let selected_cam_id = voice_ctx.selected_camera_id.get_clone();
                        let active_cam_caps = voice_ctx.active_camera_capabilities.get();
                        let active_cam_info: Option<CameraDeviceInfo> = selected_cam_id
                            .as_ref()
                            .and_then(|id| cameras.iter().find(|c| &c.id == id).cloned())
                            .or_else(|| cameras.first().cloned())
                            .map(|mut cam| {
                                if let Some((w, h, fps)) = active_cam_caps {
                                    if w > 0 && h > 0 {
                                        cam.max_width = Some(w);
                                        cam.max_height = Some(h);
                                    }
                                    if fps > 0 {
                                        cam.max_fps = Some(fps);
                                    }
                                }
                                cam
                            });

                        let res_options: Vec<VideoResolutionPreset> = match active_tab {
                            VoiceVideoTrackKind::Screen => vec![
                                VideoResolutionPreset::P480,
                                VideoResolutionPreset::P720,
                                VideoResolutionPreset::P1080,
                                VideoResolutionPreset::P1440,
                                VideoResolutionPreset::Source,
                            ],
                            VoiceVideoTrackKind::Camera => active_cam_info.as_ref().map_or_else(
                                || {
                                    vec![
                                        VideoResolutionPreset::P480,
                                        VideoResolutionPreset::P720,
                                        VideoResolutionPreset::P1080,
                                    ]
                                },
                                CameraDeviceInfo::available_camera_resolutions,
                            ),
                        };
                        let res_buttons = View::from(
                            res_options
                                .into_iter()
                                .map(|res| {
                                    let unsupported = active_tab == VoiceVideoTrackKind::Camera
                                        && active_cam_info
                                            .as_ref()
                                            .is_some_and(|c| !c.supports_resolution(res));
                                    let is_selected = current_quality.resolution == res && !unsupported;
                                    let label = res.label();
                                    let target_fps = current_quality.fps;
                                    let tip = if unsupported {
                                        "Не поддерживается выбранной камерой"
                                    } else {
                                        label
                                    };
                                    view! {
                                        button(
                                            r#type="button",
                                            class=classes(vec![
                                                "quality-preset-btn".into(),
                                                ("selected", is_selected.into()).into(),
                                            ]),
                                            disabled=unsupported,
                                            title=tip,
                                            on:click=move |_| apply_stream_quality(active_tab, res, target_fps),
                                        ) { (label) }
                                    }
                                })
                                .collect::<Vec<_>>(),
                        );

                        let is_480p = current_quality.resolution == VideoResolutionPreset::P480;
                        let fps_buttons = View::from(
                            [VideoFpsPreset::Fps30, VideoFpsPreset::Fps60]
                                .into_iter()
                                .map(|fps| {
                                    let cam_blocks_fps = active_tab == VoiceVideoTrackKind::Camera
                                        && active_cam_info.as_ref().is_some_and(|c| {
                                            !c.supports_fps(current_quality.resolution, fps)
                                        });
                                    let disabled =
                                        (is_480p && fps == VideoFpsPreset::Fps60) || cam_blocks_fps;
                                    let is_selected = current_quality.fps == fps && !disabled;
                                    let label = format!("{} FPS", fps.as_u16());
                                    let target_res = current_quality.resolution;
                                    let tip = if disabled {
                                        "Не поддерживается камерой или режимом 480p"
                                    } else {
                                        "Частота кадров"
                                    };
                                    view! {
                                        button(
                                            r#type="button",
                                            class=classes(vec![
                                                "quality-preset-btn fps".into(),
                                                ("selected", is_selected.into()).into(),
                                            ]),
                                            disabled=disabled,
                                            title=tip,
                                            on:click=move |_| apply_stream_quality(active_tab, target_res, fps),
                                        ) { (label) }
                                    }
                                })
                                .collect::<Vec<_>>(),
                        );

                        let camera_picker_view = if active_tab == VoiceVideoTrackKind::Camera
                            && cameras.len() >= 2
                        {
                            let active_id_for_list = active_cam_info
                                .as_ref()
                                .map(|c| c.id.clone())
                                .unwrap_or_default();
                            let cam_btns = View::from(
                                cameras
                                    .into_iter()
                                    .map(|cam| {
                                        let cam_id = cam.id.clone();
                                        let is_selected = cam_id == active_id_for_list;
                                        let label = if cam.label.trim().is_empty() {
                                            cam.facing.label_ru().to_string()
                                        } else {
                                            cam.label
                                        };
                                        view! {
                                            button(
                                                r#type="button",
                                                class=classes(vec![
                                                    "quality-camera-btn".into(),
                                                    ("selected", is_selected.into()).into(),
                                                ]),
                                                on:click=move |_| {
                                                    let cid = cam_id.clone();
                                                    wasm_bindgen_futures::spawn_local(async move {
                                                        if let Err(err) = crate::voice::VoiceManager::switch_camera(voice_ctx, cid).await {
                                                            web_sys::console::error_1(
                                                                &format!("[VoiceManager] Failed to select camera: {err}").into(),
                                                            );
                                                            show_toast(&modal_ctx, true, "Не удалось выбрать камеру.".into());
                                                        }
                                                    });
                                                },
                                            ) { (label) }
                                        }
                                    })
                                    .collect::<Vec<_>>(),
                            );
                            view! {
                                div(class="quality-camera-picker", role="group", aria-label="Выбор камеры") {
                                    (cam_btns)
                                }
                            }
                        } else {
                            view! {}
                        };

                        let bitrate_mbps = format!(
                            "{:.1} Мбит/с",
                            f64::from(current_quality.max_bitrate_bps) / 1_000_000.0
                        );
                        let auto_codec_name = crate::voice::VoiceManager::choose_optimal_video_codec(
                            current_quality,
                            &crate::voice::VoiceManager::supported_video_send_codecs(),
                        )
                        .short_name();
                        let actual_stats = match active_tab {
                            VoiceVideoTrackKind::Screen => voice_ctx.actual_screen_stats.get(),
                            VoiceVideoTrackKind::Camera => voice_ctx.actual_camera_stats.get(),
                        };
                        let telemetry_text = if voice_ctx.is_switching_quality.get() {
                            "Применение режима...".to_string()
                        } else if let Some((w, h, fps)) = actual_stats {
                            format!("Цель {bitrate_mbps} • Факт {w}x{h} {fps} FPS • {auto_codec_name}")
                        } else if active_tab == VoiceVideoTrackKind::Camera
                            && let Some(ref cam) = active_cam_info
                            && let (Some(mw), Some(mh)) = (cam.max_width, cam.max_height)
                        {
                            let fps_str = cam
                                .max_fps
                                .map_or_else(String::new, |f| format!(" {f} FPS"));
                            format!("Макс. камеры {mw}x{mh}{fps_str} • {auto_codec_name}")
                        } else {
                            format!("Цель {bitrate_mbps} • Авто-кодек {auto_codec_name}")
                        };

                        view! {
                            div(
                                class="voice-codec-popover", data-no-swipe="",
                                role="dialog",
                                aria-label="Настройки разрешения и частоты кадров",
                            ) {
                                div(class="codec-popover-title") { "Качество трансляции" }
                                div(class="quality-target-tabs", role="tablist", aria-label="Источник видео") {
                                    button(
                                        r#type="button",
                                        role="tab",
                                        aria-selected=if active_tab == VoiceVideoTrackKind::Screen { "true" } else { "false" },
                                        class=classes(vec![
                                            "quality-tab-btn".into(),
                                            ("active", (active_tab == VoiceVideoTrackKind::Screen).into()).into(),
                                        ]),
                                        on:click=move |_| settings_tab.set(VoiceVideoTrackKind::Screen),
                                    ) { "Экран" }
                                    button(
                                        r#type="button",
                                        role="tab",
                                        aria-selected=if active_tab == VoiceVideoTrackKind::Camera { "true" } else { "false" },
                                        class=classes(vec![
                                            "quality-tab-btn".into(),
                                            ("active", (active_tab == VoiceVideoTrackKind::Camera).into()).into(),
                                        ]),
                                        on:click=move |_| settings_tab.set(VoiceVideoTrackKind::Camera),
                                    ) { "Камера" }
                                }

                                (camera_picker_view)

                                div(class="quality-preset-grid") {
                                    (res_buttons)
                                }
                                div(class="quality-fps-row") {
                                    (fps_buttons)
                                }
                                div(class="quality-telemetry-row") {
                                    (telemetry_text)
                                }
                            }
                        }
                    } else {
                        view! {}
                    })
                }

                button(
                    r#type="button",
                    class="voice-control-btn disconnect-btn",
                    on:click=on_disconnect,
                    title="Покинуть голосовой канал",
                    aria-label="Покинуть голосовой канал",
                ) {
                    PhoneOffIcon()
                    span { "Отключиться" }
                }
            }
        }
    }
}
