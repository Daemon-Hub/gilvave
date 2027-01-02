//! Scrollable message list feed with keyed message views, date dividers, and unread dividers.

use sycamore::prelude::*;
use wasm_bindgen::JsCast;

use super::enriched::EnrichedMessage;
use super::header::WelcomeMessage;
use crate::components::{
    common::{ChannelContext, UiModalContext},
    features::chat::message_item::MessageItem,
};

#[component(inline_props)]
pub fn MessagesFeed<F>(
    channel_name: ReadSignal<String>,
    enriched_messages: ReadSignal<Vec<EnrichedMessage>>,
    container: NodeRef,
    at_start: ReadSignal<bool>,
    on_scroll: F,
) -> View
where
    F: Fn(web_sys::Event) + 'static,
{
    let channel_context = use_context::<ChannelContext>();
    let lightbox = use_context::<UiModalContext>().lightbox_image;
    let on_image_click = move |event: web_sys::MouseEvent| {
        if let Some(target) = event.target()
            && let Ok(image) = target.dyn_into::<web_sys::HtmlImageElement>()
            && image.class_list().contains("chat-message-image")
        {
            event.stop_propagation();
            lightbox.set(Some((image.src(), image.alt())));
        }
    };

    let is_uncreated_direct = create_selector(move || {
        let is_dm = channel_name.with(|n| n.starts_with('@'));
        let is_uncreated = channel_context.is_direct_exists.get() == Some(false);
        let has_no_msgs = enriched_messages.with(|m| m.is_empty());
        is_dm && is_uncreated && has_no_msgs
    });

    view! {
        div(class="messages-list", r#ref=container, on:scroll=on_scroll, on:click=on_image_click) {
            (move || if is_uncreated_direct.get() {
                view! {
                    div(class="direct-uncreated-center") {
                        div(class="direct-uncreated-icon") {
                            svg(
                                xmlns="http://www.w3.org/2000/svg",
                                width="24",
                                height="24",
                                viewBox="0 0 24 24",
                                fill="none",
                                stroke="currentColor",
                                stroke-width="2",
                                stroke-linecap="round",
                                stroke-linejoin="round",
                            ) {
                                path(d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z")
                            }
                        }
                        h3 { "Диалог еще не создан" }
                        p { "Здесь пока нет сообщений. Напишите первое сообщение ниже, чтобы создать диалог и начать общение." }
                    }
                }
            } else {
                view! {
                    (if at_start.get() { view! { WelcomeMessage(channel_name=channel_name) } } else { view! {} })

                    Keyed(
                        list=enriched_messages,
                        key=|em| em.key.clone(),
                        view=move |row| {
                            let em = row.key;
                            let Some(mut message) = channel_context.messages.with_untracked(|msgs| {
                                msgs.get(row.index).filter(|msg| msg.id == em.id).cloned()
                            }) else { return view! {}; };
                            if let Some(name) = em.author_name {
                                message.author_name = name.to_string();
                            }
                            let date_view = if let Some(date_str) = em.date_divider {
                                view! {
                                    div(class="chat-date-divider") {
                                        span(class="date-badge") { (date_str.to_string()) }
                                    }
                                }
                            } else {
                                view! {}
                            };

                            let unread_view = if em.is_unread_divider {
                                view! {
                                    div(
                                        class="chat-unread-divider",
                                        data-unread-marker=em.id.to_string(),
                                    ) {
                                        span(class="unread-badge") { "Непрочитанные сообщения" }
                                    }
                                }
                            } else {
                                view! {}
                            };

                            view! {
                                (date_view)
                                (unread_view)
                                MessageItem(
                                    message_view=message,
                                    avatar_url=em.avatar_url.as_deref().unwrap_or_default().to_owned(),
                                    is_first_in_group=em.is_first,
                                )
                            }
                        },
                    )
                }
            })
        }
    }
}
