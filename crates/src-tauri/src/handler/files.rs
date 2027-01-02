use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use gilvave_core::{
    dto::command::{
        CommandArgs, CommandResponse, CommandResult, FileDownloadProgress, FilePickerKind,
        PickedFileMeta,
    },
    error::{ErrorCode, ErrorInfo},
    files::{MAX_FILE_SIZE_BYTES, is_same_http_origin},
    security::get_access_token,
};
use tauri::{
    Emitter, Manager, WebviewWindow,
    ipc::{InvokeResponseBody, IpcResponse},
};

use crate::DbState;

use super::read_token_sync;

const MAX_IPC_MEDIA_BYTES: u64 = 10 * 1024 * 1024;
const DOWNLOAD_PROGRESS_EVENT: &str = "file://download-progress";
const MAX_PICKED_TOKENS: usize = 64;

static ACTIVE_DOWNLOADS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
static PICKED_FILES: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();

fn picked_files() -> &'static Mutex<HashMap<String, PathBuf>> {
    PICKED_FILES.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(any(target_os = "windows", test))]
fn build_win32_filter(kind: FilePickerKind) -> Vec<u16> {
    let raw = match kind {
        FilePickerKind::Images => {
            "Изображения (*.png;*.jpg;*.jpeg;*.webp)\0*.png;*.jpg;*.jpeg;*.webp\0\0"
        }
        FilePickerKind::Media => {
            "Фото и видео\0*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp;*.avif;*.mp4;*.webm;*.mov;*.mkv;*.avi;*.m4v;*.ogv\0Все файлы (*.*)\0*.*\0\0"
        }
        FilePickerKind::Json => "Темы JSON (*.json)\0*.json\0\0",
        FilePickerKind::Any => "Все файлы (*.*)\0*.*\0\0",
    };
    raw.encode_utf16().collect()
}

#[cfg(any(target_os = "windows", test))]
fn parse_open_file_name_buffer(buf: &[u16]) -> Vec<PathBuf> {
    let mut parts = buf.split(|&unit| unit == 0);
    let Some(first) = parts.next() else {
        return Vec::new();
    };
    if first.is_empty() {
        return Vec::new();
    }
    let first_str = String::from_utf16_lossy(first);
    let mut files = Vec::new();
    for segment in parts {
        if segment.is_empty() {
            break;
        }
        files.push(PathBuf::from(&first_str).join(String::from_utf16_lossy(segment)));
    }
    if files.is_empty() {
        files.push(PathBuf::from(first_str));
    }
    files
}

fn read_bounded_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;

    let file = std::fs::File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("Failed to inspect file: {e}"))?;
    if !meta.is_file() {
        return Err("Selected path is not a regular file".to_string());
    }
    let declared_len = meta.len();
    if declared_len == 0 || declared_len > limit {
        return Err("File is empty or exceeds size limit".to_string());
    }
    let capacity = usize::try_from(declared_len).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed to read file: {e}"))?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err("File is empty or exceeds size limit".to_string());
    }
    Ok(bytes)
}

#[cfg(target_os = "windows")]
struct ComGuard {
    should_uninit: bool,
}

#[cfg(target_os = "windows")]
impl ComGuard {
    fn init_sta() -> Self {
        use windows_sys::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
        };
        // SAFETY: `CoInitializeEx` is called on the current blocking thread before invoking the
        // shell dialog, and `CoUninitialize` is only called on drop if this call returned S_OK/S_FALSE.
        #[expect(
            unsafe_code,
            reason = "Win32 GetOpenFileNameW requires COM STA initialization"
        )]
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        Self {
            should_uninit: hr == 0 || hr == 1,
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            use windows_sys::Win32::System::Com::CoUninitialize;
            // SAFETY: Paired with a successful `CoInitializeEx` on this exact thread.
            #[expect(unsafe_code, reason = "Release thread COM apartment on drop")]
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn open_native_file_dialog(
    owner_hwnd: isize,
    kind: FilePickerKind,
    multiple: bool,
) -> Vec<PathBuf> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let _com = ComGuard::init_sta();
    let mut file_buf = vec![0u16; 65_536];
    let filter = build_win32_filter(kind);
    let title: Vec<u16> = if multiple {
        "Выберите файлы\0".encode_utf16().collect()
    } else {
        "Выберите файл\0".encode_utf16().collect()
    };
    let mut flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if multiple {
        flags |= OFN_ALLOWMULTISELECT;
    }

    let mut ofn = OPENFILENAMEW {
        lStructSize: u32::try_from(std::mem::size_of::<OPENFILENAMEW>()).unwrap_or(0),
        hwndOwner: owner_hwnd as HWND,
        hInstance: std::ptr::null_mut(),
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: u32::try_from(file_buf.len()).unwrap_or(0),
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: std::ptr::null(),
        lpstrTitle: title.as_ptr(),
        Flags: flags,
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: std::ptr::null(),
        lCustData: 0,
        lpfnHook: None,
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };

    // SAFETY: All pointers in `ofn` reference live stack/heap buffers with valid null terminators
    // and matching lengths for the entire synchronous `GetOpenFileNameW` call.
    #[expect(
        unsafe_code,
        reason = "Invoke native Win32 file picker to bypass WebView2 UIPI block"
    )]
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok != 0 {
        parse_open_file_name_buffer(&file_buf)
    } else {
        Vec::new()
    }
}

