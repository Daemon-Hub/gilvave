mod auth_section;
mod manual_fields;
mod mode_selector;

use std::num::NonZeroU16;

use gilvave_core::{
    dto::command::{CommandArgs, CommandResponse, CommandResult},
    proxy::{
        ManualProxy, ProxyEndpoint, ProxyHost, ProxyMode, ProxyPasswordChange, ProxyScheme,
        ProxySecret, ProxySettingsView, ProxyUsername,
    },
};
use sycamore::{futures::spawn_local_scoped, prelude::*};

use self::{
    manual_fields::ManualFields,
    mode_selector::{ModeSelector, UiModeChoice},
};
use crate::{
    components::common::ConnectivityContext,
    utils::{
        android_proxy_apply, android_proxy_bridge_present, android_proxy_clear,
        android_proxy_direct, android_proxy_last_error, invoke_command, is_android_webview,
    },
    voice::VoiceManager,
};

#[derive(Clone, PartialEq, Eq)]
enum TestState {
    Idle,
    Loading,
    Success(u32),
    Error(String),
}

#[component(inline_props)]
pub fn ProxyForm(initial: ProxySettingsView) -> View {
    let connectivity = use_context::<ConnectivityContext>();

    let (
        init_choice,
        init_scheme,
        init_host,
        init_port,
        init_override,
        init_auth,
        init_user,
        init_strict,
    ) = match &initial.mode {
        ProxyMode::System => (
            UiModeChoice::System,
            ProxyScheme::Socks5,
            String::new(),
            "1080".to_string(),
            String::new(),
            false,
            String::new(),
            true,
        ),
        ProxyMode::Direct => (
            UiModeChoice::Direct,
            ProxyScheme::Socks5,
            String::new(),
            "1080".to_string(),
            String::new(),
            false,
            String::new(),
            true,
        ),
        ProxyMode::Manual(m) => (
            UiModeChoice::Manual,
            m.endpoint.scheme,
            m.endpoint.host.as_str().to_string(),
            m.endpoint.port.get().to_string(),
            m.server_host_override
                .as_ref()
                .map(|h| h.as_str().to_string())
                .unwrap_or_default(),
            m.username.is_some() || initial.has_password,
            m.username
                .as_ref()
                .map(|u| u.as_str().to_string())
                .unwrap_or_default(),
            m.strict,
        ),
    };

    let mode_choice = create_signal(init_choice);
    let scheme = create_signal(init_scheme);
    let host_input = create_signal(init_host);
    let port_input = create_signal(init_port);
    let server_override_input = create_signal(init_override);
    let auth_enabled = create_signal(init_auth);
    let username_input = create_signal(init_user);
    let password_input = create_signal(String::new());
    let has_saved_password = create_signal(initial.has_password);
    let clear_saved_password = create_signal(false);
    let strict_mode = create_signal(init_strict);

    let test_state = create_signal(TestState::Idle);
    let save_error = create_signal(Option::<String>::None);
    let save_success = create_signal(Option::<String>::None);
    let is_saving = create_signal(false);
    let restart_required = create_signal(false);

    let build_draft = move || -> Result<(ProxyMode, ProxyPasswordChange), String> {
        let choice = mode_choice.get_untracked();
        match choice {
            UiModeChoice::System => Ok((ProxyMode::System, ProxyPasswordChange::Keep)),
            UiModeChoice::Direct => Ok((ProxyMode::Direct, ProxyPasswordChange::Keep)),
            UiModeChoice::Manual => {
                let raw_host = host_input.get_clone();
                let host = ProxyHost::try_new(&raw_host)
                    .map_err(|e| format!("Некорректный хост: {}", e.message()))?;
                let port_num = port_input
                    .get_clone()
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .and_then(NonZeroU16::new)
                    .ok_or_else(|| "Порт должен быть числом от 1 до 65535".to_string())?;

                let raw_override = server_override_input.get_clone();
                let server_host_override = if raw_override.trim().is_empty() {
                    None
                } else {
                    Some(ProxyHost::try_new(&raw_override).map_err(|e| {
                        format!("Некорректный адрес перенаправления: {}", e.message())
                    })?)
                };

                let (username, password_change) = if auth_enabled.get_untracked() {
                    let raw_user = username_input.get_clone();
                    let trimmed_user = raw_user.trim();
                    if trimmed_user.is_empty() {
                        return Err("Введите имя пользователя для авторизации".to_string());
                    }
                    let user = ProxyUsername::try_new(trimmed_user)
                        .map_err(|e| format!("Некорректный логин: {}", e.message()))?;
                    let raw_pass = password_input.get_clone();
                    let pass_change = if !raw_pass.is_empty() {
                        let secret = ProxySecret::try_new(raw_pass)
                            .map_err(|e| format!("Некорректный пароль: {}", e.message()))?;
                        ProxyPasswordChange::Set(secret)
                    } else if clear_saved_password.get_untracked() {
                        ProxyPasswordChange::Clear
                    } else {
                        ProxyPasswordChange::Keep
                    };
                    (Some(user), pass_change)
                } else {
                    (None, ProxyPasswordChange::Clear)
                };

                let manual = ManualProxy {
                    endpoint: ProxyEndpoint {
                        scheme: scheme.get_untracked(),
                        host,
                        port: port_num,
                    },
                    username,
                    strict: strict_mode.get_untracked(),
                    server_host_override,
                };
                Ok((ProxyMode::Manual(manual), password_change))
            }
        }
    };

    let on_test = move |_| {
        save_error.set(None);
        save_success.set(None);
        match build_draft() {
            Ok((ProxyMode::Manual(manual), password_change)) => {
                test_state.set(TestState::Loading);
                spawn_local_scoped(async move {
                    match invoke_command(
                        CommandArgs::TestProxy {
                            manual,
                            password: password_change,
                        }
                        .to_json(),
                    )
                    .await
                    {
                        CommandResult::Ok(CommandResponse::ProxyTest(res)) => {
                            test_state.set(TestState::Success(res.latency_ms));
                        }
                        CommandResult::Error(err) => {
                            test_state.set(TestState::Error(err.message().to_string()));
                        }
                        _ => {
                            test_state.set(TestState::Error(
                                "Неожиданный ответ при проверке прокси".to_string(),
                            ));
                        }
                    }
                });
            }
            Ok(_) => {}
            Err(msg) => {
                test_state.set(TestState::Error(msg));
            }
        }
    };

    let on_save = move |_| {
        if is_saving.get_untracked() {
            return;
        }
        save_error.set(None);
        save_success.set(None);

        let (new_mode, password_change) = match build_draft() {
            Ok(pair) => pair,
            Err(msg) => {
                save_error.set(Some(msg));
                return;
            }
        };

        let clear_requested = matches!(password_change, ProxyPasswordChange::Clear);
        let new_pass_written = matches!(password_change, ProxyPasswordChange::Set(_));
        let mode_for_ctx = new_mode.clone();

        is_saving.set(true);
        spawn_local_scoped(async move {
            let res = invoke_command(
                CommandArgs::SetProxySettings {
                    mode: new_mode,
                    password: password_change,
                }
                .to_json(),
            )
            .await;
            is_saving.set(false);

            match res {
                CommandResult::Ok(CommandResponse::SetProxySettings(saved)) => {
                    if new_pass_written {
                        has_saved_password.set(true);
                        password_input.set(String::new());
                        clear_saved_password.set(false);
                    } else if clear_requested {
                        has_saved_password.set(false);
                        password_input.set(String::new());
                        clear_saved_password.set(false);
                    }

                    VoiceManager::set_proxy_policy(&mode_for_ctx);

                    let android_apply_err = if android_proxy_bridge_present() {
                        let applied = match (&mode_for_ctx, saved.bridge_port) {
                            (ProxyMode::Manual(_), Some(port)) => android_proxy_apply(port),
                            (ProxyMode::Direct, _) => android_proxy_direct(),
                            _ => android_proxy_clear(),
                        };
                        if applied {
                            None
                        } else {
                            let detail = android_proxy_last_error().unwrap_or_else(|| {
                                "неизвестная ошибка WebView ProxyController".to_string()
                            });
                            Some(format!(
                                "Настройки сохранены, но Android WebView не применил прокси: {detail}"
                            ))
                        }
                    } else if is_android_webview() && matches!(mode_for_ctx, ProxyMode::Manual(_)) {
                        Some(
                            "Настройки сохранены, но мост Android WebView ProxyController недоступен."
                                .to_string(),
                        )
                    } else {
                        None
                    };

                    connectivity.proxy_mode.set(mode_for_ctx);
                    connectivity.proxy_status.set(saved.status);

                    restart_required.set(saved.restart_required);
                    if let Some(err_msg) = android_apply_err {
                        save_error.set(Some(err_msg));
                    } else if saved.restart_required {
                        save_success.set(Some(
                            "Настройки сохранены. Перезапустите приложение для применения нового режима."
                                .to_string(),
                        ));
                    } else {
                        save_success
                            .set(Some("Настройки прокси сохранены и применены.".to_string()));
                    }
                }
                CommandResult::Error(err) => {
                    save_error.set(Some(err.message().to_string()));
                }
                _ => {
                    save_error.set(Some("Не удалось сохранить настройки прокси".to_string()));
                }
            }
        });
    };

    let on_restart_now = move |_| {
        spawn_local_scoped(async move {
            let _ = invoke_command(CommandArgs::RestartApp.to_json()).await;
        });
    };

    view! {
        div(class="network-form-stack") {
            ModeSelector(mode_choice=mode_choice)

            (if mode_choice.get() == UiModeChoice::Manual {
                view! {
                    ManualFields(
                        scheme=scheme,
                        host_input=host_input,
                        port_input=port_input,
                        server_override_input=server_override_input,
                        auth_enabled=auth_enabled,
                        username_input=username_input,
                        password_input=password_input,
                        has_saved_password=*has_saved_password,
                        clear_saved_password=clear_saved_password,
                        strict_mode=strict_mode,
                    )
                }
            } else {
                view! {}
            })

            (if let Some(err) = save_error.get_clone() {
                view! { div(class="proxy-inline-alert error", role="alert") { (err) } }
            } else {
                view! {}
            })

            (if let Some(ok) = save_success.get_clone() {
                view! {
                    div(class="proxy-inline-alert success", role="status") {
                        span { (ok) }
                        (if restart_required.get() {
                            view! {
                                button(
                                    r#type="button",
                                    class="proxy-restart-btn",
                                    on:click=on_restart_now,
                                ) { "Перезапустить сейчас" }
                            }
                        } else {
                            view! {}
                        })
                    }
                }
            } else {
                view! {}
            })

            (match test_state.get_clone() {
                TestState::Idle => view! {},
                TestState::Loading => view! {
                    div(class="proxy-inline-alert info", role="status") { "Проверка подключения через прокси..." }
                },
                TestState::Success(ms) => view! {
                    div(class="proxy-inline-alert success", role="status") {
                        (format!("Подключение успешно ({ms} мс)."))
                    }
                },
                TestState::Error(msg) => view! {
                    div(class="proxy-inline-alert error", role="alert") {
                        (format!("Ошибка проверки: {msg}"))
                    }
                },
            })

            div(class="proxy-actions-bar") {
                (if mode_choice.get() == UiModeChoice::Manual {
                    view! {
                        button(
                            r#type="button",
                            class="proxy-secondary-btn",
                            disabled=move || test_state.get_clone() == TestState::Loading,
                            on:click=on_test,
                        ) { "Проверить подключение" }
                    }
                } else {
                    view! {}
                })
                button(
                    r#type="button",
                    class="proxy-primary-btn",
                    disabled=move || is_saving.get(),
                    on:click=on_save,
                ) {
                    (if is_saving.get() { "Сохранение..." } else { "Сохранить" })
                }
            }
        }
    }
}
