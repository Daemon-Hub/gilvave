use crate::{
    components::{
        common::{ChannelContext, UiModalContext, UserProfileContext},
        ui::markdown::render_chat_markdown,
    },
    utils::to_local_datetime,
};
use gilvave_core::{
    dto::messages::{Delivery, MessageView},
    validation::MESSAGE_COLLAPSE_CHARS,
};
use sycamore::prelude::*;
use wasm_bindgen::JsCast;

#[inline]
fn visible_text_len(s: &str) -> usize {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut count = 0;
    let mut in_url = false;
    let mut i = 0;

    while i < len {
        if !in_url {
            let b = bytes[i];
            if b == b']' && i + 1 < len && bytes[i + 1] == b'(' {
                i += 2;
                in_url = true;
                continue;
            }

            // SWAR fast-path: scan 8 bytes of plain ASCII text in a single step
            if i + 8 <= len {
                let chunk: [u8; 8] = bytes[i..i + 8].try_into().unwrap_or_default();
                let word = u64::from_le_bytes(chunk);
                let has_high_bit = (word & 0x8080_8080_8080_8080) != 0;
                let xor_bracket = word ^ 0x5D5D_5D5D_5D5D_5D5D;
                let has_bracket = (xor_bracket.wrapping_sub(0x0101_0101_0101_0101)
                    & !xor_bracket
                    & 0x8080_8080_8080_8080)
                    != 0;

                if !has_high_bit && !has_bracket {
                    count += 8;
                    i += 8;
                    continue;
                }
            }

            if (b & 0xC0) != 0x80 {
                count += 1;
            }
            i += 1;
        } else {
            if bytes[i] == b')' {
                in_url = false;
            }
            i += 1;
        }
    }
    count
}

fn truncate_preserving_emoji_tags(s: &str, max_visible: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_visible.saturating_mul(4)));
    let mut visible = 0usize;
    let mut rest = s;
    while !rest.is_empty() && visible < max_visible {
        if rest.starts_with("<e:")
            && let Some(end) = rest.find('>')
        {
            let tag = &rest[..=end];
            if tag.len() < 64 && !tag[3..].contains('<') && !tag[3..].contains('\n') {
                out.push_str(tag);
                rest = &rest[end + 1..];
                visible += 1;
                continue;
            }
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
        visible += 1;
    }
    out
}

