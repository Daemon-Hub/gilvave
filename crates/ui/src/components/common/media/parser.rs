/// Прикрепляемый файл, ожидающий подтверждения отправки пользователем
#[derive(Clone, PartialEq)]
pub struct PendingAttachment {
    pub id: String,
    pub file: Option<web_sys::File>,
    pub name: String,
    pub size_bytes: u64,
    pub is_previewable: bool,
    pub is_video: bool,
    pub preview_url: Option<String>,
    pub existing_file_id: Option<gilvave_core::ids::FileId>,
    pub existing_url: Option<String>,
}

impl PendingAttachment {
    pub fn new(file: web_sys::File) -> Self {
        let name = file.name();
        let size_bytes = file.size() as u64;
        let mime = file.type_();
        let is_image = mime.starts_with("image/");
        let is_video = mime.starts_with("video/");
        let is_previewable = is_image || is_video;
        let preview_url = web_sys::Url::create_object_url_with_blob(&file).ok();
        let id = gilvave_core::ids::FileId::new().to_string();

        Self {
            id,
            file: Some(file),
            name,
            size_bytes,
            is_previewable,
            is_video,
            preview_url,
            existing_file_id: None,
            existing_url: None,
        }
    }

    pub fn from_existing(
        name: String,
        url: String,
        is_previewable: bool,
        is_video: bool,
        file_id: Option<gilvave_core::ids::FileId>,
    ) -> Self {
        let preview_url = Some(url.clone());
        let id = file_id
            .map(|f| f.to_string())
            .unwrap_or_else(|| gilvave_core::ids::FileId::new().to_string());

        Self {
            id,
            file: None,
            name,
            size_bytes: 0,
            is_previewable,
            is_video,
            preview_url,
            existing_file_id: file_id,
            existing_url: Some(url),
        }
    }

    pub fn formatted_size(&self) -> String {
        if self.size_bytes == 0 {
            if self.is_previewable {
                if self.is_video {
                    "Видео".to_string()
                } else {
                    "Фото".to_string()
                }
            } else {
                "Файл".to_string()
            }
        } else if self.size_bytes < 1024 * 1024 {
            format!("{:.1} КБ", self.size_bytes as f64 / 1024.0)
        } else {
            format!("{:.1} МБ", self.size_bytes as f64 / (1024.0 * 1024.0))
        }
    }

    pub fn file_extension(&self) -> String {
        self.name
            .rsplit('.')
            .next()
            .unwrap_or("FILE")
            .to_ascii_uppercase()
    }

    pub fn revoke(&self) {
        if let Some(url) = &self.preview_url
            && url.starts_with("blob:")
        {
            let _ = web_sys::Url::revoke_object_url(url);
        }
    }
}

/// Проверка на источник видео
pub fn is_video_source(src: &str, alt: &str) -> bool {
    if src.starts_with("data:image/") {
        return false;
    }
    if src.starts_with("data:video/") {
        return true;
    }
    let check = |s: &str| {
        let lower = s.to_ascii_lowercase();
        lower.contains("/videos/")
            || lower.ends_with(".mp4")
            || lower.ends_with(".webm")
            || lower.ends_with(".mov")
            || lower.ends_with(".ogg")
            || lower.ends_with(".ogv")
            || lower.ends_with(".avi")
            || lower.ends_with(".mkv")
            || lower.ends_with(".m4v")
    };
    check(src) || check(alt)
}

/// Normalizes internal/dev `/files/<uuid>` references against the active `BASE_HTTP_URL`.
pub fn resolve_canonical_media_url(url: &str) -> String {
    gilvave_core::files::canonicalize_media_url(url, gilvave_core::settings::BASE_HTTP_URL)
}