fn take_picked_file_path(map: &mut HashMap<String, PathBuf>, token: &str) -> Option<PathBuf> {
    map.remove(token)
}

pub(super) async fn pick_files(
    window: &WebviewWindow,
    kind: FilePickerKind,
    multiple: bool,
    max_bytes: u64,
) -> CommandResult {
    #[cfg(target_os = "windows")]
    {
        let owner_hwnd = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
        let paths = tokio::task::spawn_blocking(move || {
            open_native_file_dialog(owner_hwnd, kind, multiple)
        })
        .await
        .unwrap_or_default();

        let effective_max = max_bytes.min(MAX_FILE_SIZE_BYTES);
        let mut entries = Vec::with_capacity(paths.len().min(MAX_PICKED_TOKENS));
        let mut new_tokens = Vec::with_capacity(paths.len().min(MAX_PICKED_TOKENS));

        for path in paths.into_iter().take(MAX_PICKED_TOKENS) {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let size = meta.len();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let token = if size > 0 && size <= effective_max {
                let tok = gilvave_core::ids::FileId::new().to_string();
                new_tokens.push((tok.clone(), path));
                Some(tok)
            } else {
                None
            };
            entries.push(PickedFileMeta { token, name, size });
        }

        if let Ok(mut map) = picked_files().lock() {
            map.clear();
            for (tok, path) in new_tokens {
                map.insert(tok, path);
            }
        }

        CommandResult::Ok(CommandResponse::PickFiles(entries))
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, kind, multiple, max_bytes);
        CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            "Native file picker is only enabled on Windows",
        ))
    }
}

pub(super) async fn read_picked_file(
    token: &str,
    max_bytes: u64,
) -> tauri::Result<InvokeResponseBody> {
    let path = picked_files()
        .lock()
        .ok()
        .and_then(|mut map| take_picked_file_path(&mut map, token));
    let Some(path) = path else {
        return CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            "File token is invalid or already consumed",
        ))
        .body();
    };
    let limit = max_bytes.min(MAX_FILE_SIZE_BYTES);
    let read_res = tokio::task::spawn_blocking(move || read_bounded_file(&path, limit)).await;
    match read_res {
        Ok(Ok(bytes)) => Ok(InvokeResponseBody::Raw(bytes)),
        Ok(Err(msg)) => {
            CommandResult::Error(ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, msg))
                .body()
        }
        Err(join_err) => CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            format!("File read task failed: {join_err}"),
        ))
        .body(),
    }
}

fn active_downloads() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    ACTIVE_DOWNLOADS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct ActiveDownloadGuard {
    file_id: String,
    cancel: Arc<AtomicBool>,
}

impl ActiveDownloadGuard {
    fn register(file_id: &str) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = active_downloads().lock() {
            map.insert(file_id.to_owned(), Arc::clone(&cancel));
        }
        Self {
            file_id: file_id.to_owned(),
            cancel,
        }
    }
}

impl Drop for ActiveDownloadGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = active_downloads().lock()
            && map
                .get(&self.file_id)
                .is_some_and(|existing| Arc::ptr_eq(existing, &self.cancel))
        {
            map.remove(&self.file_id);
        }
    }
}

