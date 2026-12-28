use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use gilvave_core::{
    dto::command::{CommandArgs, CommandResponse, CommandResult},
    error::{ErrorCode, ErrorInfo},
    files::{MAX_FILE_SIZE_BYTES, is_same_http_origin},
    security::get_access_token,
};
use tauri::{
    Manager, WebviewWindow,
    ipc::{InvokeResponseBody, IpcResponse},
};

use crate::DbState;

use super::read_token_sync;

const MAX_IPC_MEDIA_BYTES: u64 = 10 * 1024 * 1024;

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

            if let Err(e) =
                ensure_file_downloaded(http_client, &file_path, &safe_fid, download_url, &token)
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

            if let Err(e) =
                ensure_file_downloaded(http_client, &file_path, &safe_fid, download_url, &token)
                    .await
            {
                return CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("Failed to open file: {e}"),
                ));
            }

            cache_download(file_path.clone(), cached_path).await;

            use tauri_plugin_opener::OpenerExt;
            let path_str = file_path.display().to_string();
            let opened = window
                .app_handle()
                .opener()
                .open_path(&path_str, None::<&str>)
                .is_ok();
            if !opened {
                tracing::warn!("opener open_path failed, using system fallback");
                open_with_system_fallback(&path_str);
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

            if let Err(e) =
                ensure_file_downloaded(http_client, &file_path, &safe_fid, download_url, &token)
                    .await
            {
                return CommandResult::Error(ErrorInfo::from_code(
                    ErrorCode::CommandExecutionFailed,
                    format!("Failed to save file to Downloads: {e}"),
                ));
            }

            cache_download(file_path.clone(), cached_path).await;

            CommandResult::Ok(CommandResponse::SaveFileToDownloads(
                file_path.display().to_string(),
            ))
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
    let safe_eff = sanitize_single_filename(&effective_filename);
    let safe_raw = sanitize_single_filename(filename);
    let media_dir = get_media_cache_dir(window);
    let file_path = get_cache_file_path(&media_dir, &safe_fid, &effective_filename);

    #[cfg(not(target_os = "android"))]
    let primary_dir = get_desktop_downloads_dir(window);
    #[cfg(target_os = "android")]
    let primary_dir = get_android_downloads_dir();

    let fp_clone = file_path.clone();
    let md_clone = media_dir.clone();
    let fid_clone = safe_fid.clone();
    let seeded = tokio::task::spawn_blocking(move || {
        seed_cache_from_downloads_or_media(
            &fp_clone,
            &md_clone,
            &primary_dir,
            &fid_clone,
            safe_eff.as_deref(),
            safe_raw.as_deref(),
        )
    })
    .await
    .unwrap_or(false);

    if !seeded {
        let token = tokio::task::spawn_blocking(move || {
            read_token_sync(&db_arc, "access_token", get_access_token)
        })
        .await
        .unwrap_or_default();
        let _ =
            ensure_file_downloaded(http_client, &file_path, &safe_fid, download_url, &token).await;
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

fn sanitize_single_filename(raw: &str) -> Option<String> {
    if raw.contains('/') || raw.contains('\\') || raw.contains(':') {
        return None;
    }
    let file_part = Path::new(raw.trim()).file_name()?.to_str()?;
    let clean: String = file_part
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let trimmed = clean.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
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
    primary_dir: &Path,
    safe_file_id: &str,
    safe_eff_name: Option<&str>,
    safe_raw_name: Option<&str>,
) -> bool {
    let has_non_empty =
        |p: &Path| p.is_file() && std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false);

    if has_non_empty(file_path) {
        return true;
    }
    if std::fs::create_dir_all(media_dir).is_err() {
        return false;
    }

    if let Some(eff) = safe_eff_name {
        let dl_file = primary_dir.join(eff);
        if has_non_empty(&dl_file) {
            let _ = std::fs::copy(&dl_file, file_path);
            return has_non_empty(file_path);
        }
    }

    if let Some(raw) = safe_raw_name {
        let dl_fallback = primary_dir.join(raw);
        if has_non_empty(&dl_fallback) {
            let _ = std::fs::copy(&dl_fallback, file_path);
            return has_non_empty(file_path);
        }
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

fn open_with_system_fallback(path_str: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", path_str])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path_str).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path_str).spawn();
    }
    #[cfg(target_os = "android")]
    let _ = path_str;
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

async fn ensure_file_downloaded(
    client: &reqwest::Client,
    target_path: &Path,
    safe_file_id: &str,
    download_url: Option<String>,
    token: &str,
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

    let raw_url = download_url.unwrap_or_default();
    let url = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
        raw_url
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
        format!("{}{}", gilvave_core::settings::BASE_HTTP_URL, raw_url)
    } else if !safe_file_id.is_empty() {
        format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            safe_file_id
        )
    } else {
        return Err("Missing download URL".to_string());
    };

    let canonical_url = if !safe_file_id.is_empty() {
        Some(format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            safe_file_id
        ))
    } else {
        None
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
    if let Some(cl) = resp.content_length()
        && cl > MAX_FILE_SIZE_BYTES
    {
        return Err("Remote file exceeds maximum allowed size".to_string());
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

    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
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
}
