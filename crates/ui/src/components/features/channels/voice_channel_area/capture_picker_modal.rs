//! In-app capture source picker modal populated by `crates/media-native` on Desktop/Android.

use gilvave_core::dto::voice::{
    CaptureTargetInfo, CaptureTargetKind, VideoFpsPreset, VideoResolutionPreset,
    VideoStreamQuality, VoiceVideoTrackKind,
};
use sycamore::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};

use crate::{
    components::common::{UiModalContext, VoiceContext, classes},
    components::ui::context_menu::show_toast,
    voice::{VoiceManager, native_bridge},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerTab {
    Monitors,
    Windows,
}

fn persist_screen_quality(quality: VideoStreamQuality) {
    if let Some(storage) = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
        && let Ok(json) = serde_json::to_string(&quality)
    {
        let _ = storage.set_item("gilvave_screen_quality", &json);
    }
}

#[component]
pub(crate) fn CapturePickerModal() -> View {
    let voice_ctx = use_context::<VoiceContext>();
    let modal_ctx = use_context::<UiModalContext>();
    let active_tab = create_signal(PickerTab::Monitors);
    let is_refreshing = create_signal(false);

    create_effect(move || {
        if !voice_ctx.is_capture_picker_open.get() {
            return;
        }
        let has_monitors = voice_ctx
            .capture_targets
            .with_untracked(|list| list.iter().any(|t| t.kind == CaptureTargetKind::Monitor));
        if !has_monitors {
            active_tab.set(PickerTab::Windows);
        }

        let Some(window) = web_sys::window() else {
            return;
        };
        let on_keydown =
            Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
                if e.key() == "Escape" {
                    wasm_bindgen_futures::spawn_local(async move {
                        voice_ctx.is_capture_picker_open.set(false);
                    });
                }
            });
        let _ =
            window.add_event_listener_with_callback("keydown", on_keydown.as_ref().unchecked_ref());
        on_cleanup(move || {
            let _ = window.remove_event_listener_with_callback(
                "keydown",
                on_keydown.as_ref().unchecked_ref(),
            );
        });
    });

    let on_close = move |_| {
        voice_ctx.is_capture_picker_open.set(false);
    };

    let on_refresh = move |_| {
        if is_refreshing.get_untracked() {
            return;
        }
        is_refreshing.set(true);
        wasm_bindgen_futures::spawn_local(async move {
            match native_bridge::list_capture_targets().await {
                Ok(targets) => voice_ctx.capture_targets.set(targets),
                Err(err) => {
                    web_sys::console::error_1(
                        &format!("[VOICE] Failed to refresh capture targets: {err}").into(),
                    );
                    show_toast(
                        &modal_ctx,
                        true,
                        "Не удалось обновить список экранов и окон.".into(),
                    );
                }
            }
            is_refreshing.set(false);
        });
    };

    let on_toggle_audio = move |_| {
        voice_ctx.is_screen_audio_enabled.update(|v| *v = !*v);
    };

    let select_resolution = move |res: VideoResolutionPreset| {
        let current_fps = voice_ctx.screen_quality.get_untracked().fps;
        let effective_fps = if res == VideoResolutionPreset::P480 {
            VideoFpsPreset::Fps30
        } else {
            current_fps
        };
        let next = VideoStreamQuality {
            resolution: res,
            fps: effective_fps,
            max_bitrate_bps: VideoStreamQuality::recommended_bitrate_bps(
                VoiceVideoTrackKind::Screen,
                res,
                effective_fps,
            ),
        };
        voice_ctx.screen_quality.set(next);
        persist_screen_quality(next);
    };

    let select_fps = move |fps: VideoFpsPreset| {
        let current_res = voice_ctx.screen_quality.get_untracked().resolution;
        let effective_fps =
            if current_res == VideoResolutionPreset::P480 && fps == VideoFpsPreset::Fps60 {
                VideoFpsPreset::Fps30
            } else {
                fps
            };
        let next = VideoStreamQuality {
            resolution: current_res,
            fps: effective_fps,
            max_bitrate_bps: VideoStreamQuality::recommended_bitrate_bps(
                VoiceVideoTrackKind::Screen,
                current_res,
                effective_fps,
            ),
        };
        voice_ctx.screen_quality.set(next);
        persist_screen_quality(next);
    };

    let on_select_target = move |target: CaptureTargetInfo| {
        voice_ctx.is_capture_picker_open.set(false);
        let target_id = target.id;
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(err) =
                VoiceManager::start_screen_share_with_target(voice_ctx, Some(target_id)).await
            {
                web_sys::console::error_1(&format!("[VOICE] Screen share error: {err}").into());
                show_toast(
                    &modal_ctx,
                    true,
                    "Не удалось запустить демонстрацию выбранного источника.".into(),
                );
            }
        });
    };

    let monitors = create_memo(move || {
        voice_ctx.capture_targets.with(|list| {
            list.iter()
                .filter(|t| t.kind == CaptureTargetKind::Monitor)
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    let windows = create_memo(move || {
        voice_ctx.capture_targets.with(|list| {
            list.iter()
                .filter(|t| t.kind == CaptureTargetKind::Window)
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    view! {
        (if voice_ctx.is_capture_picker_open.get() {
            let resolution_options = [
                VideoResolutionPreset::P480,
                VideoResolutionPreset::P720,
                VideoResolutionPreset::P1080,
                VideoResolutionPreset::P1440,
                VideoResolutionPreset::Source,
            ];
            let fps_options = [VideoFpsPreset::Fps30, VideoFpsPreset::Fps60];

            view! {
                div(
                    class="voice-capture-picker-overlay",
                    role="dialog",
                    aria-modal="true",
                    aria-label="Выбор источника демонстрации экрана",
                    on:click=on_close,
                ) {
                    div(
                        class="voice-capture-picker-modal",
                        on:click=|e: web_sys::MouseEvent| e.stop_propagation(),
                    ) {
                        div(class="capture-picker-header") {
                            h3(class="capture-picker-title") { "Демонстрация экрана" }
                            div(class="capture-picker-header-actions") {
                                button(
                                    r#type="button",
                                    class="capture-picker-refresh-btn",
                                    disabled=move || is_refreshing.get(),
                                    on:click=on_refresh,
                                ) {
                                    (move || if is_refreshing.get() { "Обновление..." } else { "Обновить" })
                                }
                                button(
                                    r#type="button",
                                    class="capture-picker-close-btn",
                                    aria-label="Закрыть окно выбора источника",
                                    on:click=on_close,
                                ) { "✕" }
                            }
                        }

                        div(class="capture-picker-tabs", role="tablist", aria-label="Тип источника захвата") {
                            button(
                                r#type="button",
                                role="tab",
                                aria-selected=move || if active_tab.get() == PickerTab::Monitors { "true" } else { "false" },
                                class=classes(vec![
                                    "capture-picker-tab".into(),
                                    ("active", (move || active_tab.get() == PickerTab::Monitors).into()).into(),
                                ]),
                                on:click=move |_| active_tab.set(PickerTab::Monitors),
                            ) {
                                (move || format!("Экраны ({})", monitors.with(Vec::len)))
                            }
                            button(
                                r#type="button",
                                role="tab",
                                aria-selected=move || if active_tab.get() == PickerTab::Windows { "true" } else { "false" },
                                class=classes(vec![
                                    "capture-picker-tab".into(),
                                    ("active", (move || active_tab.get() == PickerTab::Windows).into()).into(),
                                ]),
                                on:click=move |_| active_tab.set(PickerTab::Windows),
                            ) {
                                (move || format!("Окна приложений ({})", windows.with(Vec::len)))
                            }
                        }

                        div(class="capture-picker-body") {
                            (move || {
                                let list = match active_tab.get() {
                                    PickerTab::Monitors => monitors.get_clone(),
                                    PickerTab::Windows => windows.get_clone(),
                                };
                                if list.is_empty() {
                                    view! {
                                        div(class="capture-picker-empty") {
                                            "Доступные источники не найдены. Нажмите «Обновить»."
                                        }
                                    }
                                } else {
                                    let items = View::from(
                                        list.into_iter()
                                            .map(|target| {
                                                let title = target.title.clone();
                                                let dims = if target.width > 0 && target.height > 0 {
                                                    format!("{}x{}", target.width, target.height)
                                                } else {
                                                    "Источник".to_string()
                                                };
                                                let kind_class = match target.kind {
                                                    CaptureTargetKind::Monitor => "monitor",
                                                    CaptureTargetKind::Window => "window",
                                                };
                                                let thumb = target.thumbnail_data_url.clone();
                                                let alt_title = title.clone();
                                                let thumb_dims = dims.clone();

                                                view! {
                                                    button(
                                                        r#type="button",
                                                        class=classes(vec!["capture-target-card".into(), kind_class.into()]),
                                                        on:click=move |_| on_select_target(target.clone()),
                                                    ) {
                                                        div(class="capture-target-thumb-wrap") {
                                                            (if let Some(url) = thumb {
                                                                view! {
                                                                    img(
                                                                        src=url,
                                                                        alt=alt_title,
                                                                        class="capture-target-thumb",
                                                                    )
                                                                }
                                                            } else {
                                                                view! {
                                                                    div(class="capture-target-thumb-placeholder") {
                                                                        (thumb_dims)
                                                                    }
                                                                }
                                                            })
                                                        }
                                                        div(class="capture-target-info") {
                                                            span(class="capture-target-name") { (title) }
                                                            span(class="capture-target-meta") { (dims) }
                                                        }
                                                    }
                                                }
                                            })
                                            .collect::<Vec<_>>(),
                                    );
                                    view! {
                                        div(class="capture-picker-grid") {
                                            (items)
                                        }
                                    }
                                }
                            })
                        }

                        div(class="capture-picker-footer") {
                            div(class="capture-picker-quality-controls") {
                                div(class="capture-picker-control-group") {
                                    span(class="capture-picker-control-label") { "Разрешение" }
                                    div(class="capture-picker-pill-row") {
                                        (View::from(
                                            resolution_options
                                                .into_iter()
                                                .map(|res| {
                                                    view! {
                                                        button(
                                                            r#type="button",
                                                            class=classes(vec![
                                                                "capture-picker-pill".into(),
                                                                ("selected", (move || voice_ctx.screen_quality.get().resolution == res).into()).into(),
                                                            ]),
                                                            on:click=move |_| select_resolution(res),
                                                        ) {
                                                            (res.label())
                                                        }
                                                    }
                                                })
                                                .collect::<Vec<_>>(),
                                        ))
                                    }
                                }
                                div(class="capture-picker-control-group") {
                                    span(class="capture-picker-control-label") { "Частота" }
                                    div(class="capture-picker-pill-row") {
                                        (View::from(
                                            fps_options
                                                .into_iter()
                                                .map(|fps| {
                                                    let label = format!("{} FPS", fps.as_u16());
                                                    let is_disabled = move || {
                                                        fps == VideoFpsPreset::Fps60
                                                            && voice_ctx.screen_quality.get().resolution
                                                                == VideoResolutionPreset::P480
                                                    };
                                                    view! {
                                                        button(
                                                            r#type="button",
                                                            class=classes(vec![
                                                                "capture-picker-pill".into(),
                                                                ("selected", (move || voice_ctx.screen_quality.get().fps == fps && !is_disabled()).into()).into(),
                                                            ]),
                                                            disabled=is_disabled,
                                                            on:click=move |_| select_fps(fps),
                                                        ) {
                                                            (label)
                                                        }
                                                    }
                                                })
                                                .collect::<Vec<_>>(),
                                        ))
                                    }
                                }
                            }

                            label(class="capture-picker-checkbox-label") {
                                input(
                                    r#type="checkbox",
                                    prop:checked=move || voice_ctx.is_screen_audio_enabled.get(),
                                    on:change=on_toggle_audio,
                                )
                                span { "Передавать звук приложения или системы (стерео)" }
                            }
                        }
                    }
                }
            }
        } else {
            view! {}
        })
    }
}
