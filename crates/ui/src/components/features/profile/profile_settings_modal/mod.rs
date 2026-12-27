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
use self::profile_tab::ProfileTab;
use self::security_tab::SecurityTab;
use self::system_tab::SystemTab;
use crate::components::common::{
    ActiveScreen, ChannelContext, CreateServerContext, ScreenWrapper, ServerContext, SettingsTab,
    UiModalContext, UserProfileContext, VoiceConnectionStatus, VoiceContext, uses_mobile_layout,
};
use crate::components::features::profile::sessions_tab::SessionsTab;
use crate::components::ui::icons::{
    ArrowLeftIcon, CloseSmallIcon, GearIcon, GlobeIcon, LockIcon, LogOutIcon, MonitorIcon,
    PaletteIcon, UserIcon,
};
use crate::gateway::service::WsService;
use crate::http::api::Api;
use crate::voice::VoiceManager;
use gilvave_core::dto::users::profile::UpdateProfileInfo;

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
fn SettingsIdentity() -> View {
    let profile = use_context::<UserProfileContext>();
    view! {
        div(class="settings-identity") {
            div(class="settings-banner") {
                (if profile.banner.with(|b| !b.is_empty()) {
                    view! { img(src=profile.banner.get_clone(), alt="") }
                } else { view! {} })
            }
            div(class="settings-identity-name") {
                div(class="settings-avatar") {
                    (if profile.avatar.with(|a| !a.is_empty()) {
                        view! { img(src=profile.avatar.get_clone(), alt="") }
                    } else {
                        let initial = profile.username.with(|n| n.chars().next().unwrap_or('?').to_uppercase().to_string());
                        view! { span(aria-hidden="true") { (initial) } }
                    })
                }
                strong { (profile.username.get_clone()) }
            }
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
    let is_logging_out = create_signal(false);
    let saving = create_signal(false);
    let body = create_node_ref();
    let select_tab = move |tab| {
        if let Some(node) = body.try_get() {
            use wasm_bindgen::JsCast;
            node.unchecked_into::<web_sys::HtmlElement>()
                .set_scroll_top(0);
        }
        active_tab.set(Some(tab));
    };

    let name_input = create_signal(String::new());
    let avatar_input = create_signal(String::new());
    let banner_input = create_signal(String::new());
    let bio_input = create_signal(String::new());

    let theme_status_msg = create_signal(String::new());
    let theme_status_is_error = create_signal(false);

    name_input.set(user_profile.username.get_clone_untracked());
    avatar_input.set(user_profile.avatar.get_clone_untracked());
    banner_input.set(user_profile.banner.get_clone_untracked());
    bio_input.set(user_profile.bio.get_clone_untracked());

    let close = move || modal_context.is_profile_settings_open.set(false);
    let go_back = move || active_tab.set(None);
    let cancel = move || {
        if uses_mobile_layout() {
            name_input.set(user_profile.username.get_clone_untracked());
            avatar_input.set(user_profile.avatar.get_clone_untracked());
            banner_input.set(user_profile.banner.get_clone_untracked());
            bio_input.set(user_profile.bio.get_clone_untracked());
            go_back();
        } else {
            close();
        }
    };
    let handle_save = move || {
        if saving.get_untracked() {
            return;
        }
        let username = name_input.with_untracked(|s| s.trim().to_owned());
        let req = UpdateProfileInfo {
            username: (!username.is_empty()).then_some(username),
            name: None,
            bio: Some(bio_input.get_clone_untracked()),
            avatar: Some(avatar_input.with_untracked(|s| s.trim().to_owned())),
            banner: Some(banner_input.with_untracked(|s| s.trim().to_owned())),
        };
        saving.set(true);
        let account = user_profile.user_id.get_untracked();
        spawn_local(async move {
            let result = Api::update_profile(&req).await;
            if !user_profile.user_id.is_alive() || user_profile.user_id.get_untracked() != account {
                return;
            }
            let still_open = saving.is_alive();
            if still_open {
                saving.set(false);
            }
            match result {
                Ok(user) => {
                    user_profile.apply_profile(&user);
                    crate::components::ui::context_menu::show_toast(
                        &modal_context,
                        false,
                        "Профиль обновлён".to_owned(),
                    );
                    if still_open
                        && active_tab.get_untracked().unwrap_or(SettingsTab::Profile)
                            == SettingsTab::Profile
                    {
                        if uses_mobile_layout() {
                            go_back();
                        } else {
                            close();
                        }
                    }
                }
                Err(err) => crate::components::ui::context_menu::show_toast(
                    &modal_context,
                    true,
                    format!("Ошибка обновления профиля: {}", err.1),
                ),
            }
        });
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
                    "gilvave_cached_avatar",
                    "gilvave_cached_banner",
                    "gilvave_cached_bio",
                ] {
                    let _ = storage.remove_item(key);
                }
            }

            user_profile.user_id.set(None);
            user_profile.username.set(String::new());
            user_profile.avatar.set(String::new());
            user_profile.banner.set(String::new());
            user_profile.bio.set(String::new());
            user_profile.friends.set(Vec::new());

            server_context.current.set(None);
            server_context.list.set(Vec::new());
            server_context.members.set(Vec::new());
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

            modal_context.replying_to.set(None);
            modal_context.editing_message.set(None);
            modal_context.forwarding_message.set(None);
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
            screen_wrapper.set(ActiveScreen::Login);
        });
    };

    view! {
        div(
            class="server-modal-overlay large", data-no-swipe="",
            on:click=move |_| close(),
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
                    button(class="modal-close-icon-btn", on:click=move |_| close(), title="Закрыть", aria-label="Закрыть настройки") {
                        CloseSmallIcon()
                    }
                }

                div(class="profile-modal-layout") {
                    nav(class="profile-sidebar-tabs", aria-label="Разделы настроек") {
                        SettingsIdentity()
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
                                ProfileTab(
                                    name_input=name_input,
                                    avatar_input=avatar_input,
                                    banner_input=banner_input,
                                    bio_input=bio_input,
                                    on_cancel=cancel,
                                    on_save=handle_save,
                                )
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
