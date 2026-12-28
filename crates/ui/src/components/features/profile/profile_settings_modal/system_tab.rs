//! Desktop system preferences.

use crate::components::common::UiModalContext;
use sycamore::prelude::*;

#[component]
pub fn SystemTab() -> View {
    let modal_context = use_context::<UiModalContext>();
    let is_close_to_tray_sig = modal_context.is_close_to_tray;

    view! {
        div(class="tab-pane system-settings-pane") {
            h3(class="tab-title") { "Системные настройки" }

            (if let Some(enabled) = modal_context.memory_saver {
                view! {
                    div(class="vscode-setting-item") {
                        div(class="vscode-setting-header") {
                            span(class="vscode-setting-name") { "Экономия памяти" }
                        }
                        p(id="memory-saver-description", class="vscode-setting-desc") {
                            "WebView2 освобождает память активнее. После паузы чат может откликаться чуть медленнее. Во время звонков и просмотра видео на весь экран экономия приостанавливается."
                        }
                        button(
                            class="vscode-toggle-row",
                            r#type="button",
                            role="switch",
                            aria-label="Экономия памяти",
                            aria-describedby="memory-saver-description",
                            aria-checked=move || if enabled.get() { "true" } else { "false" },
                            on:click=move |_| {
                                let next = !enabled.get_untracked();
                                crate::components::common::save_memory_saver(next);
                                enabled.set(next);
                            },
                        ) {
                            span(class=move || if enabled.get() { "vscode-switch active" } else { "vscode-switch" }) {
                                span(class="vscode-switch-thumb")
                            }
                            span(class="vscode-switch-label") { "Экономить память в чате" }
                        }
                    }
                }
            } else { view! {} })

            (if !crate::components::common::is_mobile_device() {
                view! {
                    div(class="vscode-setting-item") {
                        div(class="vscode-setting-header") {
                            span(class="vscode-setting-category") { "Workbench › System: " }
                            span(class="vscode-setting-name") { "Close to Tray" }
                        }
                        p(class="vscode-setting-desc") {
                            "Сворачивать окно в системный трей при нажатии на кнопку закрытия (крестик). Если отключено, приложение полностью завершает работу при закрытии."
                        }
                        div(
                            class="vscode-toggle-row",
                            on:click=move |_| {
                                is_close_to_tray_sig.set(!is_close_to_tray_sig.get());
                            },
                        ) {
                            div(
                                class=move || {
                                    if is_close_to_tray_sig.get() {
                                        "vscode-switch active"
                                    } else {
                                        "vscode-switch"
                                    }
                                },
                            ) {
                                div(class="vscode-switch-thumb")
                            }
                            span(class="vscode-switch-label") {
                                (move || {
                                    if is_close_to_tray_sig.get() {
                                        "Сворачивать в системный трей при закрытии"
                                    } else {
                                        "Полностью закрывать приложение при нажатии на крестик"
                                    }
                                })
                            }
                        }
                    }
                }
            } else {
                view! {
                    div(class="vscode-setting-item") {
                        div(class="vscode-setting-header") {
                            span(class="vscode-setting-category") { "Workbench › System: " }
                            span(class="vscode-setting-name") { "Системный трей" }
                        }
                        p(class="vscode-setting-desc") {
                            "Настройки системного трея и поведения окон доступны в десктопной версии приложения."
                        }
                    }
                }
            })
        }
    }
}
