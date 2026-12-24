use sycamore::prelude::*;

use crate::components::ui::icons::GlobeIcon;

#[component]
pub fn WebProxyNotice() -> View {
    view! {
        div(class="tab-pane network-settings-pane") {
            h3(class="tab-title") { "Сеть и прокси" }
            div(class="network-notice-card") {
                div(class="network-notice-icon") {
                    GlobeIcon()
                }
                div(class="network-notice-body") {
                    h4 { "Прокси управляется браузером" }
                    p {
                        "В веб-версии приложение не может самостоятельно задавать прокси-сервер из-за ограничений безопасности браузера."
                    }
                    p {
                        "Браузер автоматически использует системный прокси или расширение. Встроенный прокси-движок с поддержкой HTTP, HTTPS и SOCKS5 доступен в десктопном и Android-приложениях Gilvave."
                    }
                }
            }
        }
    }
}

#[component]
pub fn AndroidUnsupportedNotice() -> View {
    view! {
        div(class="tab-pane network-settings-pane") {
            h3(class="tab-title") { "Сеть и прокси" }
            div(class="network-notice-card warning") {
                div(class="network-notice-icon") {
                    GlobeIcon()
                }
                div(class="network-notice-body") {
                    h4 { "Прокси не поддерживается системным WebView" }
                    p {
                        "Версия Android WebView на этом устройстве не поддерживает программное переопределение прокси (PROXY_OVERRIDE)."
                    }
                    p {
                        "Обновите Android System WebView в Google Play или используйте системные настройки сети устройства."
                    }
                }
            }
        }
    }
}
