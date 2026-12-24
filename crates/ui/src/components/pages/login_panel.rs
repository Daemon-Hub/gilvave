use sycamore::web::events::SubmitEvent;
use sycamore::{futures::spawn_local_scoped, prelude::*};

use crate::components::{
    common::{ActiveScreen, ScreenWrapper, classes},
    features::profile::profile_settings_modal::network_tab::NetworkTab,
    ui::{
        icons::{CloseSmallIcon, GlobeIcon},
        input_group::InputGroup,
        spinner::Spinner,
        submit_button::SubmitButton,
    },
};
use crate::http::api::Api;
use crate::utils::{invoke_command, is_tauri};
use gilvave_core::dto::{
    command::{CommandArgs, CommandResponse, CommandResult},
    users::LoginRequest,
};

#[derive(Props)]
pub struct LoginFormProps {
    is_active: MaybeDyn<bool>,
}

#[component]
pub fn LoginPanel(props: LoginFormProps) -> View {
    let email = create_signal(String::new());
    let password = create_signal(String::new());
    let email_error = create_signal(false);
    let password_error = create_signal(false);
    let server_error = create_signal(None::<String>);
    let loading = create_signal(false);
    let show_proxy_modal = create_signal(false);

    let on_submit = move |event: SubmitEvent| {
        event.prevent_default();
        server_error.set(None);

        let mut is_valid = true;

        if email.with(|e| e.trim().is_empty()) {
            email_error.set(true);
            is_valid = false;
        } else {
            email_error.set(false);
        }

        if password.with(|p| p.is_empty()) {
            password_error.set(true);
            is_valid = false;
        } else {
            password_error.set(false);
        }

        if is_valid {
            let screen_wrapper = use_context::<ScreenWrapper>();
            spawn_local_scoped(async move {
                loading.set(true);
                let device_info = match invoke_command(CommandArgs::GetDeviceInfo.to_json()).await {
                    CommandResult::Ok(CommandResponse::GetDeviceInfo(info)) => info.to_json(),
                    _ => gilvave_core::settings::collect_device_info().to_json(),
                };
                let res = Api::login(LoginRequest {
                    email: email.get_clone().trim().to_string(),
                    password: password.get_clone(),
                    device_info,
                })
                .await;
                loading.set(false);
                match res {
                    Ok(()) => {
                        password.set(String::new());
                        server_error.set(None);
                        screen_wrapper.set(ActiveScreen::Home);
                    }
                    Err(err) => {
                        let msg = if err.message().trim().is_empty() {
                            format!("Ошибка входа ({})", err.code())
                        } else {
                            err.message().to_string()
                        };
                        server_error.set(Some(msg));
                    }
                }
            });
        }
    };

    view! {
        div(
            class=classes(vec![
                "form-panel".into(),
                ("active", props.is_active.clone()).into(),
            ]),
        ) {
            h2 { "Добро пожаловать!" }
            p(class="auth-subtitle") { "Войдите в свой аккаунт Gilvave" }

            (if let Some(err) = server_error.get_clone() {
                view! {
                    div(class="auth-error-banner", role="alert") { (err) }
                }
            } else {
                view! {}
            })

            form(on:submit=on_submit) {
                InputGroup(
                    r#type="text",
                    placeholder="adam@mail.com",
                    bind:value=email,
                    label="Email",
                    is_error=email_error.into(),
                    error_message="Введите email",
                )

                InputGroup(
                    r#type="password",
                    placeholder="••••••••",
                    bind:value=password,
                    label="Пароль",
                    is_error=password_error.into(),
                    error_message="Введите пароль",
                )

                SubmitButton() { "Войти" }
            }
            (if loading.get() {
                view! { Spinner(label="Вход в аккаунт...") }
            } else {
                view! {}
            })
            (if is_tauri() {
                view! {
                    div(class="auth-proxy-footer") {
                        button(
                            r#type="button",
                            class="auth-proxy-btn",
                            on:click=move |_| show_proxy_modal.set(true),
                        ) {
                            GlobeIcon()
                            span { "Настройки прокси" }
                        }
                    }
                }
            } else {
                view! {}
            })
            (if show_proxy_modal.get() {
                view! {
                    div(
                        class="server-modal-overlay large",
                        on:click=move |_| show_proxy_modal.set(false),
                    ) {
                        div(
                            class="server-modal login-proxy-modal",
                            on:click=move |e: web_sys::MouseEvent| e.stop_propagation(),
                        ) {
                            div(class="profile-modal-top-bar") {
                                div(class="profile-modal-title") { "Настройки сети и прокси" }
                                button(
                                    r#type="button",
                                    class="modal-close-icon-btn",
                                    title="Закрыть",
                                    aria-label="Закрыть настройки прокси",
                                    on:click=move |_| show_proxy_modal.set(false),
                                ) {
                                    CloseSmallIcon()
                                }
                            }
                            div(class="login-proxy-modal-body") {
                                NetworkTab()
                            }
                        }
                    }
                }
            } else {
                view! {}
            })
        }
    }
}
