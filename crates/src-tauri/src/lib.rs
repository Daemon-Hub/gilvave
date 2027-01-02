use std::sync::{Arc, Mutex, RwLock};

use gilvave_core::proxy::ProxyMode;
use gilvave_media_native::NativeMediaEngine;
use tauri::Manager;
use tauri_plugin_tracing::{Builder, LevelFilter, WebviewLayer};
use tracing_subscriber::{Registry, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::database::initialize_database;

mod database;
mod handler;
mod proxy;

pub type DbState = Arc<Mutex<Option<rusqlite::Connection>>>;

pub struct SharedHttpClient(pub RwLock<reqwest::Client>);

impl SharedHttpClient {
    pub fn client(&self) -> reqwest::Client {
        match self.0.read() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn replace(&self, client: reqwest::Client) {
        match self.0.write() {
            Ok(mut guard) => *guard = client,
            Err(mut poisoned) => **poisoned.get_mut() = client,
        }
    }
}

pub use proxy::ProxyRuntimeState;

#[cfg(not(target_os = "android"))]
static EXTRA_CA_PEM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/extra_ca.pem"));

pub struct MediaEngineState(pub Arc<NativeMediaEngine>);

#[derive(Debug)]
pub struct CloseToTrayState(pub std::sync::atomic::AtomicBool);

impl CloseToTrayState {
    pub fn new(enabled: bool) -> Self {
        Self(std::sync::atomic::AtomicBool::new(enabled))
    }
}

impl Default for CloseToTrayState {
    fn default() -> Self {
        Self::new(true)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn setup_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open_item = MenuItem::with_id(app, "open", "Открыть Gilvave", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open_item, &quit_item])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Gilvave")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
            "quit" => {
                app.state::<MediaEngineState>().0.disconnect();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(window) = app.get_webview_window("main") {
                    if window.is_visible().unwrap_or(false) {
                        let _ = window.hide();
                    } else {
                        let _ = window.show();
                        let _ = window.unminimize();
                        let _ = window.set_focus();
                    }
                }
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;

    Ok(())
}

pub fn build_http_client(
    mode: &ProxyMode,
    bridge_port: Option<u16>,
) -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            if !handler::is_redirect_target_allowed(
                attempt.url().as_str(),
                gilvave_core::settings::BASE_HTTP_URL,
            ) {
                return attempt.error("redirect to forbidden host blocked");
            }
            attempt.follow()
        }));
    #[cfg(target_os = "android")]
    {
        match proxy::upstream::https::build_client_config(vec![b"http/1.1".to_vec()]) {
            Ok(tls_cfg) => {
                builder = builder.tls_backend_preconfigured(tls_cfg);
            }
            Err(err) => {
                tracing::warn!(
                    ?err,
                    "Failed building Android preconfigured TLS config for reqwest"
                );
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(debug_assertions)]
        {
            builder = builder.danger_accept_invalid_certs(true);
        }
        if !EXTRA_CA_PEM.is_empty()
            && let Ok(certs) = reqwest::Certificate::from_pem_bundle(EXTRA_CA_PEM)
        {
            for cert in certs {
                builder = builder.add_root_certificate(cert);
            }
        }
    }

    builder = match (mode, bridge_port) {
        (ProxyMode::System, _) => builder,
        (ProxyMode::Direct, _) => builder.no_proxy(),
        (ProxyMode::Manual(_), Some(port)) => {
            builder.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))?)
        }
        (ProxyMode::Manual(manual), None) => {
            if manual.strict {
                // Fail-closed proxy endpoint when bridge failed to bind.
                builder.proxy(reqwest::Proxy::all("http://127.0.0.1:1")?)
            } else {
                builder
            }
        }
    };

    builder.build()
}

