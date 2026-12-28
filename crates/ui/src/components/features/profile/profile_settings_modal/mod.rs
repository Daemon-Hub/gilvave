//! Profile settings modal container, tabs navigation, and settings state.

pub mod appearance_tab;
pub mod network_tab;
pub mod profile_tab;
pub mod security_tab;
pub mod system_tab;

use sycamore::prelude::*;
use wasm_bindgen_futures::spawn_local;

use self::appearance_tab::AppearanceTab;
use self::network_tab::NetworkTab;
use self::profile_tab::{ProfileDraft, ProfileTab};
use self::security_tab::SecurityTab;
use self::system_tab::SystemTab;
use crate::components::common::{
    ActiveScreen, ChannelContext, CreateServerContext, ScreenWrapper, ServerContext, SettingsTab,
    UiModalContext, UserProfileContext, VoiceConnectionStatus, VoiceContext,
};
use crate::components::features::profile::sessions_tab::SessionsTab;
use crate::components::ui::icons::{
    ArrowLeftIcon, CloseSmallIcon, GearIcon, GlobeIcon, LockIcon, LogOutIcon, MonitorIcon,
    PaletteIcon, UserIcon,
};
use crate::gateway::service::WsService;
use crate::http::api::Api;
use crate::voice::VoiceManager;

impl SettingsTab {
    const ALL: [Self; 6] = [
        Self::Profile,
        Self::Appearance,
        Self::System,
        Self::Network,
        Self::Security,
        Self::Sessions,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Profile => "Профиль",
            Self::Appearance => "Внешний вид",
            Self::System => "Система",
            Self::Network => "Сеть и прокси",
            Self::Security => "Безопасность",
            Self::Sessions => "Сессии",
        }
    }

    fn icon(self) -> View {
        match self {
            Self::Profile => view! { UserIcon() },
            Self::Appearance => view! { PaletteIcon() },
            Self::System => view! { GearIcon() },
            Self::Network => view! { GlobeIcon() },
            Self::Security => view! { LockIcon() },
            Self::Sessions => view! { MonitorIcon() },
        }
    }
}