pub(super) async fn handle_file_command(
    command: CommandArgs,
    window: &WebviewWindow,
    db_arc: DbState,
    http_client: &reqwest::Client,
) -> CommandResult {
    match command {
        CommandArgs::SaveCachedFile {
            file_id,
            filename,
            download_url,
        } => {
            let safe_fid = match sanitize_file_id(&file_id) {
                Ok(id) => id,
                Err(msg) => {
                    return CommandResult::Error(ErrorInfo::from_code(
                        ErrorCode::CommandExecutionFailed,
                        msg,
                    ));
                }
            };
            let media_dir = get_media_cache_dir(window);
            let name = infer_effective_filename(&filename, download_url.as_deref());
            let file_path = get_cache_file_path(&media_dir, &safe_fid, &name);
            let token = tokio::task::spawn_blocking(move || {
                read_token_sync(&db_arc, "access_token", get_access_token)
            })
            .await
            .unwrap_or_default();

            if let Err(e) = ensure_file_downloaded(
                http_client,
                &file_path,
                &safe_fid,
                download_url,
                &token,
                false,
                None,
                None,
            )
            .await
            {
                tracing::warn!(?e, "Failed caching file");
            }
            CommandResult::Ok(CommandResponse::SaveCachedFile)
        }
        CommandArgs::OpenFile {
            file_id,
            filename,
            download_url,
        } => {
            let safe_fid = match sanitize_file_id(&file_id) {
                Ok(id) => id,
                Err(msg) => {
                    return CommandResult::Error(ErrorInfo::from_code(
                        ErrorCode::CommandExecutionFailed,
                        msg,
                    ));
                }
            };
            let safe_name = match sanitize_single_filename(&filename) {
                Some(name) => name,
                None => {
                    return CommandResult::Error(ErrorInfo::from_code(
                        ErrorCode::CommandExecutionFailed,
                        "Invalid filename rejected".to_string(),
                    ));
                }
            };

            #[cfg(not(target_os = "android"))]
            let primary_dir = get_desktop_downloads_dir(window);
            #[cfg(target_os = "android")]
            let primary_dir = get_android_downloads_dir();

            let file_path = primary_dir.join(&safe_name);
            let media_dir = get_media_cache_dir(window);
            let cached_path = get_cache_file_path(&media_dir, &safe_fid, &safe_name);

            let fp_c = file_path.clone();
            let cp_c = cached_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if !fp_c.is_file() && cp_c.is_file() {
                    if let Some(parent) = fp_c.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::copy(&cp_c, &fp_c);
                }
            })
            .await;

            let token = tokio::task::spawn_blocking(move || {
                read_token_sync(&db_arc, "access_token", get_access_token)
            })
            .await
            .unwrap_or_default();

            let download_guard = ActiveDownloadGuard::register(&safe_fid);
            if let Err(e) = ensure_file_downloaded(
                http_client,
                &file_path,
                &safe_fid,
                download_url,
                &token,
                true,
                Some(window),
                Some(&download_guard.cancel),
            )
            .await
            {
                return CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("Failed to open file: {e}"),
                ));
            }
            drop(download_guard);

            #[cfg(target_os = "windows")]
            write_mark_of_the_web(&file_path);

            cache_download(file_path.clone(), cached_path).await;

            use tauri_plugin_opener::OpenerExt;
            let opener = window.app_handle().opener();
            if is_safe_open_extension(&file_path) {
                let path_str = file_path.display().to_string();
                if let Err(err) = opener.open_path(&path_str, None::<&str>) {
                    return CommandResult::Error(ErrorInfo::from_code(
                        ErrorCode::CommandExecutionFailed,
                        format!("Failed to open file: {err}"),
                    ));
                }
            } else if opener.reveal_item_in_dir(&file_path).is_err() {
                let dir_str = primary_dir.display().to_string();
                let _ = opener.open_path(&dir_str, None::<&str>);
            }
            CommandResult::Ok(CommandResponse::OpenFile)
        }
        CommandArgs::SaveFileToDownloads {
            file_id,
            filename,
            download_url,
        } => {
            let safe_fid = match sanitize_file_id(&file_id) {
                Ok(id) => id,
                Err(msg) => {
                    return CommandResult::Error(ErrorInfo::from_code(
                        ErrorCode::CommandExecutionFailed,
                        msg,
                    ));
                }
            };
            let safe_name = match sanitize_single_filename(&filename) {
                Some(name) => name,
                None => {
                    return CommandResult::Error(ErrorInfo::from_code(
                        ErrorCode::CommandExecutionFailed,
                        "Invalid filename rejected".to_string(),
                    ));
                }
            };

            #[cfg(not(target_os = "android"))]
            let target_dir = get_desktop_downloads_dir(window);
            #[cfg(target_os = "android")]
            let target_dir = get_android_downloads_dir();

            let file_path = target_dir.join(&safe_name);
            let media_dir = get_media_cache_dir(window);
            let cached_path = get_cache_file_path(&media_dir, &safe_fid, &safe_name);

            let fp_c = file_path.clone();
            let cp_c = cached_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if !fp_c.is_file() && cp_c.is_file() {
                    if let Some(parent) = fp_c.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::copy(&cp_c, &fp_c);
                }
            })
            .await;

            let token = tokio::task::spawn_blocking(move || {
                read_token_sync(&db_arc, "access_token", get_access_token)
            })
            .await
            .unwrap_or_default();

            let download_guard = ActiveDownloadGuard::register(&safe_fid);
            if let Err(e) = ensure_file_downloaded(
                http_client,
                &file_path,
                &safe_fid,
                download_url,
                &token,
                true,
                Some(window),
                Some(&download_guard.cancel),
            )
            .await
            {
                return CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("Failed to save file to Downloads: {e}"),
                ));
            }
            drop(download_guard);

            #[cfg(target_os = "windows")]
            write_mark_of_the_web(&file_path);

            cache_download(file_path.clone(), cached_path).await;

            CommandResult::Ok(CommandResponse::SaveFileToDownloads(
                file_path.display().to_string(),
            ))
        }
        CommandArgs::CancelFileDownload { file_id } => {
            if let Ok(safe_fid) = sanitize_file_id(&file_id)
                && let Ok(map) = active_downloads().lock()
                && let Some(flag) = map.get(&safe_fid)
            {
                flag.store(true, Ordering::Relaxed);
            }
            CommandResult::Ok(CommandResponse::CancelFileDownload)
        }
        _ => CommandResult::Error(ErrorInfo::from_code(
            ErrorCode::CommandExecutionFailed,
            "Unsupported file command",
        )),
    }
}

