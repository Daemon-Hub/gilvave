//! Security tab with active session management and account logout controls.

use crate::components::ui::icons::{LogOutIcon, MonitorIcon};
use sycamore::prelude::*;

#[component(inline_props)]
pub fn SecurityTab<F1, F2>(on_logout: F1, on_go_to_sessions: F2) -> View
where
    F1: Fn() + Copy + 'static,
    F2: Fn() + Copy + 'static,
{
    let handle_logout = move |_| on_logout();
    let go_to_sessions = move |_| on_go_to_sessions();

    view! {
        div(class="tab-pane") {
            h3(class="tab-title") { "Безопасность и вход" }

            div(class="danger-zone") {
                h4 { "СЕССИЯ И УСТРОЙСТВА" }
                p {
                    "Вы можете завершить текущую сессию на этом устройстве или просмотреть и отозвать доступ с других устройств во вкладке «Сессии»."
                }
                div(class="danger-zone-actions") {
                    button(
                        r#type="button",
                        class="danger-btn logout-btn",
                        on:click=handle_logout,
                    ) {
                        LogOutIcon()
                        span { "Выйти из аккаунта" }
                    }
                    button(
                        r#type="button",
                        class="secondary-btn sessions-shortcut-btn",
                        on:click=go_to_sessions,
                    ) {
                        MonitorIcon()
                        span { "Управление сессиями →" }
                    }
                }
            }
        }
    }
}
