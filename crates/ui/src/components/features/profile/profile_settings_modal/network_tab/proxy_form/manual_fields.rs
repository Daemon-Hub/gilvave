use gilvave_core::{
    proxy::{ProxyHost, ProxyScheme, parse_proxy_uri},
    settings::BASE_HTTP_URL,
};
use sycamore::prelude::*;

use super::auth_section::AuthSection;

fn select_scheme_with_default_port(
    scheme: Signal<ProxyScheme>,
    port_input: Signal<String>,
    next_scheme: ProxyScheme,
) {
    scheme.set(next_scheme);
    let should_replace = port_input.with_untracked(|p| {
        let trimmed = p.trim();
        trimmed.is_empty() || matches!(trimmed, "8080" | "443" | "1080")
    });
    if should_replace {
        port_input.set(next_scheme.default_port().to_string());
    }
}

fn is_compiled_loopback_server() -> bool {
    let lower = BASE_HTTP_URL.to_ascii_lowercase();
    lower.contains("://127.0.0.1") || lower.contains("://localhost") || lower.contains("://[::1]")
}

#[component(inline_props)]
pub(super) fn ManualFields(
    scheme: Signal<ProxyScheme>,
    host_input: Signal<String>,
    port_input: Signal<String>,
    server_override_input: Signal<String>,
    auth_enabled: Signal<bool>,
    username_input: Signal<String>,
    password_input: Signal<String>,
    has_saved_password: ReadSignal<bool>,
    clear_saved_password: Signal<bool>,
    strict_mode: Signal<bool>,
) -> View {
    let uri_input = create_signal(String::new());
    let uri_error = create_signal(Option::<String>::None);

    let punycode_warning = create_memo(move || {
        let raw = host_input.get_clone();
        if raw.trim().is_empty() {
            return None;
        }
        match ProxyHost::try_new(&raw) {
            Ok(norm) if ProxyHost::is_idn_converted(&raw, &norm) => Some(norm.as_str().to_string()),
            _ => None,
        }
    });

    let on_parse_uri = move |_| {
        uri_error.set(None);
        let raw = uri_input.get_clone();
        match parse_proxy_uri(&raw) {
            Ok(parsed) => {
                scheme.set(parsed.endpoint.scheme);
                host_input.set(parsed.endpoint.host.as_str().to_string());
                port_input.set(parsed.endpoint.port.get().to_string());
                if let Some(u) = parsed.username {
                    auth_enabled.set(true);
                    username_input.set(u.as_str().to_string());
                }
                if let Some(p) = parsed.password {
                    auth_enabled.set(true);
                    password_input.set(p.expose().to_string());
                    clear_saved_password.set(false);
                }
                uri_input.set(String::new());
            }
            Err(err) => {
                uri_error.set(Some(err.message().to_string()));
            }
        }
    };

    view! {
        div(class="vscode-setting-item") {
            div(class="vscode-setting-header") {
                span(class="vscode-setting-category") { "Network › Proxy: " }
                span(class="vscode-setting-name") { "Параметры сервера" }
            }

            (if is_compiled_loopback_server() {
                view! {
                    div(class="proxy-inline-alert warning") {
                        "Этот клиент собран с локальным адресом сервера (127.0.0.1). Системный WebView на Android и Windows обходит прокси для localhost, поэтому для маршрутизации через прокси на другом устройстве соберите клиент с GILVAVE_HTTP_URL=https://dev.gilvave.internal:3131 (для проверки прокси можно указать IP ПК в поле перенаправления ниже)."
                    }
                }
            } else {
                view! {}
            })

            div(class="proxy-uri-row") {
                input(
                    r#type="text",
                    class="proxy-input",
                    placeholder="Быстрая вставка: http://127.0.0.1:8080 или socks5://user:pass@host:1080",
                    aria-label="Строка подключения прокси",
                    bind:value=uri_input,
                )
                button(
                    r#type="button",
                    class="proxy-secondary-btn",
                    on:click=on_parse_uri,
                ) { "Заполнить" }
            }
            (if let Some(err) = uri_error.get_clone() {
                view! { div(class="proxy-inline-alert error", role="alert") { (err) } }
            } else {
                view! {}
            })

            div(class="proxy-field-label") { "Протокол" }
            div(class="proxy-scheme-group", role="radiogroup", aria-label="Протокол прокси") {
                button(
                    r#type="button",
                    role="radio",
                    aria-checked=move || if scheme.get() == ProxyScheme::Http { "true" } else { "false" },
                    class=move || if scheme.get() == ProxyScheme::Http { "proxy-scheme-btn active" } else { "proxy-scheme-btn" },
                    on:click=move |_| select_scheme_with_default_port(scheme, port_input, ProxyScheme::Http),
                ) { "HTTP" }
                button(
                    r#type="button",
                    role="radio",
                    aria-checked=move || if scheme.get() == ProxyScheme::Https { "true" } else { "false" },
                    class=move || if scheme.get() == ProxyScheme::Https { "proxy-scheme-btn active" } else { "proxy-scheme-btn" },
                    on:click=move |_| select_scheme_with_default_port(scheme, port_input, ProxyScheme::Https),
                ) { "HTTPS" }
                button(
                    r#type="button",
                    role="radio",
                    aria-checked=move || if scheme.get() == ProxyScheme::Socks5 { "true" } else { "false" },
                    class=move || if scheme.get() == ProxyScheme::Socks5 { "proxy-scheme-btn active" } else { "proxy-scheme-btn" },
                    on:click=move |_| select_scheme_with_default_port(scheme, port_input, ProxyScheme::Socks5),
                ) { "SOCKS5" }
            }

            div(class="proxy-host-port-grid") {
                div(class="proxy-field") {
                    label(class="proxy-field-label") { "Хост (домен или IP)" }
                    input(
                        r#type="text",
                        class="proxy-input",
                        placeholder="127.0.0.1 или proxy.example.com",
                        autocomplete="off",
                        bind:value=host_input,
                    )
                }
                div(class="proxy-field proxy-port-field") {
                    label(class="proxy-field-label") { "Порт" }
                    input(
                        r#type="text",
                        inputmode="numeric",
                        class="proxy-input",
                        placeholder="8080",
                        autocomplete="off",
                        bind:value=port_input,
                    )
                }
            }

            (if let Some(punycode) = punycode_warning.get_clone() {
                view! {
                    div(class="proxy-inline-alert warning") {
                        (format!("Внимание: домен будет преобразован в punycode ({punycode}). Проверьте подлинность адреса."))
                    }
                }
            } else {
                view! {}
            })

            div(class="proxy-field") {
                label(class="proxy-field-label") { "Перенаправление адреса сервера (опционально)" }
                input(
                    r#type="text",
                    class="proxy-input",
                    placeholder="например, 10.34.91.61",
                    autocomplete="off",
                    bind:value=server_override_input,
                )
                p(class="proxy-privacy-note") {
                    "Если прокси не умеет сам подменять dev.gilvave.internal (например, Every Proxy), укажите здесь актуальный IP ПК. Локальный мост направит запросы к серверу через прокси на этот IP, сохранив проверку TLS."
                }
            }

            AuthSection(
                scheme=*scheme,
                auth_enabled=auth_enabled,
                username_input=username_input,
                password_input=password_input,
                has_saved_password=has_saved_password,
                clear_saved_password=clear_saved_password,
            )

            div(
                class="vscode-toggle-row proxy-toggle-spacer",
                role="switch",
                tabindex="0",
                aria-checked=move || if strict_mode.get() { "true" } else { "false" },
                on:click=move |_| strict_mode.set(!strict_mode.get()),
                on:keydown=move |e: web_sys::KeyboardEvent| {
                    if e.key() == "Enter" || e.key() == " " {
                        e.prevent_default();
                        strict_mode.set(!strict_mode.get());
                    }
                },
            ) {
                div(class=move || if strict_mode.get() { "vscode-switch active" } else { "vscode-switch" }) {
                    div(class="vscode-switch-thumb")
                }
                span(class="vscode-switch-label") {
                    "Строгий режим: не подключаться напрямую, если прокси недоступен"
                }
            }

            p(class="proxy-privacy-note") {
                "Прокси-сервер видит домены назначения (CONNECT/SNI), время и объём трафика; содержимое сообщений и файлов остаётся защищено TLS."
            }
        }
    }
}
