use sycamore::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UiModeChoice {
    System,
    Direct,
    Manual,
}

#[component(inline_props)]
pub(super) fn ModeSelector(mode_choice: Signal<UiModeChoice>) -> View {
    let cycle_mode = move |delta: isize| {
        let idx: isize = match mode_choice.get_untracked() {
            UiModeChoice::System => 0,
            UiModeChoice::Direct => 1,
            UiModeChoice::Manual => 2,
        };
        let next = (idx + delta).rem_euclid(3);
        mode_choice.set(match next {
            0 => UiModeChoice::System,
            1 => UiModeChoice::Direct,
            _ => UiModeChoice::Manual,
        });
    };

    view! {
        div(class="vscode-setting-item") {
            div(class="vscode-setting-header") {
                span(class="vscode-setting-category") { "Network › Proxy: " }
                span(class="vscode-setting-name") { "Режим подключения" }
            }
            p(class="vscode-setting-desc") {
                "Выберите способ маршрутизации сетевого трафика клиента (API, WebSocket, медиафайлы и звонки)."
            }

            div(
                class="proxy-mode-group",
                role="radiogroup",
                aria-label="Режим прокси",
            ) {
                button(
                    r#type="button",
                    role="radio",
                    aria-checked=move || if mode_choice.get() == UiModeChoice::System { "true" } else { "false" },
                    class=move || if mode_choice.get() == UiModeChoice::System { "proxy-mode-btn active" } else { "proxy-mode-btn" },
                    on:click=move |_| mode_choice.set(UiModeChoice::System),
                    on:keydown=move |e: web_sys::KeyboardEvent| {
                        match e.key().as_str() {
                            "ArrowRight" | "ArrowDown" => { e.prevent_default(); cycle_mode(1); }
                            "ArrowLeft" | "ArrowUp" => { e.prevent_default(); cycle_mode(-1); }
                            _ => {}
                        }
                    },
                ) {
                    span(class="mode-title") { "Системный" }
                    span(class="mode-sub") { "Настройки ОС" }
                }
                button(
                    r#type="button",
                    role="radio",
                    aria-checked=move || if mode_choice.get() == UiModeChoice::Direct { "true" } else { "false" },
                    class=move || if mode_choice.get() == UiModeChoice::Direct { "proxy-mode-btn active" } else { "proxy-mode-btn" },
                    on:click=move |_| mode_choice.set(UiModeChoice::Direct),
                    on:keydown=move |e: web_sys::KeyboardEvent| {
                        match e.key().as_str() {
                            "ArrowRight" | "ArrowDown" => { e.prevent_default(); cycle_mode(1); }
                            "ArrowLeft" | "ArrowUp" => { e.prevent_default(); cycle_mode(-1); }
                            _ => {}
                        }
                    },
                ) {
                    span(class="mode-title") { "Без прокси" }
                    span(class="mode-sub") { "Напрямую" }
                }
                button(
                    r#type="button",
                    role="radio",
                    aria-checked=move || if mode_choice.get() == UiModeChoice::Manual { "true" } else { "false" },
                    class=move || if mode_choice.get() == UiModeChoice::Manual { "proxy-mode-btn active" } else { "proxy-mode-btn" },
                    on:click=move |_| mode_choice.set(UiModeChoice::Manual),
                    on:keydown=move |e: web_sys::KeyboardEvent| {
                        match e.key().as_str() {
                            "ArrowRight" | "ArrowDown" => { e.prevent_default(); cycle_mode(1); }
                            "ArrowLeft" | "ArrowUp" => { e.prevent_default(); cycle_mode(-1); }
                            _ => {}
                        }
                    },
                ) {
                    span(class="mode-title") { "Вручную" }
                    span(class="mode-sub") { "HTTP / HTTPS / SOCKS5" }
                }
            }
        }
    }
}
