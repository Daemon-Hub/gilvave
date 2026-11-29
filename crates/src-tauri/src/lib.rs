#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::Manager;
use tauri_plugin_tracing::{Builder, LevelFilter, WebviewLayer};
use tracing_subscriber::{Registry, fmt, layer::SubscriberExt, util::SubscriberInitExt};

use crate::database::initialize_database;

mod database;
mod handler;

pub type DbState = Arc<Mutex<Option<rusqlite::Connection>>>;

pub struct SharedHttpClient(pub reqwest::Client);

#[cfg(target_os = "windows")]
static SCREEN_GUARD_ACTIVE: AtomicBool = AtomicBool::new(true);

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
                #[cfg(target_os = "windows")]
                SCREEN_GUARD_ACTIVE.store(false, Ordering::Relaxed);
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

fn build_http_client() -> Result<reqwest::Client, reqwest::Error> {
    let builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15));
    #[cfg(debug_assertions)]
    let builder = builder.danger_accept_invalid_certs(true);
    builder.build()
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn setup_windows_integration() {
    unsafe {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let id: Vec<u16> = "com.gilvave.client\0".encode_utf16().collect();
        let _ = SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }

    std::thread::spawn(|| {
        while SCREEN_GUARD_ACTIVE.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if !SCREEN_GUARD_ACTIVE.load(Ordering::Relaxed) {
                break;
            }
            unsafe {
                use windows_sys::Win32::Foundation::{BOOL, HWND, RECT};
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetWindowLongW, GetWindowRect,
                    GetWindowTextW, SW_HIDE, SetWindowLongW, ShowWindow, WS_EX_APPWINDOW,
                    WS_EX_TOOLWINDOW,
                };

                unsafe extern "system" fn enum_proc(hwnd: HWND, _lparam: isize) -> BOOL {
                    unsafe {
                        // Restrict strictly to WebView2/Chromium small floating share bars
                        let mut class_buf: [u16; 64] = [0; 64];
                        let class_len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), 64);
                        if class_len <= 0 {
                            return 1;
                        }
                        let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
                        if class_name != "Chrome_WidgetWin_1" {
                            return 1;
                        }

                        let mut rect = RECT {
                            left: 0,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        };
                        if GetWindowRect(hwnd, &mut rect) == 0 {
                            return 1;
                        }
                        let height = rect.bottom - rect.top;
                        let width = rect.right - rect.left;
                        if height <= 0 || height > 120 || width > 720 {
                            return 1;
                        }

                        let mut title: [u16; 256] = [0; 256];
                        let len = GetWindowTextW(hwnd, title.as_mut_ptr(), 256);
                        if len > 0 {
                            let text = String::from_utf16_lossy(&title[..len as usize]);
                            let lower = text.to_lowercase();
                            let is_share_bar = lower.contains("предоставляет доступ к")
                                || lower.contains("sharing your screen")
                                || lower.contains("is sharing a window")
                                || lower.contains("is sharing a tab");
                            if is_share_bar {
                                let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                                if (ex_style & WS_EX_APPWINDOW) != 0
                                    || (ex_style & WS_EX_TOOLWINDOW) == 0
                                {
                                    let new_style =
                                        (ex_style & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW;
                                    SetWindowLongW(hwnd, GWL_EXSTYLE, new_style as i32);
                                }
                                ShowWindow(hwnd, SW_HIDE);
                            }
                        }
                    }
                    1
                }
                EnumWindows(Some(enum_proc), 0);
            }
        }
    });
}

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
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<CloseToTrayState>();
                if state.0.load(std::sync::atomic::Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    #[cfg(target_os = "windows")]
                    SCREEN_GUARD_ACTIVE.store(false, Ordering::Relaxed);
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
            app_handle.manage::<DbState>(Arc::new(Mutex::new(db_conn)));
            app_handle.manage(CloseToTrayState::new(true));

            let http_client =
                build_http_client().map_err(|e| format!("Failed to construct HTTP client: {e}"))?;
            app_handle.manage(SharedHttpClient(http_client));

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                setup_tray(app)?;
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.maximize();
                }
            }

            #[cfg(target_os = "windows")]
            setup_windows_integration();

            Ok(())
        })
        .run(tauri::generate_context!());

    #[cfg(target_os = "windows")]
    SCREEN_GUARD_ACTIVE.store(false, Ordering::Relaxed);

    if let Err(err) = app_result {
        tracing::error!(?err, "ошибка при запуске приложения Tauri");
    }
}
