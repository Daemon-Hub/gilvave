use gilvave_core::dto::command::{CommandArgs, CommandResponse, CommandResult};
use sycamore::prelude::*;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

use crate::components::common::{UiModalContext, media::parse_file_id_from_url};
use crate::utils::{invoke_command, is_tauri};

#[cfg(target_arch = "wasm32")]
use super::scroll_messages_list_if_near_bottom;
use super::{create_alive_flag, resolve_canonical_media_url};

/// Индивидуальное изображение сообщения с локальным дисковым кешированием,
/// размытой карточкой-заглушкой и крутящимся спиннером во время загрузки.
#[component(inline_props)]
pub fn ChatMessageImage(name: String, url: String, modal_ctx: UiModalContext) -> View {
    let file_id = parse_file_id_from_url(&url)
        .map(|id| id.to_string())
        .unwrap_or_else(|| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            url.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        });

    let canonical_url = resolve_canonical_media_url(&url);

    let alive = create_alive_flag();
    let is_desktop = is_tauri();
    let is_loaded = create_signal(false);
    let is_error = create_signal(false);
    let active_src = create_signal(canonical_url.clone());
    let img_ref = create_node_ref();

    #[cfg(target_arch = "wasm32")]
    {
        let alive_init = alive.clone();
        let is_loaded_init = is_loaded;
        let is_error_init = is_error;
        let img_r = img_ref;
        sycamore::futures::spawn_local_scoped(async move {
            gloo_timers::future::TimeoutFuture::new(50).await;
            if !alive_init.get() {
                return;
            }
            if let Some(img_el) = img_r
                .try_get()
                .and_then(|n| n.dyn_into::<web_sys::HtmlImageElement>().ok())
                && img_el.complete()
                && img_el.natural_width() > 0
            {
                is_loaded_init.set(true);
                is_error_init.set(false);
            }
        });
    }

    let name_for_err = name.clone();
    let fid_for_err = file_id.clone();
    let canonical_for_err = canonical_url.clone();
    let alive_for_err = alive.clone();
    let on_img_error = move |_: web_sys::ErrorEvent| {
        if !alive_for_err.get() {
            return;
        }
        if is_desktop && !is_loaded.get_untracked() && !is_error.get_untracked() {
            let fid = fid_for_err.clone();
            let fname = name_for_err.clone();
            let durl = canonical_for_err.clone();
            let alive_task = alive_for_err.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let cmd = CommandArgs::GetCachedMedia {
                    file_id: fid,
                    filename: fname,
                    download_url: Some(durl),
                };
                let res = invoke_command(cmd.to_json()).await;
                if !alive_task.get() {
                    return;
                }
                match res {
                    CommandResult::Ok(CommandResponse::GetCachedMedia(Some(data_url))) => {
                        active_src.set(data_url);
                        is_loaded.set(true);
                        is_error.set(false);
                    }
                    _ => {
                        is_error.set(true);
                    }
                }
            });
        } else if !is_loaded.get_untracked() {
            is_error.set(true);
        }
    };

    let alive_for_load = alive.clone();
    let on_img_load = move |_e: web_sys::Event| {
        if !alive_for_load.get() {
            return;
        }
        if !is_loaded.get_untracked() {
            is_loaded.set(true);
        }
        if is_error.get_untracked() {
            is_error.set(false);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(target) = _e.current_target()
            && let Ok(el) = target.dyn_into::<web_sys::HtmlElement>()
        {
            scroll_messages_list_if_near_bottom(&el);
        }
    };

    let name_click = name.clone();
    let canonical_for_click = canonical_url.clone();
    let fid_retry = file_id.clone();
    let alive_for_click = alive.clone();
    let on_img_click = move |e: web_sys::MouseEvent| {
        e.stop_propagation();
        if !alive_for_click.get() {
            return;
        }
        if is_error.get_untracked() {
            let u = canonical_for_click.clone();
            let n = name_click.clone();
            let fid = fid_retry.clone();
            let alive_task = alive_for_click.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let cmd = CommandArgs::GetCachedMedia {
                    file_id: fid,
                    filename: n,
                    download_url: Some(u.clone()),
                };
                let res = invoke_command(cmd.to_json()).await;
                if !alive_task.get() {
                    return;
                }
                match res {
                    CommandResult::Ok(CommandResponse::GetCachedMedia(Some(data_url))) => {
                        active_src.set(data_url);
                        is_loaded.set(true);
                        is_error.set(false);
                    }
                    _ => {
                        if u.starts_with("http://") || u.starts_with("https://") {
                            active_src.set(u);
                        }
                    }
                }
            });
        }
        let effective_src = active_src.with(|s| {
            if !s.is_empty() {
                s.clone()
            } else {
                canonical_for_click.clone()
            }
        });
        modal_ctx
            .lightbox_image
            .set(Some((effective_src, name_click.clone())));
    };

    let name_display = name.clone();
    let name_img = name.clone();

    view! {
        div(
            class=move || {
                if is_error.get() {
                    "chat-media-wrapper error"
                } else if is_loaded.get() {
                    "chat-media-wrapper loaded"
                } else {
                    "chat-media-wrapper loading"
                }
            },
            on:click=on_img_click,
        ) {
            (move || {
                if is_error.get() {
                    let lbl = name_display.clone();
                    view! {
                        div(class="chat-media-placeholder chat-media-error-card") {
                            div(class="chat-media-error-icon") {
                                svg(
                                    viewBox="0 0 24 24",
                                    fill="none",
                                    stroke="currentColor",
                                    "stroke-width"="2",
                                    "stroke-linecap"="round",
                                    "stroke-linejoin"="round",
                                    class="chat-media-offline-svg",
                                ) {
                                    rect(x="3", y="3", width="18", height="18", rx="2", ry="2")
                                    circle(cx="8.5", cy="8.5", r="1.5")
                                    polyline(points="21 15 16 10 5 21")
                                    line(x1="2", y1="2", x2="22", y2="22")
                                }
                            }
                            span(class="chat-media-error-title") { (lbl) }
                            span(class="chat-media-error-badge") { "Файл недоступен офлайн" }
                        }
                    }
                } else if !is_loaded.get() {
                    view! {
                        div(class="chat-media-placeholder chat-media-loading-card") {
                            div(class="chat-media-spinner")
                            span(class="chat-media-loading-text") { "Загрузка..." }
                        }
                    }
                } else {
                    view! {}
                }
            })

            img(
                ref=img_ref,
                class=move || {
                    if is_loaded.get() {
                        "chat-message-image loaded"
                    } else {
                        "chat-message-image hidden"
                    }
                },
                src=move || active_src.get_clone(),
                alt=name_img.clone(),
                on:load=on_img_load,
                on:error=on_img_error,
            )
        }
    }
}
