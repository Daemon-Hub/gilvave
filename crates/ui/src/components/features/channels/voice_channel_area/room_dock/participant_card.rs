use gilvave_core::dto::voice::{CameraFacing, VoiceParticipantView};
use sycamore::prelude::*;

use crate::components::{
    common::{ServerContext, UserProfileContext, VoiceContext, classes, resolve_user_avatar},
    ui::icons::{
        FullscreenIcon, HeadphonesOffIcon, MicOffIcon, PinIcon, ScreenShareIcon, VideoIcon,
    },
};

use super::{toggle_element_fullscreen, video_tiles::VideoTile};

#[component(inline_props)]
pub(super) fn ParticipantCard(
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

    let is_mirrored_local = create_memo(move || {
        if !is_me {
            return false;
        }
        let sel_id = voice_ctx.selected_camera_id.get_clone();
        let facing = voice_ctx.available_cameras.with(|cams| {
            sel_id
                .as_ref()
                .and_then(|id| cams.iter().find(|c| &c.id == id))
                .or_else(|| cams.first())
                .map(|c| c.facing)
        });
        facing != Some(CameraFacing::Back)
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

    let on_card_activate = move || {
        if is_filmstrip {
            let sharing = is_screen_sharing.get_untracked();
            if sharing {
                voice_ctx.selected_screen_user_id.set(Some(user_id));
            } else {
                voice_ctx.pinned_user_id.set(Some(user_id));
            }
        }
    };

    let on_card_click = move |_| {
        on_card_activate();
    };

    let on_card_keydown = move |e: web_sys::KeyboardEvent| {
        if is_filmstrip && (e.key() == "Enter" || e.key() == " ") {
            e.prevent_default();
            on_card_activate();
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
            tabindex=if is_filmstrip { "0" } else { "-1" },
            role=if is_filmstrip { "button" } else { "group" },
            aria-label=move || {
                if is_filmstrip {
                    format!("Закрепить участника {}", username_sig.get_clone())
                } else {
                    username_sig.get_clone()
                }
            },
            class=classes(vec![
                "voice-participant-card".into(),
                ("has-video", has_video.into()).into(),
                ("spotlight", is_spotlight.into()).into(),
                ("filmstrip-card", is_filmstrip.into()).into(),
                ("is-speaking", is_speaking.into()).into(),
                ("is-pinned", is_pinned.into()).into(),
            ]),
            on:click=on_card_click,
            on:keydown=on_card_keydown,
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
                    let mirror_video = is_mirrored_local.get();
                    view! {
                        div(class="participant-video-container") {
                            VideoTile(stream=stream, is_mirrored=mirror_video)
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
