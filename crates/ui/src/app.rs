use sycamore::{futures::spawn_local_scoped, prelude::*};
use wasm_bindgen::{JsCast, closure::Closure};

use crate::{
    components::{
        common::{ActiveScreen, ConnectivityContext, NetworkStatus, ScreenWrapper},
        layout::header::AppHeader,
        pages::home_panel::HomePanel,
        templates::auth_form::AuthForm,
        ui::{
            AppContextMenu, ContextMenuContext, NetworkStatusBadge,
            context_menu::handle_global_context_menu,
        },
    },
    http::api::Api,
    utils::is_tauri,
};

#[component]
pub fn App() -> View {
    let screen_wrapper = ScreenWrapper(create_signal(ActiveScreen::Loading));
    provide_context(screen_wrapper);
    let initial_profile = create_signal(None);

    let is_initially_online = web_sys::window()
        .map(|w| w.navigator().on_line())
        .unwrap_or(true);
    let initial_status = if is_initially_online {
        NetworkStatus::Online
    } else {
        NetworkStatus::Offline
    };
    let connectivity = ConnectivityContext {
        status: create_signal(initial_status),
        proxy_mode: create_signal(gilvave_core::proxy::ProxyMode::System),
        proxy_status: create_signal(gilvave_core::proxy::ProxyStatus::Inactive),
    };
    provide_context(connectivity);

    if is_tauri() {
        let proxy_status_sig = connectivity.proxy_status;
        wasm_bindgen_futures::spawn_local(async move {
            use futures_util::StreamExt;
            if let Ok(mut stream) =
                tauri_sys::event::listen::<gilvave_core::proxy::ProxyStatus>("proxy://status").await
            {
                while let Some(ev) = stream.next().await {
                    proxy_status_sig.set(ev.payload);
                }
            }
        });
    }

    let context_menu_ctx = ContextMenuContext::new();
    provide_context(context_menu_ctx);

    let on_global_context_menu = move |event: web_sys::MouseEvent| {
        if event.default_prevented() {
            return;
        }
        handle_global_context_menu(&event, &context_menu_ctx, None, None, None, None);
    };

    // Listen to network online/offline events on window
    if let Some(window) = web_sys::window() {
        let status_offline = connectivity.status;
        let on_offline = Closure::<dyn Fn()>::new(move || {
            status_offline.set(NetworkStatus::Offline);
        });
        let _ =
            window.add_event_listener_with_callback("offline", on_offline.as_ref().unchecked_ref());
        on_offline.forget();

        let status_online = connectivity.status;
        let on_online = Closure::<dyn Fn()>::new(move || {
            status_online.set(NetworkStatus::Reconnecting);
        });
        let _ =
            window.add_event_listener_with_callback("online", on_online.as_ref().unchecked_ref());
        on_online.forget();
    }

    // Subscribe to WebSocket gateway connectivity events
    let mut gateway_rx = crate::gateway::handler::subscribe_connection_events();
    spawn_local_scoped(async move {
        use crate::gateway::handler::ConnectionEvent;
        use futures_util::StreamExt;
        while let Some(event) = gateway_rx.next().await {
            match event {
                ConnectionEvent::Connected => {
                    if connectivity.status.get() != NetworkStatus::Online {
                        connectivity.status.set(NetworkStatus::Connected);
                        gloo_timers::future::sleep(core::time::Duration::from_millis(1800)).await;
                        if connectivity.status.get() == NetworkStatus::Connected {
                            connectivity.status.set(NetworkStatus::Online);
                        }
                    }
                }
                ConnectionEvent::Disconnected => {
                    let is_browser_online = web_sys::window()
                        .map(|w| w.navigator().on_line())
                        .unwrap_or(true);
                    if is_browser_online {
                        connectivity.status.set(NetworkStatus::Reconnecting);
                    } else {
                        connectivity.status.set(NetworkStatus::Offline);
                    }
                }
            }
        }
    });

    // Block all keyboard shortcuts used to debug or inspect the app (F12, Ctrl+Shift+I/J/C/K/E, Ctrl+U)
    if let Some(window) = web_sys::window() {
        let on_debug_key =
            Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
                let key = e.key();
                let is_ctrl = e.ctrl_key() || e.meta_key();
                let is_shift = e.shift_key();

                let is_debug_shortcut = key == "F12"
                    || (is_ctrl
                        && is_shift
                        && matches!(
                            key.as_str(),
                            "I" | "i" | "J" | "j" | "C" | "c" | "K" | "k" | "E" | "e"
                        ))
                    || (is_ctrl && !is_shift && !e.alt_key() && key.eq_ignore_ascii_case("U"));

                if is_debug_shortcut {
                    e.prevent_default();
                    e.stop_propagation();
                }
            });
        let _ = window.add_event_listener_with_callback_and_bool(
            "keydown",
            on_debug_key.as_ref().unchecked_ref(),
            true,
        );
        on_debug_key.forget();
    }

    // Pause background aurora animations when window/tab is hidden (0% GPU)
    // and immediately trigger network check upon returning to the app on mobile
    if let Some(window) = web_sys::window()
        && let Some(doc) = window.document()
    {
        let doc_clone = doc.clone();
        let connectivity_vis = connectivity;
        let on_visibility = Closure::<dyn Fn()>::new(move || {
            if let Some(root) = doc_clone.document_element() {
                if doc_clone.hidden() {
                    let _ = root.set_attribute("data-window-hidden", "true");
                } else {
                    let _ = root.remove_attribute("data-window-hidden");
                    if connectivity_vis.status.get() == NetworkStatus::Offline {
                        let is_browser_online = web_sys::window()
                            .map(|w| w.navigator().on_line())
                            .unwrap_or(true);
                        if is_browser_online {
                            connectivity_vis.status.set(NetworkStatus::Reconnecting);
                        }
                    }
                }
            }
        });
        let _ = doc.add_event_listener_with_callback(
            "visibilitychange",
            on_visibility.as_ref().unchecked_ref(),
        );
        on_visibility.forget();
    }

    spawn_local_scoped(async move {
        // Notify Service Worker about configured API origin for /files/* scoping
        if let Some(window) = web_sys::window() {
            let nav = window.navigator();
            if let Ok(sw_container) = js_sys::Reflect::get(&nav, &"serviceWorker".into())
                && !sw_container.is_undefined()
                && !sw_container.is_null()
                && let Ok(controller) = js_sys::Reflect::get(&sw_container, &"controller".into())
                && !controller.is_undefined()
                && !controller.is_null()
                && let Ok(post_msg) = js_sys::Reflect::get(&controller, &"postMessage".into())
                && let Some(func) = post_msg.dyn_ref::<js_sys::Function>()
            {
                let msg = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&msg, &"type".into(), &"SET_API_ORIGIN".into());
                let _ = js_sys::Reflect::set(
                    &msg,
                    &"origin".into(),
                    &gilvave_core::settings::BASE_HTTP_URL.into(),
                );
                let _ = func.call1(&controller, &msg);
            }
        }

        // Check saved proxy settings and auth tokens before the first network request
        if is_tauri() {
            if let gilvave_core::dto::command::CommandResult::Ok(
                gilvave_core::dto::command::CommandResponse::ProxySettings(view),
            ) = crate::utils::invoke_command(
                gilvave_core::dto::command::CommandArgs::GetProxySettings.to_json(),
            )
            .await
            {
                crate::voice::VoiceManager::set_proxy_policy(&view.mode);
                if crate::utils::android_proxy_bridge_present() {
                    let applied = match (&view.mode, view.bridge_port) {
                        (gilvave_core::proxy::ProxyMode::Manual(_), Some(port)) => {
                            crate::utils::android_proxy_apply(port)
                        }
                        (gilvave_core::proxy::ProxyMode::Direct, _) => {
                            crate::utils::android_proxy_direct()
                        }
                        _ => crate::utils::android_proxy_clear(),
                    };
                    if !applied {
                        let detail = crate::utils::android_proxy_last_error()
                            .unwrap_or_else(|| "unknown WebView ProxyController error".to_string());
                        web_sys::console::warn_1(
                            &format!("[APP] Android WebView proxy apply failed: {detail}").into(),
                        );
                    }
                }
                connectivity.proxy_mode.set(view.mode);
            }
            if let gilvave_core::dto::command::CommandResult::Ok(
                gilvave_core::dto::command::CommandResponse::ProxyStatus(st),
            ) = crate::utils::invoke_command(
                gilvave_core::dto::command::CommandArgs::GetProxyStatus.to_json(),
            )
            .await
            {
                connectivity.proxy_status.set(st);
            }

            let token = Api::fetch_access_token().await;
            if token.is_empty() {
                screen_wrapper.set(ActiveScreen::Login);
                return;
            }
        }

        match Api::get_profile().await {
            Ok(user) => {
                initial_profile.set(Some(user));
                screen_wrapper.set(ActiveScreen::Home);
            }
            Err(e) => {
                web_sys::console::warn_1(&format!("[APP] Session check failed: {:?}", e).into());
                let is_network_failure = matches!(
                    e.known_code(),
                    Some(
                        gilvave_core::error::ErrorCode::NetworkError
                            | gilvave_core::error::ErrorCode::HttpRequestFailed
                    )
                );
                if is_tauri() && is_network_failure {
                    // Offline mode on Desktop/Mobile: saved token exists and network failed
                    connectivity.status.set(NetworkStatus::Offline);
                    screen_wrapper.set(ActiveScreen::Home);
                } else {
                    screen_wrapper.set(ActiveScreen::Login);
                }
            }
        }
    });

    view! {
        div(class="bg-aurora", aria-hidden="true") {
            div(class="aurora-orb aurora-cyan")
            div(class="aurora-orb aurora-violet")
            div(class="aurora-orb aurora-amber")
        }
        (if screen_wrapper.is_loading() {
            view! {
                div(class="app-startup-loader") {
                    div(class="spinner") {
                        div(class="spinner-ring")
                        div(class="spinner-ring")
                        div(class="spinner-ring")
                        div(class="spinner-core")
                    }
                }
            }
        } else {
            view! {}
        })
        main(on:contextmenu=on_global_context_menu) {
            AppHeader()
            AuthForm()
            HomePanel(initial_profile=initial_profile)
            AppContextMenu()
            NetworkStatusBadge()
        }
    }
}
