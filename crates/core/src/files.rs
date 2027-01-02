use crate::{dto::files::FileType, ids::FileId};

/// Максимальный размер одного прикрепляемого файла: 100 МБ (104 857 600 байт)
pub const MAX_FILE_SIZE_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_FILE_SIZE_MB: u64 = 100;

/// Проверка допустимости размера файла
#[inline]
pub fn is_file_size_valid(bytes_len: u64) -> bool {
    bytes_len > 0 && bytes_len <= MAX_FILE_SIZE_BYTES
}

/// Определение типа и MIME файла
pub fn detect_file_type(name: &str, bytes: &[u8]) -> (FileType, &'static str) {
    if bytes.len() >= 4 {
        if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
            return (FileType::Image, "image/png");
        }
        if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return (FileType::Image, "image/jpeg");
        }
        if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            return (FileType::Image, "image/gif");
        }
        if bytes.starts_with(b"%PDF") {
            return (FileType::File, "application/pdf");
        }
        if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
            return (FileType::File, "application/zip");
        }
        if bytes.starts_with(b"Rar!") {
            return (FileType::File, "application/x-rar-compressed");
        }
        if bytes.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
            return (FileType::File, "application/x-7z-compressed");
        }
        if bytes.starts_with(&[0x1F, 0x8B]) {
            return (FileType::File, "application/gzip");
        }
        if bytes.starts_with(b"RIFF") && bytes.len() >= 12 {
            if &bytes[8..12] == b"WEBP" {
                return (FileType::Image, "image/webp");
            }
            if &bytes[8..12] == b"AVI " {
                return (FileType::Video, "video/x-msvideo");
            }
            if &bytes[8..12] == b"WAVE" {
                return (FileType::File, "audio/wav");
            }
        }
        if bytes.starts_with(b"OggS") {
            return (FileType::Video, "video/ogg");
        }
        if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
            return (FileType::Video, "video/mp4");
        }
        if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            return (FileType::Video, "video/webm");
        }
    }

    let ext_slice = name.rsplit('.').next().unwrap_or("");
    let mut ext_buf = [0u8; 16];
    let ext = if !ext_slice.is_empty() && ext_slice.len() <= 15 && ext_slice.len() != name.len() {
        for (i, &b) in ext_slice.as_bytes().iter().enumerate() {
            ext_buf[i] = b.to_ascii_lowercase();
        }
        std::str::from_utf8(&ext_buf[..ext_slice.len()]).unwrap_or("")
    } else {
        ""
    };

    match ext {
        "png" => (FileType::Image, "image/png"),
        "jpg" | "jpeg" | "jpe" => (FileType::Image, "image/jpeg"),
        "webp" => (FileType::Image, "image/webp"),
        "gif" => (FileType::Image, "image/gif"),
        "svg" => (FileType::Image, "image/svg+xml"),
        "bmp" => (FileType::Image, "image/bmp"),
        "ico" => (FileType::Image, "image/x-icon"),
        "avif" => (FileType::Image, "image/avif"),
        "tiff" | "tif" => (FileType::Image, "image/tiff"),
        "mp4" | "m4v" => (FileType::Video, "video/mp4"),
        "webm" => (FileType::Video, "video/webm"),
        "mov" | "qt" => (FileType::Video, "video/quicktime"),
        "mkv" => (FileType::Video, "video/x-matroska"),
        "avi" => (FileType::Video, "video/x-msvideo"),
        "ogv" => (FileType::Video, "video/ogg"),
        "3gp" => (FileType::Video, "video/3gpp"),
        "flv" => (FileType::Video, "video/x-flv"),
        "pdf" => (FileType::File, "application/pdf"),
        "zip" => (FileType::File, "application/zip"),
        "rar" => (FileType::File, "application/x-rar-compressed"),
        "7z" => (FileType::File, "application/x-7z-compressed"),
        "tar" => (FileType::File, "application/x-tar"),
        "gz" | "tgz" => (FileType::File, "application/gzip"),
        "txt" | "log" | "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "md" => {
            (FileType::File, "text/plain; charset=utf-8")
        }
        "json" => (FileType::File, "application/json"),
        "csv" => (FileType::File, "text/csv"),
        "doc" => (FileType::File, "application/msword"),
        "docx" => (
            FileType::File,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        "xls" => (FileType::File, "application/vnd.ms-excel"),
        "xlsx" => (
            FileType::File,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        "ppt" => (FileType::File, "application/vnd.ms-powerpoint"),
        "pptx" => (
            FileType::File,
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
        "mp3" => (FileType::File, "audio/mpeg"),
        "wav" => (FileType::File, "audio/wav"),
        "ogg" | "oga" => (FileType::File, "audio/ogg"),
        "flac" => (FileType::File, "audio/flac"),
        "apk" => (FileType::File, "application/vnd.android.package-archive"),
        "exe" => (
            FileType::File,
            "application/vnd.microsoft.portable-executable",
        ),
        _ => (FileType::File, "application/octet-stream"),
    }
}

/// Получение расширения файла
pub fn get_file_extension(name: &str, mime_type: &str) -> String {
    if let Some(ext) = name.rsplit('.').next()
        && !ext.is_empty()
        && ext.len() <= 8
        && ext != name
    {
        return ext.to_ascii_lowercase();
    }

    match mime_type {
        "image/png" => "png".to_string(),
        "image/jpeg" => "jpg".to_string(),
        "image/webp" => "webp".to_string(),
        "image/gif" => "gif".to_string(),
        "image/svg+xml" => "svg".to_string(),
        "video/mp4" => "mp4".to_string(),
        "video/webm" => "webm".to_string(),
        "application/pdf" => "pdf".to_string(),
        "application/zip" => "zip".to_string(),
        _ => "bin".to_string(),
    }
}

/// Парсинг бакета и ключа S3
pub fn parse_s3_url(url: &str) -> Option<(&str, &str)> {
    let path = if let Some(idx) = url.find("://") {
        let after_scheme = &url[idx + 3..];
        let slash_idx = after_scheme.find('/')?;
        &after_scheme[slash_idx + 1..]
    } else {
        url.trim_start_matches('/')
    };
    path.split_once('/')
}

/// Извлекает уникальные идентификаторы вложений из разметки и URL.
#[must_use]
pub fn extract_file_ids_from_text(text: &str) -> Vec<FileId> {
    let mut ids = Vec::new();
    for (pos, _) in text.match_indices("file") {
        let suffix = &text[pos..];
        if let Some(reference) = suffix
            .strip_prefix("file:")
            .or_else(|| suffix.strip_prefix("file_id:"))
            && let Some(candidate) = reference.get(..36)
            && let Ok(id) = candidate.parse::<FileId>()
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }

    for word in
        text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '<' | '>'))
    {
        let path = word.split(['?', '#']).next().unwrap_or_default();
        let filename = path.rsplit('/').next().unwrap_or_default();
        let stem = filename.split('.').next().unwrap_or_default();
        if stem.len() == 36
            && let Ok(id) = stem.parse::<FileId>()
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

/// Extracts normalized `(scheme, host, effective_port)` for HTTP/HTTPS origin comparison.
/// Rejects userinfo (`@`), empty hosts, and malformed authorities.
pub fn parse_http_origin(url: &str) -> Option<(String, String, u16)> {
    let trimmed = url.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    let default_port = match scheme_lower.as_str() {
        "http" => 80u16,
        "https" => 443u16,
        _ => return None,
    };

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close_idx = after_open.find(']')?;
        let ipv6_host = &authority[..=close_idx + 1];
        let rem = &after_open[close_idx + 1..];
        let port = if rem.is_empty() {
            default_port
        } else {
            let port_str = rem.strip_prefix(':')?;
            port_str.parse::<u16>().ok()?
        };
        (ipv6_host.to_ascii_lowercase(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return None;
        }
        let port = p.parse::<u16>().ok()?;
        (h.to_ascii_lowercase(), port)
    } else {
        (authority.to_ascii_lowercase(), default_port)
    };

    if host.is_empty() {
        return None;
    }

    Some((scheme_lower, host, port))
}

/// Returns `true` only when `candidate_url` shares the exact scheme, host, and port with `base_url`.
#[must_use]
pub fn is_same_http_origin(candidate_url: &str, base_url: &str) -> bool {
    match (
        parse_http_origin(candidate_url),
        parse_http_origin(base_url),
    ) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn is_local_or_private_host(host: &str) -> bool {
    let bare = host
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host.trim())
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

fn extract_uuid_from_files_path(path: &str) -> Option<FileId> {
    let after = path.strip_prefix("/files/")?;
    let stem = after.split(['/', '?', '#', '.']).next()?;
    if stem.len() == 36 {
        stem.parse::<FileId>().ok()
    } else {
        None
    }
}

/// Store portable API paths, then resolve them against this client's server.
#[must_use]
pub fn profile_image_url(value: &str) -> String {
    if value.starts_with("/files/") {
        canonicalize_media_url(value, crate::settings::BASE_HTTP_URL)
    } else {
        value.to_owned()
    }
}

pub(crate) fn deserialize_image<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    use serde::Deserialize;
    let value = String::deserialize(deserializer)?;
    Ok(if value.starts_with("/files/") {
        profile_image_url(&value)
    } else {
        value
    })
}

/// Rewrites internal/dev `/files/<uuid>` references to `base_http_url/files/<uuid>`
/// while leaving `data:`, `blob:`, and unrelated public third-party URLs untouched.
#[must_use]
pub fn canonicalize_media_url(url: &str, base_http_url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("blob:") {
        return trimmed.to_string();
    }

    let base = base_http_url.trim_end_matches('/');

    if let Some(fid_raw) = trimmed
        .strip_prefix("file_id:")
        .or_else(|| trimmed.strip_prefix("file:"))
    {
        let clean = fid_raw.trim();
        let candidate = clean.get(..36).unwrap_or(clean);
        if let Ok(fid) = candidate.parse::<FileId>() {
            return format!("{base}/files/{fid}");
        }
        return trimmed.to_string();
    }

    if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        if let Some(fid) = extract_uuid_from_files_path(trimmed) {
            return format!("{base}/files/{fid}");
        }
        return format!("{base}{trimmed}");
    }

    if lower.starts_with("http://") || lower.starts_with("https://") {
        let Some((_, host, _)) = parse_http_origin(trimmed) else {
            return trimmed.to_string();
        };
        let Some((_, rest)) = trimmed.split_once("://") else {
            return trimmed.to_string();
        };
        let path_start = rest.find('/').unwrap_or(rest.len());
        let path = &rest[path_start..];
        if let Some(fid) = extract_uuid_from_files_path(path)
            && (is_same_http_origin(trimmed, base) || is_local_or_private_host(&host))
        {
            return format!("{base}/files/{fid}");
        }
        return trimmed.to_string();
    }

    trimmed.to_string()
}

