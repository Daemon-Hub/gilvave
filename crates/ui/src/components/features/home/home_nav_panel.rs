use sycamore::prelude::*;

use crate::components::{
    common::{ChannelContext, HomeTab, UiModalContext, UserProfileContext},
    ui::icons::{ChatBubbleIcon, HomeIcon, PlusIcon, UserAvatar, UsersIcon},
};
use gilvave_core::{
    dto::servers::channels::{ChannelType, ChannelView},
    ids::compute_dm_channel_id,
};

#[component]
pub fn HomeNavPanel() -> View {
    let modal_context = use_context::<UiModalContext>();
    let user_profile = use_context::<UserProfileContext>();
    let channel_context = use_context::<ChannelContext>();

    let friends_signal = user_profile.friends;

    let on_friends_click = move |_| {
        modal_context.selected_dm_name.set(None);
        channel_context.current.set(None);
        modal_context.home_tab.set(HomeTab::Dashboard);
    };

    let on_add_dm_click = move |_| {
        modal_context.selected_dm_name.set(None);
        channel_context.current.set(None);
        modal_context.home_tab.set(HomeTab::Dashboard);
    };

    view! {
        div(class="channel-panel home-nav-panel") {
            div(class="channel-list") {
                div(class="home-mobile-nav-toggle") {
                    button(
                        class=if modal_context.home_tab.get() == HomeTab::Chats {
                            "mobile-nav-btn active"
                        } else {
                            "mobile-nav-btn"
                        },
                        on:click=move |_| modal_context.home_tab.set(HomeTab::Chats),
                    ) {
                        ChatBubbleIcon()
                        span { "Чаты" }
                    }
                    button(
                        class=if modal_context.home_tab.get() == HomeTab::Dashboard {
                            "mobile-nav-btn active"
                        } else {
                            "mobile-nav-btn"
                        },
                        on:click=move |_| modal_context.home_tab.set(HomeTab::Dashboard),
                    ) {
                        HomeIcon()
                        span { "Главная" }
                    }
                }

                div(class="home-quick-nav") {
                    div(
                        class=if modal_context.selected_dm_name.with(|d| d.is_none()) && modal_context.home_tab.get() == HomeTab::Dashboard {
                            "home-nav-item active"
                        } else {
                            "home-nav-item"
                        },
                        on:click=on_friends_click,
                    ) {
                        span(class="nav-icon") { UsersIcon() }
                        span(class="nav-title") { "Друзья" }
                    }
                }

                div(class="channel-header") {
                    span { "Личные сообщения" }
                    button(
                        class="channel-add-btn",
                        title="Добавить друга для переписки",
                        on:click=on_add_dm_click,
                    ) { PlusIcon() }
                }

                (if friends_signal.with(|f| f.is_empty()) {
                    view! {
                        div(class="dm-empty-state") {
                            div(class="dm-empty-icon", aria-hidden="true") {
                                svg(
                                    viewBox="0 0 24 24",
                                    width="28",
                                    height="28",
                                    fill="none",
                                    stroke="currentColor",
                                    stroke-width="1.75",
                                    stroke-linecap="round",
                                    stroke-linejoin="round",
                                ) {
                                    path(d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z")
                                    line(x1="8.5", y1="12", x2="15.5", y2="12", stroke-dasharray="2 3")
                                }
                            }
                            p(class="dm-empty-text") { "Личных чатов нет" }
                        }
                    }
                } else {
                    view! {
                        Keyed(
                            list=friends_signal,
                            key=|friend| (friend.id, friend.display_name.clone(), friend.avatar.clone()),
                            view=move |friend| {
                                let f_id = friend.id;
                                let f_name = friend.display_name.clone();
                                let f_username = friend.username.clone();
                                let f_avatar = friend.avatar.clone();
                                let dm_ch_id = create_memo(move || {
                                    user_profile
                                        .user_id
                                        .get()
                                        .map(|my_id| compute_dm_channel_id(my_id, f_id))
                                });

                                let is_active = create_memo(move || {
                                    channel_context.current.with(|cur| {
                                        match (cur.as_ref(), dm_ch_id.get()) {
                                            (Some(c), Some(dm_id)) => c.id == dm_id,
                                            _ => false,
                                        }
                                    })
                                });

                                let item_class = move || {
                                    if is_active.get() {
                                        "dm-item active"
                                    } else {
                                        "dm-item"
                                    }
                                };

                                let f_name_for_select = f_name.clone();
                                let on_select = move |_| {
                                    if let Some(dm_ch_id) = dm_ch_id.get_untracked() {
                                        let dm_name = format!("@{f_name_for_select}");
                                        channel_context.current.set(Some(ChannelView {
                                            id: dm_ch_id,
                                            name: dm_name.clone(),
                                            r#type: ChannelType::DIRECT,
                                            position: 0,
                                        }));
                                        modal_context.selected_dm_name.set(Some(dm_name));
                                        modal_context.home_tab.set(HomeTab::Chats);
                                    }
                                };

                                let avatar_view = if !f_avatar.is_empty() {
                                    view! { img(src=f_avatar, alt="") }
                                } else {
                                    view! { UserAvatar() }
                                };

                                let username_tag = format!("@{f_username}");
                                let f_id_str = f_id.to_string();
                                let f_name_attr = f_name.clone();
                                let f_username_attr = f_username.clone();

                                view! {
                                    div(
                                        class=item_class,
                                        data-dm-item="true",
                                        data-channel-id=move || {
                                            dm_ch_id
                                                .get()
                                                .map(|id| id.to_string())
                                                .unwrap_or_default()
                                        },
                                        data-channel-name=f_name_attr,
                                        data-user-id=f_id_str,
                                        data-username=f_username_attr,
                                        on:click=on_select,
                                    ) {
                                        div(class="dm-avatar") {
                                            (avatar_view)
                                            div(class="status-dot online")
                                        }
                                        div(class="dm-info") {
                                            span(class="dm-name") { (f_name) }
                                            span(class="dm-activity") { (username_tag) }
                                        }
                                    }
                                }
                            },
                        )
                    }
                })
            }
        }
    }
}
