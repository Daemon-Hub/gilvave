use gilvave_core::proxy::{ProxyFailure, ProxyMode, ProxyStatus};
use sycamore::prelude::*;

#[component(inline_props)]
pub fn ProxyStatusBanner(mode: ReadSignal<ProxyMode>, status: ReadSignal<ProxyStatus>) -> View {
    let badge_state = create_memo(move || {
        let current_mode = mode.get_clone();
        let current_status = status.get_clone();
        match (&current_mode, &current_status) {
            (ProxyMode::System, _) => (
                "neutral",
                "Системный прокси",
                "Используются сетевые настройки операционной системы.".to_string(),
            ),
            (ProxyMode::Direct, _) => (
                "neutral",
                "Прямое подключение",
                "Системный прокси игнорируется, запросы идут напрямую.".to_string(),
            ),
            (ProxyMode::Manual(_), ProxyStatus::Inactive) => (
                "neutral",
                "Ожидает запуска",
                "Сохраните настройки или перезапустите приложение для запуска локального моста."
                    .to_string(),
            ),
            (ProxyMode::Manual(_), ProxyStatus::Connecting) => (
                "pending",
                "Мост готов к работе",
                "Трафик направляется через локальный мост на указанный прокси.".to_string(),
            ),
            (ProxyMode::Manual(_), ProxyStatus::Active { scheme }) => (
                "active",
                "Подключено через прокси",
                format!(
                    "Туннель активен (протокол: {}).",
                    scheme.as_str().to_uppercase()
                ),
            ),
            (ProxyMode::Manual(_), ProxyStatus::Unreachable { failure }) => {
                let detail = match failure {
                    ProxyFailure::AuthFailed => {
                        "Ошибка авторизации: неверный логин или пароль прокси.".to_string()
                    }
                    ProxyFailure::Timeout => {
                        "Превышено время ожидания ответа от прокси-сервера.".to_string()
                    }
                    ProxyFailure::TlsError { detail } => {
                        format!("Ошибка проверки TLS-сертификата прокси: {detail}")
                    }
                    ProxyFailure::PolicyDenied { detail } => {
                        format!("Соединение отклонено политикой безопасности: {detail}")
                    }
                    ProxyFailure::Unreachable { detail } => {
                        format!("Не удалось подключиться к прокси: {detail}")
                    }
                };
                ("error", "Прокси недоступен", detail)
            }
        }
    });

    view! {
        div(
            class=move || format!("proxy-status-banner {}", badge_state.with(|(cls, _, _)| *cls)),
            role="status",
            aria-live="polite",
        ) {
            div(class="proxy-status-head") {
                span(class="proxy-status-dot")
                span(class="proxy-status-title") { (badge_state.with(|(_, title, _)| *title)) }
            }
            p(class="proxy-status-desc") { (badge_state.with(|(_, _, desc)| desc.clone())) }
        }
    }
}
