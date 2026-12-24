//! Native Sycamore components for message attachments: Media Gallery, Video Player, and File Cards.

mod file_card;
mod fullscreen_video;
mod image;
mod video_player;

use std::{cell::Cell, rc::Rc};

use sycamore::prelude::*;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

pub(super) use crate::components::common::media::resolve_canonical_media_url;
use crate::components::common::{UiModalContext, media::ParsedAttachment};

pub use file_card::FileAttachmentCard;
pub use fullscreen_video::FullscreenVideoModal;
pub use image::ChatMessageImage;
pub use video_player::InlineVideoPlayer;

/// Tracks component scope lifetime without touching Sycamore's reactive node arena.
pub(super) fn create_alive_flag() -> Rc<Cell<bool>> {
    let alive = Rc::new(Cell::new(true));
    on_cleanup({
        let alive = alive.clone();
        move || alive.set(false)
    });
    alive
}

#[cfg(target_arch = "wasm32")]
pub(super) fn scroll_messages_list_if_near_bottom(el: &web_sys::HtmlElement) {
    if let Some(closest_list) = el.closest(".messages-list").ok().flatten()
        && let Ok(list_el) = closest_list.dyn_into::<web_sys::HtmlElement>()
    {
        let sh = list_el.scroll_height();
        let ch = list_el.client_height();
        let st = list_el.scroll_top();
        if (sh - ch - st).abs() <= 120 {
            list_el.set_scroll_top(sh - ch);
        }
    }
}

pub(super) fn format_time(secs: f64) -> String {
    if secs.is_nan() || secs.is_infinite() || secs < 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let s = total % 60;
    let m = (total / 60) % 60;
    let h = total / 3600;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Корневой контейнер отображения вложений сообщения
#[component(inline_props)]
pub fn MessageAttachmentsView(
    attachments: Vec<ParsedAttachment>,
    modal_ctx: UiModalContext,
    #[prop(default = false)] is_pending: bool,
    #[prop(default = false)] is_failed: bool,
) -> View {
    let mut media_items = Vec::new();
    let mut file_items = Vec::new();

    for att in attachments {
        match att {
            ParsedAttachment::Image { name, url } => {
                media_items.push((name, url, false));
            }
            ParsedAttachment::Video { name, url } => {
                media_items.push((name, url, true));
            }
            ParsedAttachment::File { name, file_id, url } => {
                let fid_str = file_id.map(|id| id.to_string()).unwrap_or_default();
                file_items.push((name, fid_str, url));
            }
        }
    }

    let media_node = if !media_items.is_empty() {
        let is_multi = media_items.len() > 1;
        let gallery_class = if is_multi {
            "chat-media-attachment chat-message-media-gallery multi-media"
        } else {
            "chat-media-attachment chat-message-media-gallery single-media"
        };

        let items_views = media_items
            .into_iter()
            .map(|(name, url, is_vid)| {
                if is_vid {
                    view! {
                        InlineVideoPlayer(
                            url=url,
                            title=name,
                            modal_ctx=modal_ctx,
                        )
                    }
                } else {
                    view! {
                        ChatMessageImage(
                            name=name,
                            url=url,
                            modal_ctx=modal_ctx,
                        )
                    }
                }
            })
            .collect::<Vec<_>>();

        view! {
            div(class=gallery_class) {
                (items_views)
            }
        }
    } else {
        view! {}
    };

    let files_node = if !file_items.is_empty() {
        let file_views = file_items
            .into_iter()
            .map(|(name, fid_str, url)| {
                view! {
                    FileAttachmentCard(
                        name=name,
                        file_id_str=fid_str,
                        url=url,
                        is_pending=is_pending,
                        is_failed=is_failed,
                    )
                }
            })
            .collect::<Vec<_>>();

        view! {
            div(class="chat-files-list") {
                (file_views)
            }
        }
    } else {
        view! {}
    };

    view! {
        div(class="message-attachments-container") {
            (media_node)
            (files_node)
        }
    }
}