pub(super) async fn get_cached_media(
    window: &WebviewWindow,
    db_arc: DbState,
    http_client: &reqwest::Client,
    file_id: &str,
    filename: &str,
    download_url: Option<String>,
) -> tauri::Result<InvokeResponseBody> {
    let safe_fid = match sanitize_file_id(file_id) {
        Ok(id) => id,
        Err(msg) => {
            return CommandResult::Error(ErrorInfo::from_code(
                ErrorCode::CommandExecutionFailed,
                msg,
            ))
            .body();
        }
    };
    let effective_filename = infer_effective_filename(filename, download_url.as_deref());
    let media_dir = get_media_cache_dir(window);
    let file_path = get_cache_file_path(&media_dir, &safe_fid, &effective_filename);

    let fp_clone = file_path.clone();
    let md_clone = media_dir.clone();
    let fid_clone = safe_fid.clone();
    let seeded = tokio::task::spawn_blocking(move || {
        seed_cache_from_downloads_or_media(&fp_clone, &md_clone, &fid_clone)
    })
    .await
    .unwrap_or(false);

    if !seeded {
        let token = tokio::task::spawn_blocking(move || {
            read_token_sync(&db_arc, "access_token", get_access_token)
        })
        .await
        .unwrap_or_default();
        let _ = ensure_file_downloaded(
            http_client,
            &file_path,
            &safe_fid,
            download_url,
            &token,
            false,
            None,
            None,
        )
        .await;
    }

    let data =
        tokio::task::spawn_blocking(move || read_cached_media(&file_path, &effective_filename))
            .await
            .unwrap_or_default();
    #[cfg(target_os = "windows")]
    return Ok(InvokeResponseBody::Raw(data.unwrap_or_default()));
    #[cfg(not(target_os = "windows"))]
    CommandResult::Ok(CommandResponse::GetCachedMedia(data)).body()
}

fn sanitize_file_id(file_id: &str) -> Result<String, String> {
    let trimmed = file_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("Invalid file_id rejected".to_string());
    }
    Ok(trimmed.to_string())
}

fn is_safe_open_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "pdf"
            | "txt"
            | "md"
            | "csv"
            | "json"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "ico"
            | "avif"
            | "mp4"
            | "webm"
            | "mov"
            | "mkv"
            | "avi"
            | "ogg"
            | "ogv"
            | "mp3"
            | "wav"
            | "flac"
            | "m4a"
            | "aac"
            | "opus"
            | "docx"
            | "xlsx"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
    )
}

#[cfg(target_os = "windows")]
fn write_mark_of_the_web(path: &Path) {
    let mut ads = path.as_os_str().to_os_string();
    ads.push(":Zone.Identifier");
    let _ = std::fs::write(ads, b"[ZoneTransfer]\r\nZoneId=3\r\n");
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn sanitize_single_filename(raw: &str) -> Option<String> {
    if raw.contains('/') || raw.contains('\\') || raw.contains(':') {
        return None;
    }
    let file_part = Path::new(raw.trim()).file_name()?.to_str()?;
    let clean: String = file_part
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '<' | '>'
                        | ':'
                        | '"'
                        | '/'
                        | '\\'
                        | '|'
                        | '?'
                        | '*'
                        | '&'
                        | '%'
                        | '^'
                        | '!'
                        | ';'
                        | '`'
                        | '$'
                )
        })
        .collect();
    let trimmed = clean
        .trim()
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.chars().count() > 200
        || is_windows_reserved_name(trimmed)
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn infer_effective_filename(filename: &str, download_url: Option<&str>) -> String {
    if !filename.is_empty() && filename.contains('.') {
        filename.to_string()
    } else if let Some(d_url) = download_url
        && let Some(last_seg) = d_url.split(['/', '?', '#']).rfind(|s| !s.is_empty())
        && last_seg.contains('.')
    {
        last_seg.to_string()
    } else {
        filename.to_string()
    }
}

fn seed_cache_from_downloads_or_media(
    file_path: &Path,
    media_dir: &Path,
    safe_file_id: &str,
) -> bool {
    let has_non_empty =
        |p: &Path| p.is_file() && std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false);

    if has_non_empty(file_path) {
        return true;
    }
    if std::fs::create_dir_all(media_dir).is_err() {
        return false;
    }

    if let Ok(entries) = std::fs::read_dir(media_dir) {
        let prefix = format!("{safe_file_id}_");
        for entry in entries.flatten() {
            let path = entry.path();
            if has_non_empty(&path)
                && let Some(name_os) = path.file_name().and_then(|n| n.to_str())
                && (name_os == safe_file_id || name_os.starts_with(&prefix))
            {
                let _ = std::fs::copy(&path, file_path);
                return has_non_empty(file_path);
            }
        }
    }

    false
}

