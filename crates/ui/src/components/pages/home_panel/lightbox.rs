use sycamore::prelude::*;

use crate::components::{
    common::media::{ImageLoad, cache_viewed_media, is_video_source, resolve_canonical_media_url},
    ui::icons::CloseSmallIcon,
};

#[component(inline_props)]
pub(super) fn ImageLightbox(lightbox_sig: Signal<Option<(String, String)>>) -> View {
    let Some((src, alt)) = lightbox_sig.get_clone_untracked() else {
        return view! {};
    };
    let url = if src.starts_with("data:") || src.starts_with("blob:") {
        src
    } else {
        resolve_canonical_media_url(&src)
    };
    let is_video = is_video_source(&url, &alt);
    let mut save = cache_viewed_media(&url, &alt);
    let media = if is_video {
        view! {
            video(
                class="lightbox-full-video",
                src=url,
                title=alt,
                on:loadedmetadata=move |_| save(),
                controls=true,
                autoplay=true,
                playsinline=true,
            )
        }
    } else {
        let image = create_node_ref();
        let state = create_signal(ImageLoad::Original);
        let error_label = alt.clone();
        view! {
            img(
                ref=image,
                class="lightbox-full-img",
                src=url,
                alt=alt,
                hidden=move || state.get() != ImageLoad::Ready,
                on:load=move |_| {
                    if state.is_alive() {
                        if state.get_untracked() == ImageLoad::Original {
                            save();
                        }
                        state.set(ImageLoad::Ready);
                    }
                },
                on:error=ImageLoad::error_handler(state, image),
            )
            (move || match state.get() {
                ImageLoad::Original | ImageLoad::Fallback => view! {
                    div(class="lightbox-loading-box") {
                        div(class="chat-media-spinner")
                        span(class="lightbox-loading-text") { "Загрузка изображения..." }
                    }
                },
                ImageLoad::Failed => {
                    let label = error_label.clone();
                    view! {
                        div(class="lightbox-error-box") {
                            svg(
                                viewBox="0 0 24 24",
                                fill="none",
                                stroke="currentColor",
                                "stroke-width"="2",
                                "stroke-linecap"="round",
                                "stroke-linejoin"="round",
                                class="lightbox-error-icon",
                            ) {
                                circle(cx="12", cy="12", r="10")
                                line(x1="12", y1="8", x2="12", y2="12")
                                line(x1="12", y1="16", x2="12.01", y2="16")
                            }
                            span(class="lightbox-error-title") { "Не удалось загрузить изображение" }
                            span(class="lightbox-error-sub") { (label) }
                        }
                    }
                },
                ImageLoad::Ready => view! {},
            })
        }
    };

    view! {
        div(
            class="chat-image-lightbox-overlay",
            on:click=move |e: web_sys::MouseEvent| {
                if let Some(target) = e.target()
                    && let Some(current) = e.current_target()
                    && target == current
                {
                    lightbox_sig.set(None);
                }
            },
        ) {
            div(class="lightbox-content", on:click=move |e: web_sys::MouseEvent| e.stop_propagation()) {
                button(
                    class="lightbox-close-btn",
                    title="Закрыть (Esc)",
                    on:click=move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        lightbox_sig.set(None);
                    },
                ) {
                    CloseSmallIcon()
                }
                (media)
            }
        }
    }
}