#[cfg(target_os = "windows")]
fn configure_webview_memory(
    window: &tauri::WebviewWindow,
    target: gilvave_core::dto::command::WebviewMemoryTarget,
) {
    use gilvave_core::dto::command::WebviewMemoryTarget;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        ICoreWebView2_19,
    };
    use windows_core::Interface;

    let level = match target {
        WebviewMemoryTarget::Low => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        WebviewMemoryTarget::Normal => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    if let Err(err) = window.with_webview(move |view| {
        // SAFETY: Tauri runs this callback on the WebView2 UI thread. Both COM
        // interfaces stay on that thread and are released before it returns.
        #[expect(unsafe_code, reason = "WebView2 exposes the memory target through COM")]
        let result = unsafe {
            view.controller()
                .CoreWebView2()
                .and_then(|webview| webview.cast::<ICoreWebView2_19>())
                .and_then(|webview| webview.SetMemoryUsageTargetLevel(level))
        };
        if let Err(err) = result {
            tracing::debug!(?err, "WebView2 retained its default memory target");
        }
    }) {
        tracing::warn!(?err, "Could not configure the WebView2 memory target");
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn setup_windows_app_id() {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let id: Vec<u16> = "com.gilvave.client\0".encode_utf16().collect();
    // SAFETY: `id` is a valid null-terminated UTF-16 string that outlives this FFI call.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

// TODO(security): Before production release, replace `"csp": null` in
// `crates/src-tauri/tauri.conf.json` with a strict Content Security Policy restricting
// `connect-src` to API/WS/CDN/TURN so XSS cannot silently reconfigure proxy settings or
// exfiltrate traffic.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let tracing_builder = Builder::new()
        .with_max_level(LevelFilter::DEBUG)
        .with_target("hyper", LevelFilter::WARN);
    let filter = tracing_builder.build_filter();

    let app_result = tauri::Builder::default()
        .plugin(tracing_builder.build())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![handler::handle_command])
        .on_window_event(|window, event| {
            #[cfg(any(target_os = "android", target_os = "ios"))]
            let _ = (window, event);
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<CloseToTrayState>();
                if state.0.load(std::sync::atomic::Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    window.state::<MediaEngineState>().0.disconnect();
                }
            }
        })
        .setup(|app| {
            let app_handle = app.handle().clone();

            Registry::default()
                .with(fmt::layer())
                .with(WebviewLayer::new(app.handle().clone()))
                .with(filter)
                .init();

            let db_conn = match initialize_database(&app_handle) {
                Ok(conn) => Some(conn),
                Err(err) => {
                    tracing::error!(
                        ?err,
                        "SQLite cache initialization failed; continuing without offline cache"
                    );
                    None
                }
            };
            let db_state: DbState = Arc::new(Mutex::new(db_conn));
            app_handle.manage::<DbState>(Arc::clone(&db_state));
            app_handle.manage(CloseToTrayState::new(true));
            app_handle.manage(MediaEngineState(NativeMediaEngine::shared()));

            let config_dir = app_handle
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("Gilvave"));
            let data_dir = app_handle
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| config_dir.clone());
            let proxy_manager = proxy::ProxyManager::initialize(config_dir, data_dir, &db_state)?;
            proxy_manager.attach_app_handle(app_handle.clone());
            let (startup_mode, startup_port) = proxy_manager.startup_config();

            let http_client = build_http_client(&startup_mode, startup_port)
                .map_err(|e| format!("Failed to construct HTTP client: {e}"))?;
            app_handle.manage(SharedHttpClient(RwLock::new(http_client)));
            app_handle.manage(ProxyRuntimeState(proxy_manager));

            #[cfg_attr(target_os = "android", allow(unused_mut))]
            let mut win_builder = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("Gilvave")
            .inner_size(1280.0, 800.0)
            .devtools(true);

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                win_builder = win_builder.maximized(true).decorations(false);
            }

            #[cfg(target_os = "windows")]
            {
                let mut browser_args = String::from(
                    "--disable-features=msWebOOUI,msPdfOOUI --autoplay-policy=no-user-gesture-required",
                );
                #[cfg(debug_assertions)]
                {
                    browser_args.push_str(" --ignore-certificate-errors");
                }
                match (&startup_mode, startup_port) {
                    (ProxyMode::Direct, _) => {
                        browser_args.push_str(" --no-proxy-server");
                    }
                    (ProxyMode::Manual(_), Some(port)) => {
                        browser_args.push_str(&format!(
                            " --proxy-server=http://127.0.0.1:{port} --force-webrtc-ip-handling-policy=disable_non_proxied_udp"
                        ));
                    }
                    _ => {}
                }
                win_builder = win_builder.additional_browser_args(&browser_args);
            }

            #[cfg(all(
                not(target_os = "windows"),
                not(any(target_os = "android", target_os = "ios"))
            ))]
            {
                if let (ProxyMode::Manual(_), Some(port)) = (&startup_mode, startup_port)
                    && let Ok(proxy_url) = url::Url::parse(&format!("http://127.0.0.1:{port}"))
                {
                    win_builder = win_builder.proxy_url(proxy_url);
                }
            }

            win_builder.build()?;

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                setup_tray(app)?;
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.maximize();
                }
            }

            #[cfg(target_os = "windows")]
            setup_windows_app_id();

            Ok(())
        })
        .run(tauri::generate_context!());

    if let Err(err) = app_result {
        tracing::error!(?err, "ошибка при запуске приложения Tauri");
    }
}