#[cfg(target_os = "windows")]
type CachedMedia = Vec<u8>;
#[cfg(not(target_os = "windows"))]
type CachedMedia = String;

fn read_cached_media(file_path: &Path, filename: &str) -> Option<CachedMedia> {
    let file = std::fs::File::open(file_path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = filename;
        read_media_bytes(file, meta.len())
    }
    #[cfg(not(target_os = "windows"))]
    encode_media(file, meta.len(), filename)
}

// WebView2 delivers raw IPC responses as ArrayBuffers. A data URL would inflate
// each file and keep the high-water mark of those copies in WebAssembly memory.
#[cfg(any(target_os = "windows", test))]
fn read_media_bytes(mut input: impl std::io::Read, len: u64) -> Option<Vec<u8>> {
    if !(1..=MAX_IPC_MEDIA_BYTES).contains(&len) {
        return None;
    }
    let mut data = vec![0; usize::try_from(len).ok()?];
    input.read_exact(&mut data).ok()?;
    (input.read(&mut [0]).ok()? == 0).then_some(data)
}

#[cfg(any(not(target_os = "windows"), test))]
fn encode_media(
    mut input: impl std::io::Read,
    len: u64,
    effective_filename: &str,
) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, write::EncoderWriter};
    use std::io::{Read, Write};

    if !(1..=MAX_IPC_MEDIA_BYTES).contains(&len) {
        return None;
    }

    // File signatures through RIFF/WEBP fit in the first twelve bytes.
    let size = usize::try_from(len).ok()?;
    let mut header = [0; 12];
    let prefix = header.get_mut(..size.min(12))?;
    input.read_exact(prefix).ok()?;
    let (_, detected_mime) = gilvave_core::files::detect_file_type(effective_filename, prefix);
    let mime = if detected_mime != "application/octet-stream" {
        detected_mime
    } else {
        let ext =
            gilvave_core::files::get_file_extension(effective_filename, "").to_ascii_lowercase();
        match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" | "jfif" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "mp4" | "m4v" => "video/mp4",
            "webm" => "video/webm",
            "mov" | "qt" => "video/quicktime",
            "ogg" | "ogv" => "video/ogg",
            _ => "application/octet-stream",
        }
    };

    let capacity = "data:;base64,".len() + mime.len() + base64::encoded_len(size, true)?;
    let mut output = Vec::with_capacity(capacity);
    write!(output, "data:{mime};base64,").ok()?;
    let mut encoder = EncoderWriter::new(output, &STANDARD);
    // Reject a file that grew or was truncated after the metadata check.
    let mut bytes = (&*prefix).chain(input).take(len + 1);
    if std::io::copy(&mut bytes, &mut encoder).ok()? != len {
        return None;
    }
    String::from_utf8(encoder.finish().ok()?).ok()
}

pub(crate) fn is_redirect_target_allowed(url: &str, base_http_url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return false;
    }
    is_same_http_origin(url, base_http_url) || !is_forbidden_local_or_private_host(url)
}

fn is_forbidden_local_or_private_host(url: &str) -> bool {
    let Some((_, host, _)) = gilvave_core::files::parse_http_origin(url) else {
        return true;
    };
    let bare = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&host)
        .to_ascii_lowercase();
    if bare == "localhost"
        || bare.ends_with(".localhost")
        || bare.ends_with(".internal")
        || bare.ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.octets()[0] == 0
            }
            std::net::IpAddr::V6(v6) => {
                if let Some(mapped) = v6.to_ipv4_mapped() {
                    mapped.is_loopback()
                        || mapped.is_private()
                        || mapped.is_link_local()
                        || mapped.is_unspecified()
                        || mapped.octets()[0] == 0
                } else {
                    let s = v6.segments();
                    v6.is_loopback()
                        || v6.is_unspecified()
                        || (s[0] & 0xfe00) == 0xfc00
                        || (s[0] & 0xffc0) == 0xfe80
                }
            }
        };
    }
    false
}

async fn cache_download(source: PathBuf, destination: PathBuf) {
    let _ = tokio::task::spawn_blocking(move || {
        if !destination.is_file()
            && source.is_file()
            && let Some(parent) = destination.parent()
            && std::fs::create_dir_all(parent).is_ok()
        {
            let _ = std::fs::copy(source, destination);
        }
    })
    .await;
}

fn get_media_cache_dir(window: &WebviewWindow) -> PathBuf {
    let app_dir = window
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("Gilvave"));
    app_dir.join("media_cache")
}

fn get_cache_file_path(media_dir: &Path, safe_file_id: &str, filename: &str) -> PathBuf {
    let safe_name: String = filename
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if safe_name.is_empty() || safe_name == "." || safe_name == ".." {
        media_dir.join(safe_file_id)
    } else {
        media_dir.join(format!("{safe_file_id}_{safe_name}"))
    }
}