#[component]
pub fn ProfileSettingsModal() -> View {
    let screen_wrapper = use_context::<ScreenWrapper>();
    let user_profile = use_context::<UserProfileContext>();
    let modal_context = use_context::<UiModalContext>();
    let server_context = use_context::<ServerContext>();
    let channel_context = use_context::<ChannelContext>();
    let voice_context = use_context::<VoiceContext>();
    let create_server_context = use_context::<CreateServerContext>();

    let active_tab = modal_context.settings_tab;
    let show_logout_confirm = modal_context.show_logout_confirm;
    active_tab.set(None);
    show_logout_confirm.set(false);
    modal_context.toast_message.set(None);
    let is_logging_out = create_signal(false);
    let draft = ProfileDraft::new(user_profile, modal_context.settings_save);
    let dirty = create_selector(move || draft.changed(user_profile));
    let body = create_node_ref();
    let select_tab = move |tab| {
        if draft.state.get_untracked().saving() {
            return;
        }
        if let Some(node) = body.try_get() {
            use wasm_bindgen::JsCast;
            node.unchecked_into::<web_sys::HtmlElement>()
                .set_scroll_top(0);
        }
        active_tab.set(Some(tab));
    };

    let theme_status_msg = create_signal(String::new());
    let theme_status_is_error = create_signal(false);

    let close = move || {
        if !draft.state.get_untracked().saving() {
            modal_context.is_profile_settings_open.set(false);
        }
    };
    let go_back = move || {
        if !draft.state.get_untracked().saving() {
            active_tab.set(None);
        }
    };

    let handle_logout = move || {
        show_logout_confirm.set(true);
    };

    let confirm_logout = move || {
        if is_logging_out.get_untracked() {
            return;
        }
        is_logging_out.set(true);

        spawn_local(async move {
            let uid = user_profile.user_id.get_untracked();
            VoiceManager::disconnect(voice_context, uid).await;
            WsService::stop_and_reset().await;
            let _ = Api::logout().await;

            if let Some(storage) = web_sys::window()
                .and_then(|w| w.local_storage().ok())
                .flatten()
            {
                for key in [
                    "gilvave_cached_user_id",
                    "gilvave_cached_username",
                    "gilvave_cached_display_name",
                    "gilvave_cached_avatar",
                    "gilvave_cached_banner",
                    "gilvave_cached_bio",
                ] {
                    let _ = storage.remove_item(key);
                }
            }

            screen_wrapper.set(ActiveScreen::Login);
            user_profile.user_id.set(None);
            user_profile.username.set(String::new());
            user_profile.display_name.set(String::new());
            user_profile.avatar.set(String::new());
            user_profile.banner.set(String::new());
            user_profile.bio.set(String::new());
            user_profile.friends.set(Vec::new());
            user_profile.friends_loading.set(false);

            server_context.current.set(None);
            server_context.list.set(Vec::new());
            server_context.members.set(Vec::new());
            server_context.voice_avatars.set(Default::default());
            server_context
                .online_users
                .set(std::collections::HashSet::new());

            channel_context.current.set(None);
            channel_context.text.set(Vec::new());
            channel_context.voice.set(Vec::new());
            channel_context.messages.set(Vec::new());
            channel_context.is_direct_exists.set(None);

            voice_context
                .connection_status
                .set(VoiceConnectionStatus::Disconnected);
            voice_context.current_channel_id.set(None);
            voice_context
                .channel_participants
                .set(std::collections::HashMap::new());

            modal_context.search_open.set(false);
            modal_context.replying_to.set(None);
            modal_context.editing_message.set(None);
            modal_context.forwarding_message.set(None);
            modal_context.lightbox_image.set(None);
            modal_context.active_fullscreen_video.set(None);
            modal_context.draft_message.set(String::new());
            modal_context.pending_attachments.update(|list| {
                for a in list.drain(..) {
                    a.revoke();
                }
            });
            modal_context.pending_deleted_file_ids.set(Vec::new());
            modal_context.selected_dm_name.set(None);
            modal_context.is_profile_settings_open.set(false);
            modal_context.is_server_settings_open.set(false);
            modal_context.is_create_channel_open.set(false);
            modal_context.is_forward_modal_open.set(false);
            modal_context.is_message_editor_open.set(false);
            modal_context.is_server_overview_open.set(false);
            create_server_context.is_modal_open.set(false);

            show_logout_confirm.set(false);
        });
    };

    view! {
        div(
            class="server-modal-overlay large", data-no-swipe="",
            on:click=move |_| { if !dirty.get_untracked() { close(); } },
        ) {
            div(
                class=move || if active_tab.get().is_some() { "server-modal profile-settings-modal in-section" } else { "server-modal profile-settings-modal" },
                role="dialog", aria-modal="true", aria-labelledby="profile-settings-title",
                on:click=move |e: web_sys::MouseEvent| e.stop_propagation(),
            ) {
                div(class="profile-modal-top-bar") {
                    button(class="settings-back", r#type="button", aria-label="К разделам настроек", on:click=move |_| go_back()) {
                        ArrowLeftIcon()
                    }
                    div(class="profile-modal-title", id="profile-settings-title") {
                        (move || active_tab.get().map_or("Настройки", SettingsTab::label))
                    }
                    button(class="modal-close-icon-btn", disabled=move || draft.state.get().saving(), on:click=move |_| close(), title="Закрыть", aria-label="Закрыть настройки") {
                        CloseSmallIcon()
                    }
                }

                div(class="profile-modal-layout") {
                    nav(class="profile-sidebar-tabs", aria-label="Разделы настроек") {
                        crate::components::features::identity::SettingsIdentity(name=draft.username, pictures=draft.pictures)
                        h4 { "Настройки" }
                        (SettingsTab::ALL.into_iter().map(|tab| {
                            view! {
                                button(
                                    r#type="button",
                                    data-desktop-only=if tab == SettingsTab::System { "true" } else { "false" },
                                    class=move || if active_tab.get().unwrap_or(SettingsTab::Profile) == tab { "profile-tab-item active" } else { "profile-tab-item" },
                                    on:click=move |_| select_tab(tab),
                                ) {
                                    (tab.icon())
                                    span { (tab.label()) }
                                }
                            }
                        }).collect::<Vec<View>>())
                        div(class="profile-tab-divider")
                        button(class="profile-tab-item logout", r#type="button", on:click=move |_| handle_logout()) {
                            LogOutIcon()
                            span { "Выйти из аккаунта" }
                        }
                    }

                    div(class="profile-content-body", r#ref=body) {
                        (match active_tab.get().unwrap_or(SettingsTab::Profile) {
                            SettingsTab::Profile => view! {
                                ProfileTab(draft=draft,dirty=dirty)
                            },
                            SettingsTab::Appearance => view! {
                                AppearanceTab(
                                    theme_status_msg=theme_status_msg,
                                    theme_status_is_error=theme_status_is_error,
                                )
                            },
                            SettingsTab::System => view! {
                                SystemTab()
                            },
                            SettingsTab::Network => view! {
                                NetworkTab()
                            },
                            SettingsTab::Security => view! {
                                SecurityTab(
                                    on_logout=handle_logout,
                                    on_go_to_sessions=move || select_tab(SettingsTab::Sessions),
                                )
                            },
                            SettingsTab::Sessions => view! {
                                SessionsTab()
                            },
                        })
                    }
                }
            }
        }

        (if show_logout_confirm.get() {
            view! {
                div(
                    class="island-confirm-overlay profile-logout-confirm-overlay",
                    on:click=move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        if !is_logging_out.get() {
                            show_logout_confirm.set(false);
                        }
                    },
                ) {
                    div(
                        class="island-confirm-card profile-logout-confirm-card",
                        on:click=move |e: web_sys::MouseEvent| e.stop_propagation(),
                    ) {
                        div(class="island-confirm-header") {
                            div(class="island-confirm-icon-badge danger") {
                                LogOutIcon()
                            }
                            span(class="island-confirm-title") { "Выйти из аккаунта?" }
                        }
                        p(class="island-confirm-desc") {
                            "Вы действительно хотите завершить текущую сессию и выйти из своей учётной записи на этом устройстве?"
                        }
                        div(class="island-confirm-actions") {
                            button(
                                r#type="button",
                                class="island-confirm-btn cancel-btn",
                                disabled=move || is_logging_out.get(),
                                on:click=move |e: web_sys::MouseEvent| {
                                    e.stop_propagation();
                                    show_logout_confirm.set(false);
                                },
                            ) {
                                "Отмена"
                            }
                            button(
                                r#type="button",
                                class="island-confirm-btn danger-btn",
                                disabled=move || is_logging_out.get(),
                                on:click=move |e: web_sys::MouseEvent| {
                                    e.stop_propagation();
                                    confirm_logout();
                                },
                            ) {
                                (if is_logging_out.get() { "Выход..." } else { "Выйти" })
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
