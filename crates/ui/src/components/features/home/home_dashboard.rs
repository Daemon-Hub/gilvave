use sycamore::prelude::*;

use crate::components::{
    common::{
        ChannelContext, CreateServerContext, CreateServerOrigin, HomeTab, ModalView,
        UiModalContext, UserProfileContext,
    },
    features::{
        chat::messages_area::MessagesArea, friends::FriendsPanel, servers::open_join_modal,
    },
    ui::icons::{ArrowLeftIcon, ArrowRightIcon, ChatBubbleIcon, GearIcon, GlobeIcon, PlusIcon},
};

#[component]
pub fn HomeDashboard() -> View {
    let user_profile = use_context::<UserProfileContext>();
    let modal_context = use_context::<UiModalContext>();
    let server_modal_context = use_context::<CreateServerContext>();
    let channel_context = use_context::<ChannelContext>();

    view! {
        (move || if channel_context.current.with(|c| c.is_some()) {
            view! {
                MessagesArea()
            }
        } else {
            dashboard_main_view(
                user_profile,
                modal_context,
                server_modal_context,
            )
        })
    }
}

fn dashboard_main_view(
    user_profile: UserProfileContext,
    modal_context: UiModalContext,
    server_modal_context: CreateServerContext,
) -> View {
    let open_join = move |_| {
        server_modal_context.from_dashboard.set(true);
        server_modal_context
            .origin
            .set(CreateServerOrigin::Dashboard);
        open_join_modal(server_modal_context);
    };

    let open_create = move |_| {
        server_modal_context.from_dashboard.set(true);
        server_modal_context
            .origin
            .set(CreateServerOrigin::Dashboard);
        server_modal_context.modal_view.set(ModalView::Create);
        server_modal_context.is_modal_open.set(true);
    };

    let open_settings = move |_| {
        modal_context.is_profile_settings_open.set(true);
    };

    let go_back_to_chats = move |_| {
        modal_context.home_tab.set(HomeTab::Chats);
    };

    let greeting_text = create_memo(move || {
        user_profile.username.with(|u_name| {
            if u_name.is_empty() {
                "Добро пожаловать в Gilvave! 👋".to_string()
            } else {
                format!("Добро пожаловать, {u_name}! 👋")
            }
        })
    });

    view! {
        div(class="home-dashboard") {
            div(class="home-dashboard-mobile-header") {
                button(class="dashboard-back-btn", on:click=go_back_to_chats) {
                    ArrowLeftIcon()
                    span { "К списку чатов" }
                }
            }

            (if modal_context.is_show_greeting.get() {
                let greeting = greeting_text.get_clone();
                view! {
                    div(class="home-hero-banner") {
                        div(class="hero-content") {
                            h1 { (greeting) }
                            p { "Ваше уютное пространство для текстовых, голосовых и видео чатов без ограничений." }
                        }
                        div(class="hero-decoration") {
                            object(
                                data="/public/stars.svg",
                                r#type="image/svg+xml",
                                width="80", height="80"
                            )
                        }
                    }
                }
            } else {
                view! {}
            })

            (if modal_context.is_show_quick_actions.get() {
                view! {
                    div(class="dashboard-section-title") {
                        span { "БЫСТРЫЙ ДОСТУП" }
                    }

                    div(class="quick-actions-grid") {
                        div(class="quick-card join", on:click=open_join) {
                            div(class="quick-card-icon") { GlobeIcon() }
                            div(class="quick-card-text") {
                                span(class="quick-card-title") { "Каталог серверов" }
                                span(class="quick-card-desc") { "Найдите интересные публичные сообщества" }
                            }
                            span(class="quick-card-arrow") { ArrowRightIcon() }
                        }

                        div(class="quick-card create", on:click=open_create) {
                            div(class="quick-card-icon") { PlusIcon() }
                            div(class="quick-card-text") {
                                span(class="quick-card-title") { "Создать сервер" }
                                span(class="quick-card-desc") { "Создайте место для друзей или команды" }
                            }
                            span(class="quick-card-arrow") { ArrowRightIcon() }
                        }

                        div(class="quick-card settings", on:click=open_settings) {
                            div(class="quick-card-icon") { GearIcon() }
                            div(class="quick-card-text") {
                                span(class="quick-card-title") { "Настройки профиля" }
                                span(class="quick-card-desc") { "Смените аватарку, никнейм и пароль" }
                            }
                            span(class="quick-card-arrow") { ArrowRightIcon() }
                        }

                        div(class="quick-card dms", on:click=go_back_to_chats) {
                            div(class="quick-card-icon") { ChatBubbleIcon() }
                            div(class="quick-card-text") {
                                span(class="quick-card-title") { "Личные чаты" }
                                span(class="quick-card-desc") { "Общайтесь один на один в безопасности" }
                            }
                            span(class="quick-card-arrow") { ArrowRightIcon() }
                        }
                    }
                }
            } else {
                view! {}
            })

            FriendsPanel()
        }
    }
}