const TIME_FORMAT: &[time::format_description::FormatItem<'static>] =
    time::macros::format_description!("[hour]:[minute]");

#[component(inline_props)]
pub fn MessageItem(
    message_view: MessageView,
    avatar_url: String,
    is_first_in_group: bool,
    is_last_in_group: bool,
) -> View {
    let local_dt = to_local_datetime(message_view.created_at);
    let formatted_timestamp = local_dt.format(TIME_FORMAT).unwrap_or_default();

    let mut class_list = String::from("message");
    if !is_first_in_group {
        class_list.push_str(" chained");
    }
    if is_first_in_group {
        class_list.push_str(" group-first");
    }
    if is_last_in_group {
        class_list.push_str(" group-last");
    }
    let delivery = message_view.delivery;
    if delivery.is_pending() {
        class_list.push_str(" is-pending");
    } else if delivery.is_failed() {
        class_list.push_str(" is-failed");
    } else if delivery == Delivery::Unconfirmed {
        class_list.push_str(" is-unconfirmed");
    }

    let user_profile = use_context::<UserProfileContext>();
    let modal_context = use_context::<UiModalContext>();
    let is_own_message = user_profile
        .username
        .with(|u| !u.is_empty() && u == &message_view.author_name)
        || (message_view.author_id.is_some()
            && message_view.author_id == user_profile.user_id.get());

    let render_status = move || {
        if delivery.is_failed() || delivery == Delivery::Unconfirmed {
            view! {}
        } else if delivery.is_pending() {
            view! {
                span(class="message-status is-sending", title="Отправляется...") {
                    svg(class="spin-loader-icon", viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2.5", stroke-linecap="round", stroke-linejoin="round") {
                        line(x1="12", y1="2", x2="12", y2="6")
                        line(x1="12", y1="18", x2="12", y2="22")
                        line(x1="4.93", y1="4.93", x2="7.76", y2="7.76")
                        line(x1="16.24", y1="16.24", x2="19.07", y2="19.07")
                        line(x1="2", y1="12", x2="6", y2="12")
                        line(x1="18", y1="12", x2="22", y2="12")
                        line(x1="4.93", y1="19.07", x2="7.76", y2="16.24")
                        line(x1="16.24", y1="7.76", x2="19.07", y2="4.93")
                    }
                }
            }
        } else if is_own_message {
            view! {
                span(class="message-status is-delivered", title="Отправлено") {
                    svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2.5", stroke-linecap="round", stroke-linejoin="round") {
                        polyline(points="20 6 9 17 4 12")
                    }
                }
            }
        } else {
            view! {}
        }
    };

    let author_name = message_view.author_name.clone();
    let author_name_attr = author_name.clone();
    let author_id_attr = message_view
        .author_id
        .map(|id| id.to_string())
        .unwrap_or_default();

    let avatar_node = if is_first_in_group {
        let a_id = author_id_attr.clone();
        let a_name = author_name_attr.clone();
        if !avatar_url.is_empty() {
            view! {
                div(class="message-avatar", data-user-id=a_id, data-username=a_name) {
                    img(class="message-avatar-img", src=avatar_url, alt="")
                }
            }
        } else {
            let first_char = message_view
                .author_name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            view! {
                div(class="message-avatar", data-user-id=a_id, data-username=a_name) {
                    span { (first_char) }
                }
            }
        }
    } else {
        view! {
            div(class="message-avatar-spacer")
        }
    };

    let edited_badge = if message_view.edited {
        view! {
            span(class="message-edited-badge") { "(ред.)" }
        }
    } else {
        view! {}
    };

    let (header_node, chained_node) = if is_first_in_group {
        let h_id = author_id_attr.clone();
        let h_name = author_name_attr.clone();
        (
            view! {
                div(class="message-header", data-user-id=h_id, data-username=h_name) {
                    span(class="author") { (author_name) }
                    span(class="timestamp") {
                        (formatted_timestamp)
                        (render_status())
                    }
                    (edited_badge)
                }
            },
            view! {},
        )
    } else {
        (
            view! {},
            view! {
                span(class="chained-time") {
                    (formatted_timestamp)
                    (render_status())
                    (if message_view.edited {
                        view! { span(class="chained-edited") { " (ред.)" } }
                    } else {
                        view! {}
                    })
                }
            },
        )
    };

    let (clean_text, attachments) =
        crate::components::common::media::extract_message_media_and_text(&message_view.content);
    let is_long = visible_text_len(&clean_text) > MESSAGE_COLLAPSE_CHARS;
    let truncated = is_long.then(|| {
        let mut prefix = truncate_preserving_emoji_tags(&clean_text, MESSAGE_COLLAPSE_CHARS);
        prefix.push('…');
        prefix
    });
    let is_expanded = create_signal(false);

    let reply_view = if let Some(reply_id) = message_view.reply_to_id {
        let channel = use_context::<ChannelContext>();
        let navigation = use_context::<super::messages_area::ReplyNavigation>();
        let preview = create_selector(move || {
            channel.messages.with(|rows| {
                let reply = rows.iter().find(|m| m.id == reply_id)?;
                let mut snippet: String = reply.content.chars().take(50).collect();
                if snippet.len() < reply.content.len() {
                    snippet.push('…');
                }
                Some((format!("@{}", reply.author_name), snippet))
            })
        });
        view! {
            button(class="message-reply-preview-bar", r#type="button", on:click=move |_| navigation.open(reply_id)) {
                span(class="reply-spine")
                (if let Some((author, snippet)) = preview.get_clone() {
                    view! {
                        span(class="reply-author-tag") { (author) }
                        span(class="reply-snippet") { (snippet) }
                    }
                } else {
                    view! { span(class="reply-snippet") { "Перейти к исходному сообщению" } }
                })
            }
        }
    } else {
        view! {}
    };

    let forward_node = if let Some(fwd) = message_view.parse_forwarded_from() {
        let fwd_label = if let Some(ch) = fwd.channel_name {
            format!("Переслано из #{ch}")
        } else if let Some(author) = fwd.author_name {
            format!("Переслано от {author}")
        } else {
            "Пересланное сообщение".to_string()
        };
        view! {
            div(class="message-forwarded-bar") {
                svg(
                    xmlns="http://www.w3.org/2000/svg",
                    viewBox="0 0 24 24",
                    fill="none",
                    stroke="currentColor",
                    stroke-width="2",
                    stroke-linecap="round",
                    stroke-linejoin="round",
                    class="forward-icon",
                ) {
                    polyline(points="15 17 20 12 15 7")
                    path(d="M4 18v-2a4 4 0 0 1 4-4h12")
                }
                span(class="forward-label") { (fwd_label) }
            }
        }
    } else {
        view! {}
    };

    let on_bubble_click = move |e: web_sys::MouseEvent| {
        if let Some(target) = e.target()
            && let Ok(el) = target.dyn_into::<web_sys::HtmlElement>()
        {
            if let Ok(img) = el.clone().dyn_into::<web_sys::HtmlImageElement>()
                && !img.class_list().contains("chat-inline-emoji")
            {
                e.stop_propagation();
                modal_context
                    .lightbox_image
                    .set(Some((img.src(), img.alt())));
                return;
            }
            if let Some(img_el) = el
                .closest(".chat-message-image, .chat-media-wrapper, img")
                .ok()
                .flatten()
            {
                if let Ok(img) = img_el.clone().dyn_into::<web_sys::HtmlImageElement>()
                    && !img.class_list().contains("chat-inline-emoji")
                {
                    e.stop_propagation();
                    modal_context
                        .lightbox_image
                        .set(Some((img.src(), img.alt())));
                } else if let Ok(wrap) = img_el.dyn_into::<web_sys::HtmlElement>()
                    && let Some(found_img) = wrap.query_selector("img").ok().flatten()
                    && let Ok(img) = found_img.dyn_into::<web_sys::HtmlImageElement>()
                    && !img.class_list().contains("chat-inline-emoji")
                {
                    e.stop_propagation();
                    modal_context
                        .lightbox_image
                        .set(Some((img.src(), img.alt())));
                }
            }
        }
    };

    let delivery_notice = match delivery {
        Delivery::Unconfirmed => view! {
            div(class="delivery-notice", role="status") { "Сервер не подтвердил доставку" }
        },
        Delivery::PreparationFailed => view! {
            div(class="delivery-notice", role="status") { "Не удалось подготовить сообщение" }
        },
        Delivery::Rejected => {
            let id = message_view.id;
            let channels = use_context::<ChannelContext>();
            view! {
                div(class="delivery-notice", role="status") {
                    "Не удалось отправить"
                    button(r#type="button", on:click=move |_| super::chat_input_area::retry_rejected(channels, id)) {
                        "Отправить снова"
                    }
                }
            }
        }
        _ => view! {},
    };

    let attachment_view = if attachments.is_empty() {
        view! {}
    } else {
        view! {
            super::attachments::MessageAttachmentsView(
                attachments=attachments,
                modal_ctx=modal_context,
                is_pending=delivery.is_pending(),
                is_failed=delivery.is_failed(),
            )
        }
    };

    view! {
        div(
            class=class_list,
            data-message-id=message_view.id.to_string(),
            data-message-content=message_view.content,
            data-author-name=author_name_attr,
            data-author-id=message_view.author_id.map(|id| id.to_string()).unwrap_or_default(),
            data-channel-id=message_view.channel_id.to_string(),
        ) {
            (avatar_node)
            div(class="message-body") {
                (forward_node)
                (reply_view)
                (header_node)
                div(class="message-bubble", on:click=on_bubble_click) {
                    (move || {
                        let default_pack = modal_context.emoji_pack.get();
                        let text = match &truncated {
                            Some(prefix) if !is_expanded.get() => prefix.as_str(),
                            _ => clean_text.as_str(),
                        };
                        if !text.is_empty() {
                            let html_str = render_chat_markdown(text, default_pack);
                            let el = sycamore::web::tags::div()
                                .class("message-markdown-content")
                                .dangerously_set_inner_html(std::borrow::Cow::Owned(html_str));
                            View::from(el)
                        } else {
                            view! {}
                        }
                    })
                    (attachment_view)
                    (if is_long {
                        let toggle_label = move || {
                            if is_expanded.get() {
                                "Свернуть"
                            } else {
                                "Далее"
                            }
                        };
                        view! {
                            button(
                                class="message-read-more-btn",
                                r#type="button",
                                on:click=move |_| is_expanded.set(!is_expanded.get()),
                            ) {
                                (toggle_label)
                            }
                        }
                    } else {
                        view! {}
                    })
                    (chained_node)
                }
                (delivery_notice)
            }
        }
    }
}