#[cfg(not(target_os = "android"))]
fn get_desktop_downloads_dir(window: &WebviewWindow) -> PathBuf {
    if let Ok(dl) = window.path().download_dir() {
        return dl.join("Gilvave");
    }
    if let Ok(userprofile) = std::env::var("USERPROFILE") {
        return PathBuf::from(userprofile).join("Downloads").join("Gilvave");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads").join("Gilvave");
    }
    std::env::temp_dir().join("Gilvave").join("Downloads")
}

#[cfg(target_os = "android")]
fn get_android_downloads_dir() -> PathBuf {
    let p_downloads = PathBuf::from("/sdcard/Downloads/Gilvave");
    let p_download = PathBuf::from("/sdcard/Download/Gilvave");
    let p_storage = PathBuf::from("/storage/emulated/0/Download/Gilvave");

    if p_downloads.exists() || Path::new("/sdcard/Downloads").exists() {
        p_downloads
    } else if p_download.exists() || Path::new("/sdcard/Download").exists() {
        p_download
    } else if Path::new("/storage/emulated/0/Download").exists() {
        p_storage
    } else {
        p_downloads
    }
}

#[allow(clippy::too_many_arguments)]
async fn ensure_file_downloaded(
    client: &reqwest::Client,
    target_path: &Path,
    safe_file_id: &str,
    download_url: Option<String>,
    token: &str,
    require_same_origin: bool,
    progress_window: Option<&WebviewWindow>,
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    let path_check = target_path.to_path_buf();
    let already_cached = tokio::task::spawn_blocking(move || {
        path_check.is_file()
            && std::fs::metadata(&path_check)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
    })
    .await
    .unwrap_or(false);
    if already_cached {
        return Ok(());
    }

    let canonical_url = if !safe_file_id.is_empty() {
        Some(format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            safe_file_id
        ))
    } else {
        None
    };

    let raw_url = download_url.unwrap_or_default();
    let url = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
        let same_origin = is_same_http_origin(&raw_url, gilvave_core::settings::BASE_HTTP_URL);
        if require_same_origin && !same_origin {
            match canonical_url.clone() {
                Some(c_url) => c_url,
                None => return Err("External download URL rejected".to_string()),
            }
        } else if !same_origin && is_forbidden_local_or_private_host(&raw_url) {
            return Err("Private or local download URL rejected".to_string());
        } else {
            raw_url
        }
    } else if let Some(fid) = raw_url.strip_prefix("file:") {
        let fid_clean = sanitize_file_id(fid)?;
        format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            fid_clean
        )
    } else if let Some(fid) = raw_url.strip_prefix("file_id:") {
        let fid_clean = sanitize_file_id(fid)?;
        format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            fid_clean
        )
    } else if raw_url.starts_with('/') && !raw_url.starts_with("//") {
        if raw_url.starts_with("/files/") && !raw_url.contains("..") && !raw_url.contains('\\') {
            format!("{}{}", gilvave_core::settings::BASE_HTTP_URL, raw_url)
        } else if let Some(c_url) = canonical_url.clone() {
            c_url
        } else {
            return Err("Invalid relative download URL".to_string());
        }
    } else if let Some(c_url) = canonical_url.clone() {
        c_url
    } else {
        return Err("Missing download URL".to_string());
    };

    let send_authenticated = |target_url: &str| {
        let mut req = client.get(target_url);
        if !token.is_empty()
            && is_same_http_origin(target_url, gilvave_core::settings::BASE_HTTP_URL)
        {
            req = req.header("Authorization", format!("Bearer {token}"));
        }
        req
    };

    let mut resp = None;
    if (url.starts_with("http://") || url.starts_with("https://"))
        && let Ok(r) = send_authenticated(&url).send().await
        && r.status().is_success()
    {
        resp = Some(r);
    }

    if resp.is_none()
        && let Some(ref c_url) = canonical_url
        && c_url != &url
        && let Ok(r) = send_authenticated(c_url).send().await
        && r.status().is_success()
    {
        resp = Some(r);
    }

    let resp = resp.ok_or_else(|| "Failed to download file".to_string())?;
    let total_bytes = resp.content_length();
    if let Some(cl) = total_bytes
        && cl > MAX_FILE_SIZE_BYTES
    {
        return Err("Remote file exceeds maximum allowed size".to_string());
    }

    if let Some(win) = progress_window {
        let _ = win.app_handle().emit(
            DOWNLOAD_PROGRESS_EVENT,
            FileDownloadProgress {
                file_id: safe_file_id.to_owned(),
                downloaded: 0,
                total: total_bytes,
            },
        );
    }

    let tmp_name = format!(
        ".tmp_{}_{}",
        safe_file_id,
        target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
    );
    let temp_path = target_path.with_file_name(tmp_name);
    let temp_for_create = temp_path.clone();
    let target_for_parent = target_path.to_path_buf();

    let std_file = tokio::task::spawn_blocking(move || -> Result<std::fs::File, String> {
        if let Some(parent) = target_for_parent.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create target directory: {e}"))?;
        }
        std::fs::File::create(&temp_for_create)
            .map_err(|e| format!("Failed to create temp file: {e}"))
    })
    .await
    .map_err(|e| format!("File creation task failed: {e}"))??;

    use tokio::io::AsyncWriteExt;
    let mut async_file = tokio::fs::File::from_std(std_file);
    let mut downloaded_bytes: u64 = 0;
    let mut last_emit = Instant::now();

    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            drop(async_file);
            let cleanup_tmp = temp_path.clone();
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&cleanup_tmp)).await;
            return Err("cancelled".to_string());
        }
        let chunk = chunk_res.map_err(|e| format!("Error streaming chunk: {e}"))?;
        downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);
        if downloaded_bytes > MAX_FILE_SIZE_BYTES {
            let cleanup_tmp = temp_path.clone();
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&cleanup_tmp)).await;
            return Err("Downloaded file exceeds maximum allowed size".to_string());
        }
        async_file
            .write_all(&chunk)
            .await
            .map_err(|e| format!("Error writing chunk to disk: {e}"))?;
        if let Some(win) = progress_window
            && last_emit.elapsed() >= Duration::from_millis(50)
        {
            last_emit = Instant::now();
            let _ = win.app_handle().emit(
                DOWNLOAD_PROGRESS_EVENT,
                FileDownloadProgress {
                    file_id: safe_file_id.to_owned(),
                    downloaded: downloaded_bytes,
                    total: total_bytes,
                },
            );
        }
    }
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        drop(async_file);
        let cleanup_tmp = temp_path.clone();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(&cleanup_tmp)).await;
        return Err("cancelled".to_string());
    }
    if let Some(win) = progress_window {
        let _ = win.app_handle().emit(
            DOWNLOAD_PROGRESS_EVENT,
            FileDownloadProgress {
                file_id: safe_file_id.to_owned(),
                downloaded: downloaded_bytes,
                total: total_bytes.or(Some(downloaded_bytes)),
            },
        );
    }
    async_file
        .flush()
        .await
        .map_err(|e| format!("Error flushing file: {e}"))?;
    drop(async_file);

    let temp_move = temp_path.clone();
    let final_target = target_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if std::fs::rename(&temp_move, &final_target).is_err() {
            let _ = std::fs::copy(&temp_move, &final_target);
            let _ = std::fs::remove_file(&temp_move);
        }
    })
    .await
    .map_err(|e| format!("Finalize download task failed: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MAX_IPC_MEDIA_BYTES, encode_media, read_media_bytes};
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    #[test]
    fn cached_media_keeps_signature_mime_and_base64_padding_across_chunks() {
        for len in [12, 13, 14, 8_191, 8_192, 8_193, 128_001] {
            let mut data = vec![0xc9; len];
            data[..12].copy_from_slice(b"RIFF....WEBP");
            assert_eq!(
                read_media_bytes(data.as_slice(), len as u64).as_deref(),
                Some(data.as_slice())
            );
            let expected = format!("data:image/webp;base64,{}", STANDARD.encode(&data));
            assert_eq!(
                encode_media(data.as_slice(), len as u64, "thumb.png"),
                Some(expected),
                "size {len}"
            );
        }
        assert_eq!(
            encode_media(&b"x"[..], 1, "thumb.jpg").as_deref(),
            Some("data:image/jpeg;base64,eA==")
        );
    }

    #[test]
    fn cached_media_rejects_empty_oversized_or_changed_files() {
        let bytes = b"a small image file";
        for len in [0, 2, 14, 20, MAX_IPC_MEDIA_BYTES + 1, u64::MAX] {
            assert_eq!(read_media_bytes(bytes.as_slice(), len), None);
            assert_eq!(
                encode_media(bytes.as_slice(), len, "preview.png"),
                None,
                "declared length {len}"
            );
        }
    }

    #[test]
    fn safe_open_extension_blocks_executables_and_active_markup() {
        use super::is_safe_open_extension;
        use std::path::Path;

        for allowed in [
            "report.pdf",
            "photo.PNG",
            "video.mp4",
            "notes.txt",
            "sheet.xlsx",
            "doc.docx",
        ] {
            assert!(is_safe_open_extension(Path::new(allowed)), "{allowed}");
        }
        for blocked in [
            "setup.exe",
            "run.bat",
            "cmd.cmd",
            "evil.ps1",
            "x.js",
            "x.svg",
            "page.html",
            "link.lnk",
            "app.apk",
            "archive.zip",
            "legacy.doc",
            "legacy.xls",
            "legacy.ppt",
            "legacy.rtf",
            "macro.docm",
            "macro.xlsm",
            "noext",
        ] {
            assert!(!is_safe_open_extension(Path::new(blocked)), "{blocked}");
        }
    }

    #[test]
    fn sanitize_single_filename_strips_shell_chars_and_blocks_reserved() {
        use super::{is_safe_open_extension, sanitize_single_filename};
        use std::path::Path;

        assert_eq!(
            sanitize_single_filename("a&b%c^d!e;f`g$h.pdf").as_deref(),
            Some("abcdefgh.pdf")
        );
        let stripped = sanitize_single_filename("evil.exe. .");
        assert_eq!(stripped.as_deref(), Some("evil.exe"));
        assert!(!is_safe_open_extension(Path::new("evil.exe")));
        assert_eq!(sanitize_single_filename("CON"), None);
        assert_eq!(sanitize_single_filename("CON .pdf"), None);
        assert_eq!(sanitize_single_filename("nul.txt"), None);
        assert_eq!(sanitize_single_filename("COM1.pdf"), None);
        assert_eq!(sanitize_single_filename(".."), None);
        assert_eq!(sanitize_single_filename("..\\evil.exe"), None);
        assert_eq!(sanitize_single_filename("a/b.pdf"), None);
        assert_eq!(sanitize_single_filename("a\\b.pdf"), None);
        assert_eq!(
            sanitize_single_filename(&format!("{}.txt", "a".repeat(201))),
            None
        );
    }

    #[test]
    fn redirect_target_policy_blocks_ssrf_and_non_http_schemes() {
        use super::is_redirect_target_allowed;

        let prod = "https://api.gilvave.com";
        for blocked in [
            "http://127.0.0.1:8080/x",
            "http://[::ffff:127.0.0.1]/x",
            "http://169.254.169.254/latest/meta-data/",
            "http://0.0.0.0/x",
            "http://localhost:3131/x",
            "file:///etc/passwd",
        ] {
            assert!(!is_redirect_target_allowed(blocked, prod), "{blocked}");
        }
        assert!(is_redirect_target_allowed(
            "https://api.gilvave.com/files/1",
            prod
        ));
        assert!(is_redirect_target_allowed(
            "https://cdn.example.com/a.png",
            prod
        ));

        let dev = "https://127.0.0.1:3131";
        assert!(is_redirect_target_allowed(
            "https://127.0.0.1:3131/files/1",
            dev
        ));
        assert!(!is_redirect_target_allowed(
            "http://127.0.0.1:8080/secret",
            dev
        ));
    }

    #[test]
    fn win32_filter_is_double_null_terminated_pairs() {
        use super::build_win32_filter;
        use gilvave_core::dto::command::FilePickerKind;

        for kind in [
            FilePickerKind::Images,
            FilePickerKind::Media,
            FilePickerKind::Json,
            FilePickerKind::Any,
        ] {
            let filter = build_win32_filter(kind);
            assert!(
                filter.ends_with(&[0, 0]),
                "{kind:?} must end with double NUL"
            );
            let trimmed = &filter[..filter.len() - 2];
            let segments: Vec<&[u16]> = trimmed.split(|&u| u == 0).collect();
            assert!(!segments.is_empty());
            assert_eq!(
                segments.len() % 2,
                0,
                "{kind:?} must contain label/pattern pairs"
            );
            assert!(segments.iter().all(|s| !s.is_empty()));
        }
    }

    #[test]
    fn parse_open_file_name_buffer_handles_single_multi_and_root() {
        use super::parse_open_file_name_buffer;
        use std::path::PathBuf;

        let empty: Vec<u16> = vec![0, 0];
        assert!(parse_open_file_name_buffer(&empty).is_empty());

        let single: Vec<u16> = "C:\\Users\\demo\\avatar.png\0\0".encode_utf16().collect();
        assert_eq!(
            parse_open_file_name_buffer(&single),
            vec![PathBuf::from("C:\\Users\\demo\\avatar.png")]
        );

        let multi: Vec<u16> = "C:\\Users\\demo\0a.png\0b.jpg\0\0".encode_utf16().collect();
        assert_eq!(
            parse_open_file_name_buffer(&multi),
            vec![
                PathBuf::from("C:\\Users\\demo\\a.png"),
                PathBuf::from("C:\\Users\\demo\\b.jpg"),
            ]
        );

        let root_multi: Vec<u16> = "C:\\\0a.png\0b.jpg\0\0".encode_utf16().collect();
        assert_eq!(
            parse_open_file_name_buffer(&root_multi),
            vec![PathBuf::from("C:\\a.png"), PathBuf::from("C:\\b.jpg")]
        );
    }

    #[test]
    fn read_bounded_file_and_one_time_token_consumption() {
        use super::{read_bounded_file, take_picked_file_path};
        use std::collections::HashMap;

        let tmp = std::env::temp_dir().join(format!(
            "gilvave_picked_test_{}.bin",
            gilvave_core::ids::FileId::new()
        ));
        assert!(std::fs::write(&tmp, b"hello").is_ok());

        assert_eq!(read_bounded_file(&tmp, 5).ok(), Some(b"hello".to_vec()));
        assert!(read_bounded_file(&tmp, 4).is_err());

        let mut map = HashMap::new();
        map.insert("tok-1".to_string(), tmp.clone());
        assert_eq!(take_picked_file_path(&mut map, "tok-1"), Some(tmp.clone()));
        assert_eq!(take_picked_file_path(&mut map, "tok-1"), None);

        let _ = std::fs::remove_file(&tmp);
    }
}
