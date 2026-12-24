mod proxy_form;
mod proxy_status;
mod web_notice;

use gilvave_core::{
    dto::command::{CommandArgs, CommandResponse, CommandResult},
    proxy::ProxySettingsView,
};
use sycamore::{futures::spawn_local_scoped, prelude::*};

use self::{
    proxy_form::ProxyForm,
    proxy_status::ProxyStatusBanner,
    web_notice::{AndroidUnsupportedNotice, WebProxyNotice},
};
use crate::{
    components::common::ConnectivityContext,
    utils::{android_proxy_is_supported, invoke_command, is_tauri},
};

#[component]
pub fn NetworkTab() -> View {
    if !is_tauri() {
        return view! { WebProxyNotice() };
    }

    if android_proxy_is_supported() == Some(false) {
        return view! { AndroidUnsupportedNotice() };
    }

    let connectivity = use_context::<ConnectivityContext>();
    let loaded = create_signal(Option::<ProxySettingsView>::None);
    let load_error = create_signal(Option::<String>::None);

    spawn_local_scoped(async move {
        match invoke_command(CommandArgs::GetProxySettings.to_json()).await {
            CommandResult::Ok(CommandResponse::ProxySettings(view)) => {
                connectivity.proxy_mode.set(view.mode.clone());
                loaded.set(Some(view));
            }
            CommandResult::Error(err) => {
                load_error.set(Some(err.message().to_string()));
            }
            _ => {
                load_error.set(Some("Не удалось загрузить настройки прокси".to_string()));
            }
        }
    });

    view! {
        div(class="tab-pane network-settings-pane") {
            h3(class="tab-title") { "Сеть и прокси" }

            ProxyStatusBanner(
                mode=*connectivity.proxy_mode,
                status=*connectivity.proxy_status,
            )

            (if let Some(err) = load_error.get_clone() {
                view! {
                    div(class="proxy-inline-alert error", role="alert") { (err) }
                }
            } else if let Some(initial) = loaded.get_clone() {
                view! {
                    ProxyForm(initial=initial)
                }
            } else {
                view! {
                    div(class="proxy-loading-card") { "Загрузка параметров сети..." }
                }
            })
        }
    }
}