/// Парсинг FileId из URL или ссылки
pub fn parse_file_id_from_url(url: &str) -> Option<gilvave_core::ids::FileId> {
    if let Some(id_str) = url.strip_prefix("file:") {
        let clean = id_str.trim();
        let uuid_part = if clean.len() >= 36 {
            &clean[..36]
        } else {
            clean
        };
        return uuid_part.parse::<gilvave_core::ids::FileId>().ok();
    }
    if let Some(id_str) = url.strip_prefix("file_id:") {
        let clean = id_str.trim();
        let uuid_part = if clean.len() >= 36 {
            &clean[..36]
        } else {
            clean
        };
        return uuid_part.parse::<gilvave_core::ids::FileId>().ok();
    }
    if let Some(pos) = url.rfind("/files/") {
        let part = &url[pos + 7..];
        let stem = part.split(['/', '?', '#', '.']).next().unwrap_or(part);
        if stem.len() >= 36 {
            return stem[..36].parse::<gilvave_core::ids::FileId>().ok();
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParsedAttachment {
    Image {
        name: String,
        url: String,
    },
    Video {
        name: String,
        url: String,
    },
    File {
        name: String,
        file_id: Option<gilvave_core::ids::FileId>,
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActiveFullscreenVideo {
    pub url: String,
    pub title: String,
    pub initial_time: f64,
}

/// Извлечение вложений и чистого текста из сообщения для нативного отображения
pub fn extract_message_media_and_text(content: &str) -> (String, Vec<ParsedAttachment>) {
    let mut attachments = Vec::new();
    let mut clean_text = String::with_capacity(content.len());
    let mut remaining = content;

    while !remaining.is_empty() {
        // 1. Изображение или видео: ![alt](url)
        if remaining.starts_with("![")
            && let Some(close_bracket) = remaining.find("](")
        {
            let alt = &remaining[2..close_bracket];
            let after = &remaining[close_bracket + 2..];
            if let Some(close_paren) = after.find(')') {
                let url = &after[..close_paren];
                if is_video_source(url, alt) {
                    attachments.push(ParsedAttachment::Video {
                        name: alt.to_string(),
                        url: url.to_string(),
                    });
                } else {
                    attachments.push(ParsedAttachment::Image {
                        name: alt.to_string(),
                        url: url.to_string(),
                    });
                }
                remaining = &after[close_paren + 1..];
                continue;
            }
        }

        // 2. Файловая ссылка: [name](file:id) или [name](http.../files/id)
        if remaining.starts_with('[')
            && let Some(close_bracket) = remaining.find("](")
        {
            let name = &remaining[1..close_bracket];
            let after = &remaining[close_bracket + 2..];
            if let Some(close_paren) = after.find(')') {
                let link = &after[..close_paren];
                if link.starts_with("file:")
                    || link.starts_with("file_id:")
                    || link.contains("/files/")
                    || link.starts_with("blob:")
                {
                    let file_id = parse_file_id_from_url(link);
                    let download_url = resolve_canonical_media_url(link);
                    attachments.push(ParsedAttachment::File {
                        name: name.to_string(),
                        file_id,
                        url: download_url,
                    });
                    remaining = &after[close_paren + 1..];
                    continue;
                }
            }
        }

        let next_char = match remaining.chars().next() {
            Some(c) => c,
            None => break,
        };
        clean_text.push(next_char);
        remaining = &remaining[next_char.len_utf8()..];
    }

    (clean_text.trim().to_string(), attachments)
}

/// Извлечение вложений из текста Markdown при редактировании сообщения
pub fn extract_attachments_from_markdown(content: &str) -> (String, Vec<PendingAttachment>) {
    let mut attachments = Vec::new();
    let mut clean_text = String::with_capacity(content.len());
    let mut remaining = content;

    while !remaining.is_empty() {
        // 1. Изображение или видео: ![alt](url)
        if remaining.starts_with("![")
            && let Some(close_bracket) = remaining.find("](")
        {
            let alt = &remaining[2..close_bracket];
            let after = &remaining[close_bracket + 2..];
            if let Some(close_paren) = after.find(')') {
                let url = &after[..close_paren];
                let is_vid = is_video_source(url, alt);
                let file_id = parse_file_id_from_url(url);
                attachments.push(PendingAttachment::from_existing(
                    alt.to_string(),
                    url.to_string(),
                    true,
                    is_vid,
                    file_id,
                ));
                remaining = &after[close_paren + 1..];
                continue;
            }
        }

        // 2. Файловая ссылка: [name](file:id) или [name](http.../files/id)
        if remaining.starts_with('[')
            && let Some(close_bracket) = remaining.find("](")
        {
            let name = &remaining[1..close_bracket];
            let after = &remaining[close_bracket + 2..];
            if let Some(close_paren) = after.find(')') {
                let link = &after[..close_paren];
                if link.starts_with("file:")
                    || link.starts_with("file_id:")
                    || link.contains("/files/")
                {
                    let file_id = parse_file_id_from_url(link);
                    attachments.push(PendingAttachment::from_existing(
                        name.to_string(),
                        link.to_string(),
                        false,
                        false,
                        file_id,
                    ));
                    remaining = &after[close_paren + 1..];
                    continue;
                }
            }
        }

        let next_char = match remaining.chars().next() {
            Some(c) => c,
            None => break,
        };
        clean_text.push(next_char);
        remaining = &remaining[next_char.len_utf8()..];
    }

    (clean_text.trim().to_string(), attachments)
}
