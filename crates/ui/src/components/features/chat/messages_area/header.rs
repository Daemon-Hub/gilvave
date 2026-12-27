//! Channel chat header and welcome banner components.

use sycamore::prelude::*;

#[component(inline_props)]
pub fn ChannelHeader<F>(channel_name: ReadSignal<String>, on_back: F) -> View
where
    F: Fn(web_sys::MouseEvent) + 'static,
{
    let is_dm = create_memo(move || channel_name.with(|n| n.starts_with('@')));

    view! {
        div(class="chat-header") {
            button(class="chat-back-btn", on:click=on_back) {
                svg(
                    xmlns="http://www.w3.org/2000/svg",
                    width="18",
                    height="18",
                    viewBox="0 0 24 24",
                    fill="none",
                    stroke="currentColor",
                    stroke-width="2.5",
                    stroke-linecap="round",
                    stroke-linejoin="round",
                ) {
                    polyline(points="15 18 9 12 15 6")
                }
                span {
                    (if is_dm.get() {
                        "К чатам"
                    } else {
                        "Каналы"
                    })
                }
            }
            div(class="chat-header-title") {
                (if is_dm.get() {
                    view! {}
                } else {
                    view! { span(class="channel-hash") { "#" } }
                })
                span(class="channel-name") { (channel_name) }
            }
            crate::components::pages::home_panel::MobileSearchButton()
        }
    }
}

#[component(inline_props)]
pub fn WelcomeMessage(channel_name: ReadSignal<String>) -> View {
    let welcome_text = create_memo(move || {
        let name = channel_name.get_clone();
        if name.starts_with('@') {
            format!("Это начало вашей истории личных сообщений с {name}")
        } else {
            format!("Добро пожаловать на канал {name}!")
        }
    });

    view! {
        div(class="welcome-message") {
            p { (welcome_text.get_clone()) }
        }
    }
}
