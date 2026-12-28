use sycamore::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::common::{UiModalContext, media::ImageLoad};

use super::{resolve_canonical_media_url, scroll_messages_list_if_near_bottom};

/// Loads a thumbnail on approach to the viewport and retries from disk when offline.
#[component(inline_props)]
pub fn ChatMessageImage(name: String, url: String, modal_ctx: UiModalContext) -> View {
    let image = create_node_ref();
    let state = create_signal(ImageLoad::Original);
    let lightbox = modal_ctx.lightbox_image;
    let canonical = resolve_canonical_media_url(&url);
    let retry_url = canonical.clone();
    let on_img_click = move |e: web_sys::MouseEvent| {
        e.stop_propagation();
        if state.is_alive()
            && let Some(img) = image
                .try_get()
                .and_then(|n| n.dyn_into::<web_sys::HtmlImageElement>().ok())
        {
            let src = if state.get_untracked() == ImageLoad::Failed {
                retry_url.clone()
            } else {
                img.src()
            };
            lightbox.set(Some((src, img.alt())));
        }
    };
    let on_img_load = move |event: web_sys::Event| {
        if !state.is_alive() {
            return;
        }
        state.set(ImageLoad::Ready);
        if let Some(el) = event
            .current_target()
            .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        {
            scroll_messages_list_if_near_bottom(&el);
        }
    };
    let name_display = name.clone();
    view! {
        div(
            class=move || {
                if state.get() == ImageLoad::Failed {
                    "chat-media-wrapper error"
                } else if state.get() == ImageLoad::Ready {
                    "chat-media-wrapper loaded"
                } else {
                    "chat-media-wrapper loading"
                }
            },
            on:click=on_img_click,
        ) {
            (move || {
                if state.get() == ImageLoad::Failed {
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
                } else if state.get() != ImageLoad::Ready {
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
                ref=image,
                class=move || {
                    if state.get() == ImageLoad::Ready {
                        "chat-message-image loaded"
                    } else {
                        "chat-message-image hidden"
                    }
                },
                loading="lazy",
                decoding="async",
                src=canonical,
                alt=name,
                on:load=on_img_load,
                on:error=ImageLoad::error_handler(state, image),
            )
        }
    }
}