fn is_valid_internal_file_ref(rest: &str) -> bool {
    let trimmed = rest.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return false;
    }
    let id_part = trimmed
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    !id_part.is_empty() && !id_part.contains('/') && id_part.parse::<FileId>().is_ok()
}

/// Validates external/internal URLs before embedding them into DOM links, images, or markdown.
/// Blocks dangerous schemes (`javascript:`, `data:`, `vbscript:`, arbitrary `file://`), and ASCII control characters.
#[must_use]
pub fn is_safe_url(raw_url: &str, allow_blob: bool) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return false;
    }

    if trimmed.starts_with('/') && !trimmed.starts_with("//") && !trimmed.starts_with("/\\") {
        return true;
    }
    if trimmed.starts_with('#') {
        return true;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("file_id:") {
        return is_valid_internal_file_ref(&trimmed["file_id:".len()..]);
    }
    if lower.starts_with("file:") {
        return is_valid_internal_file_ref(&trimmed["file:".len()..]);
    }
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        return true;
    }

    allow_blob && lower.starts_with("blob:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detect_file_type_images() {
        assert_eq!(
            detect_file_type("photo.png", &[]),
            (FileType::Image, "image/png")
        );
        assert_eq!(
            detect_file_type("avatar.JPG", &[]),
            (FileType::Image, "image/jpeg")
        );
        assert_eq!(
            detect_file_type("image.webp", &[]),
            (FileType::Image, "image/webp")
        );
        assert_eq!(
            detect_file_type("icon.svg", &[]),
            (FileType::Image, "image/svg+xml")
        );
    }

    #[test]
    fn test_detect_file_type_videos() {
        assert_eq!(
            detect_file_type("movie.mp4", &[]),
            (FileType::Video, "video/mp4")
        );
        assert_eq!(
            detect_file_type("clip.webm", &[]),
            (FileType::Video, "video/webm")
        );
        assert_eq!(
            detect_file_type("record.mkv", &[]),
            (FileType::Video, "video/x-matroska")
        );
    }

    #[test]
    fn test_detect_file_type_generic_files() {
        assert_eq!(
            detect_file_type("doc.pdf", &[]),
            (FileType::File, "application/pdf")
        );
        assert_eq!(
            detect_file_type("archive.zip", &[]),
            (FileType::File, "application/zip")
        );
        assert_eq!(
            detect_file_type("table.xlsx", &[]),
            (
                FileType::File,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            )
        );
        assert_eq!(
            detect_file_type("notes.txt", &[]),
            (FileType::File, "text/plain; charset=utf-8")
        );
        assert_eq!(
            detect_file_type("unknown.xyz123", &[]),
            (FileType::File, "application/octet-stream")
        );
    }

    #[test]
    fn test_detect_file_type_magic_bytes() {
        let png_bytes = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        assert_eq!(
            detect_file_type("unnamed_file", &png_bytes),
            (FileType::Image, "image/png")
        );

        let jpeg_bytes = [0xFF, 0xD8, 0xFF, 0xE0];
        assert_eq!(
            detect_file_type("blob", &jpeg_bytes),
            (FileType::Image, "image/jpeg")
        );

        let pdf_bytes = b"%PDF-1.4";
        assert_eq!(
            detect_file_type("file_without_ext", pdf_bytes),
            (FileType::File, "application/pdf")
        );
    }

    #[test]
    fn test_parse_s3_url() {
        assert_eq!(
            parse_s3_url("http://127.0.0.1:8333/images/user1/test.png"),
            Some(("images", "user1/test.png"))
        );
        assert_eq!(
            parse_s3_url("https://s3.example.com/files/doc/123.pdf"),
            Some(("files", "doc/123.pdf"))
        );
        assert_eq!(
            parse_s3_url("/videos/clip.mp4"),
            Some(("videos", "clip.mp4"))
        );
        assert_eq!(parse_s3_url("invalid_without_slash"), None);
    }

    #[test]
    fn test_get_file_extension() {
        assert_eq!(
            get_file_extension("archive.tar.gz", "application/gzip"),
            "gz"
        );
        assert_eq!(get_file_extension("photo.JPEG", "image/jpeg"), "jpeg");
        assert_eq!(get_file_extension("blob", "image/png"), "png");
        assert_eq!(get_file_extension("video", "video/mp4"), "mp4");
        assert_eq!(get_file_extension("doc", "application/pdf"), "pdf");
    }

    #[test]
    fn extracts_attachment_references_in_unicode_text() {
        let id = FileId::new();
        let note = format!("file: {} позже [план](file_id:{id})", "🦀".repeat(10));
        assert_eq!(extract_file_ids_from_text(&note), [id]);
        let url = format!("![кадр](/files/{id}?preview=1)");
        assert_eq!(extract_file_ids_from_text(&url), [id]);
        assert_eq!(
            extract_file_ids_from_text(&format!("{url} [план](file:{id})")),
            [id]
        );
    }

    #[test]
    fn test_extract_file_ids_from_text() {
        let id1 = FileId::new();
        let id2 = FileId::new();
        let text = format!(
            "Check this [doc](file:{id1}) and image ![img](http://localhost/images/user/{id2}.png)"
        );
        let ids = extract_file_ids_from_text(&text);
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&id1));
        assert!(ids.contains(&id2));
    }

    #[test]
    fn test_same_http_origin_and_safe_url() {
        assert!(is_same_http_origin(
            "https://127.0.0.1:3131/files/abc",
            "https://127.0.0.1:3131"
        ));
        assert!(is_same_http_origin(
            "https://Example.COM:443/files/1",
            "https://example.com"
        ));
        assert!(!is_same_http_origin(
            "https://127.0.0.1:3131.evil.com/files/abc",
            "https://127.0.0.1:3131"
        ));
        assert!(!is_same_http_origin(
            "https://127.0.0.1:3131@evil.com/files/abc",
            "https://127.0.0.1:3131"
        ));
        assert!(!is_same_http_origin(
            "http://127.0.0.1:3131/files/abc",
            "https://127.0.0.1:3131"
        ));

        let fid = FileId::new();
        assert!(is_safe_url("https://gilvave.com/x", false));
        assert!(is_safe_url("mailto:user@example.com", false));
        assert!(is_safe_url("/files/123", false));
        assert!(is_safe_url(&format!("file:{fid}"), false));
        assert!(is_safe_url(&format!("file_id:{fid}"), false));
        assert!(is_safe_url(&format!("FILE:{fid}?preview=1"), false));
        assert!(is_safe_url("blob:https://127.0.0.1/abc", true));
        assert!(!is_safe_url("blob:https://127.0.0.1/abc", false));

        for unsafe_url in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "\tjavascript:alert(1)",
            "java\nscript:alert(1)",
            "vbscript:msgbox(1)",
            "data:text/html,<script>alert(1)</script>",
            "data:image/svg+xml,<svg onload=alert(1)>",
            "file:///etc/passwd",
            "file:///C:/Windows/win.ini",
            "file://127.0.0.1/c$/boot.ini",
            "FILE://attacker.example/share/x",
            "file:not-a-uuid",
            "file_id:../secret",
            "//evil.com/x",
            "/\\evil.com/x",
        ] {
            assert!(!is_safe_url(unsafe_url, true), "expected unsafe: {unsafe_url:?}");
        }
    }

    #[test]
    fn profile_images_resolve_portable_file_paths_once() {
        let id = FileId::new();
        let path = format!("/files/{id}");
        let img = profile_image_url(&path);
        assert_eq!(img, format!("{}{path}", crate::settings::BASE_HTTP_URL));
        assert_eq!(profile_image_url(&img), img);
        for value in [
            "",
            "blob:local",
            "https://example.org/picture.webp",
            "/icon.svg",
        ] {
            assert_eq!(profile_image_url(value), value);
        }
    }

    #[test]
    fn test_canonicalize_media_url() {
        let base = "https://dev.gilvave.internal:3131";
        let fid = FileId::new();

        assert_eq!(
            canonicalize_media_url(&format!("https://127.0.0.1:3131/files/{fid}"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url(&format!("https://10.34.91.61:3131/files/{fid}"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url(&format!("http://[::1]:3131/files/{fid}.mp4"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url(&format!("https://localhost:3131/files/{fid}?v=1"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url(&format!("file:{fid}"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url(&format!("file_id:{fid}"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url(&format!("/files/{fid}"), base),
            format!("{base}/files/{fid}")
        );
        assert_eq!(
            canonicalize_media_url("/static/banner.png", base),
            format!("{base}/static/banner.png")
        );
        assert_eq!(
            canonicalize_media_url("blob:https://tauri.localhost/123", base),
            "blob:https://tauri.localhost/123"
        );
        assert_eq!(
            canonicalize_media_url("data:image/png;base64,AAAA", base),
            "data:image/png;base64,AAAA"
        );

        let public_url = format!("https://cdn.example.com/files/{fid}");
        assert_eq!(canonicalize_media_url(&public_url, base), public_url);
        let non_uuid_local = "https://127.0.0.1:3131/files/not-a-uuid";
        assert_eq!(canonicalize_media_url(non_uuid_local, base), non_uuid_local);
    }
}
