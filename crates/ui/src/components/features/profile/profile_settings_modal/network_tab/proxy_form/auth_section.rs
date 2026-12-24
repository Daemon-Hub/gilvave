use gilvave_core::proxy::ProxyScheme;
use sycamore::prelude::*;

#[component(inline_props)]
pub(super) fn AuthSection(
    scheme: ReadSignal<ProxyScheme>,
    auth_enabled: Signal<bool>,
    username_input: Signal<String>,
    password_input: Signal<String>,
    has_saved_password: ReadSignal<bool>,
    clear_saved_password: Signal<bool>,
) -> View {
    view! {
        div(
            class="vscode-toggle-row proxy-toggle-spacer",
            role="switch",
            tabindex="0",
            aria-checked=move || if auth_enabled.get() { "true" } else { "false" },
            on:click=move |_| auth_enabled.set(!auth_enabled.get()),
            on:keydown=move |e: web_sys::KeyboardEvent| {
                if e.key() == "Enter" || e.key() == " " {
                    e.prevent_default();
                    auth_enabled.set(!auth_enabled.get());
                }
            },
        ) {
            div(class=move || if auth_enabled.get() { "vscode-switch active" } else { "vscode-switch" }) {
                div(class="vscode-switch-thumb")
            }
            span(class="vscode-switch-label") { "Требуется авторизация" }
        }

        (if auth_enabled.get() {
            view! {
                div(class="proxy-auth-box") {
                    (if scheme.get() == ProxyScheme::Http {
                        view! {
                            div(class="proxy-inline-alert warning") {
                                "При использовании обычного HTTP-прокси логин и пароль передаются в заголовках без шифрования. Для защиты учётных данных рекомендуется HTTPS или SOCKS5."
                            }
                        }
                    } else {
                        view! {}
                    })

                    div(class="proxy-host-port-grid") {
                        div(class="proxy-field") {
                            label(class="proxy-field-label") { "Имя пользователя" }
                            input(
                                r#type="text",
                                class="proxy-input",
                                placeholder="username",
                                autocomplete="off",
                                bind:value=username_input,
                            )
                        }
                        div(class="proxy-field") {
                            label(class="proxy-field-label") { "Пароль" }
                            input(
                                r#type="password",
                                class="proxy-input",
                                placeholder=move || {
                                    if has_saved_password.get() && !clear_saved_password.get() {
                                        "Пароль сохранён (оставьте пустым, чтобы не менять)"
                                    } else {
                                        "Введите пароль"
                                    }
                                },
                                autocomplete="off",
                                bind:value=password_input,
                            )
                        }
                    }

                    (if has_saved_password.get() && !clear_saved_password.get() {
                        view! {
                            div(class="proxy-password-meta") {
                                span { "Пароль хранится в защищённом хранилище устройства." }
                                button(
                                    r#type="button",
                                    class="proxy-link-danger",
                                    on:click=move |_| {
                                        clear_saved_password.set(true);
                                        password_input.set(String::new());
                                    },
                                ) { "Удалить пароль" }
                            }
                        }
                    } else {
                        view! {}
                    })
                }
            }
        } else {
            view! {}
        })
    }
}
