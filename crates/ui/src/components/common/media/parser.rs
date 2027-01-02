use std::borrow::Cow;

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

/// Принимает ссылку из разметки сообщения или путь к загруженному файлу.
#[must_use]
pub fn parse_file_id_from_url(url: &str) -> Option<gilvave_core::ids::FileId> {
    if let Some(value) = url
        .strip_prefix("file:")
        .or_else(|| url.strip_prefix("file_id:"))
    {
        let value = value.trim();
        return value.get(..36).unwrap_or(value).parse().ok();
    }
    let (_, path) = url.rsplit_once("/files/")?;
    let stem = path.split(['/', '?', '#', '.']).next()?;
    stem.get(..36)?.parse().ok()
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

/// Extract media only from actual Markdown links, never from code examples.
pub fn extract_message_media_and_text(content: &str) -> (Cow<'_, str>, Vec<ParsedAttachment>) {
    use pulldown_cmark::{Event, LinkType, Parser, Tag};
    if !content.contains("](") {
        return (Cow::Borrowed(content), Vec::new());
    }
    let mut attachments = Vec::new();
    let mut clean = String::new();
    let mut copied = 0;
    for (event, range) in Parser::new(content).into_offset_iter() {
        if range.start < copied {
            continue;
        }
        let (image, url) = match event {
            Event::Start(Tag::Image {
                link_type: LinkType::Inline,
                dest_url,
                ..
            }) => {
                if !gilvave_core::files::is_safe_url(&dest_url, true) {
                    continue;
                }
                (true, dest_url)
            }
            Event::Start(Tag::Link {
                link_type: LinkType::Inline,
                dest_url,
                ..
            }) if dest_url.starts_with("file:")
                || dest_url.starts_with("file_id:")
                || dest_url.starts_with("blob:")
                || dest_url.contains("/files/") =>
            {
                if !gilvave_core::files::is_safe_url(&dest_url, true) {
                    continue;
                }
                (false, dest_url)
            }
            _ => continue,
        };
        let Some((label, _)) = content[range.clone()].split_once("](") else {
            continue;
        };
        let Some(name) = label.strip_prefix(if image { "![" } else { "[" }) else {
            continue;
        };
        let name = name.to_owned();
        let url = url.into_string();
        let attachment = if !image {
            ParsedAttachment::File {
                name,
                file_id: parse_file_id_from_url(&url),
                url: resolve_canonical_media_url(&url),
            }
        } else if is_video_source(&url, &name) {
            ParsedAttachment::Video { name, url }
        } else {
            ParsedAttachment::Image { name, url }
        };
        attachments.push(attachment);
        clean.push_str(&content[copied..range.start]);
        copied = range.end;
    }
    if attachments.is_empty() {
        return (
            Cow::Borrowed(content.trim_end_matches(['\n', '\r'])),
            attachments,
        );
    }
    clean.push_str(&content[copied..]);
    clean.truncate(clean.trim_end_matches(['\n', '\r']).len());
    (Cow::Owned(clean), attachments)
}

/// Use the same Markdown boundaries in the editor and the feed.
pub fn extract_attachments_from_markdown(content: &str) -> (String, Vec<PendingAttachment>) {
    let (text, media) = extract_message_media_and_text(content);
    let attachments = media
        .into_iter()
        .map(|item| {
            let (name, url, preview, video, id) = match item {
                ParsedAttachment::Image { name, url } => {
                    let id = parse_file_id_from_url(&url);
                    (name, url, true, false, id)
                }
                ParsedAttachment::Video { name, url } => {
                    let id = parse_file_id_from_url(&url);
                    (name, url, true, true, id)
                }
                ParsedAttachment::File { name, file_id, url } => (name, url, false, false, file_id),
            };
            PendingAttachment::from_existing(name, url, preview, video, id)
        })
        .collect();
    (text.into_owned(), attachments)
}

#[cfg(test)]
mod tests {
    use super::parse_file_id_from_url;
    use gilvave_core::ids::FileId;

    #[test]
    fn media_ids_are_parsed_at_utf8_boundaries() {
        let id = FileId::new();
        for prefix in ["file:", "file_id:", "https://example.org/files/"] {
            assert_eq!(
                parse_file_id_from_url(&format!("{prefix}{id}?v=1")),
                Some(id)
            );
            let text = format!("{prefix}x{}", "🙂".repeat(10));
            assert_eq!(parse_file_id_from_url(&text), None);
        }
    }

    #[test]
    fn plain_text_and_ordinary_links_borrow_the_message_body() {
        for input in [
            "Обычное сообщение\n",
            "[ссылка](https://example.org)",
            "`![x](file:1)`",
        ] {
            let (text, attachments) = super::extract_message_media_and_text(input);
            assert!(matches!(text, std::borrow::Cow::Borrowed(_)));
            assert_eq!(text, input);
            assert!(attachments.is_empty());
        }
    }

    #[test]
    fn code_and_escaped_markdown_are_not_attachments() {
        let input = "~~~md\n![x](https://example.org/x)\n~~~\n\n`[file](file:example)`\n\n![фото](https://example.org/a(b).png)";
        let (text, media) = super::extract_message_media_and_text(input);
        assert_eq!(media.len(), 1);
        assert!(
            matches!(&media[0], super::ParsedAttachment::Image {name,url} if name == "фото" && url.ends_with("a(b).png"))
        );
        assert!(text.contains("![x](https://example.org/x)"));
        assert!(text.contains("[file](file:example)"));
        let (edit, pending) = super::extract_attachments_from_markdown(input);
        assert_eq!(text, edit);
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn unsafe_attachment_urls_are_rejected() {
        for input in [
            "![clip.mp4](javascript:alert(1))",
            "![clip.mp4](JaVaScRiPt:alert(1))",
            "[doc](javascript:alert(1))",
            "![x](file://attacker/share/a.png)",
            "[x](file:///etc/passwd)",
            "![x](data:image/svg+xml,<svg onload=alert(1)>)",
            "![clip.mp4](/\\evil.com/a.mp4)",
        ] {
            let (_text, media) = super::extract_message_media_and_text(input);
            assert!(media.is_empty(), "expected no attachments for {input:?}");
        }

        let id = FileId::new();
        let (_text, media) = super::extract_message_media_and_text(&format!("[doc](file:{id})"));
        assert_eq!(media.len(), 1);
        assert!(matches!(
            &media[0],
            super::ParsedAttachment::File { file_id: Some(parsed), .. } if *parsed == id
        ));
    }
}
