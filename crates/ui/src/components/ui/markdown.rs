use gilvave_core::files::is_safe_url;
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};
use std::borrow::Cow;
use sycamore::prelude::*;
use sycamore::web::tags::div;
use sycamore::web::{GlobalProps, HtmlGlobalAttributes};

use crate::components::common::{EmojiPack, emoji_to_pack_url};

fn escape_html_attr(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }
    escaped
}

fn sanitize_markdown_events<'a>(parser: Parser<'a>) -> impl Iterator<Item = Event<'a>> {
    parser.map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Heading { level, .. }) => Event::Start(Tag::Heading {
            level,
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
        }),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let safe_dest = if is_safe_url(&dest_url, false) {
                dest_url
            } else {
                CowStr::Borrowed("#")
            };
            Event::Start(Tag::Link {
                link_type,
                dest_url: safe_dest,
                title,
                id,
            })
        }
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let safe_dest = if is_safe_url(&dest_url, true) {
                dest_url
            } else {
                CowStr::Borrowed("")
            };
            Event::Start(Tag::Image {
                link_type,
                dest_url: safe_dest,
                title,
                id,
            })
        }
        other => other,
    })
}

fn markdown_options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options
}

/// Рендеринг базового Markdown с санитизацией HTML и URL (для модальных окон, настроек и справок)
pub fn render_markdown(md: &str) -> String {
    let parser = Parser::new_ext(md, markdown_options());
    let mut html_output = String::new();
    html::push_html(&mut html_output, sanitize_markdown_events(parser));
    html_output
}

/// Постобработка HTML сообщения для ссылок и эмодзи
fn postprocess_chat_html(
    raw_html: &str,
    default_pack: EmojiPack,
    tables: &[Vec<String>],
) -> String {
    let mut tables = tables.iter();
    let mut labels = &[][..];
    let mut column = 0;
    let mut out = String::with_capacity(raw_html.len() + 128);
    let mut remaining = raw_html;
    let mut in_code_depth: usize = 0;

    while !remaining.is_empty() {
        if remaining.starts_with('<')
            && let Some(end_idx) = remaining.find('>')
        {
            let tag = &remaining[..=end_idx];
            if tag.starts_with("<code") || tag.starts_with("<pre") {
                in_code_depth += 1;
                out.push_str(tag);
            } else if tag == "</code>" || tag == "</pre>" {
                in_code_depth = in_code_depth.saturating_sub(1);
                out.push_str(tag);
            } else if tag == "<table>" {
                labels = tables.next().map_or(&[][..], Vec::as_slice);
                out.push_str(r#"<div class="markdown-table"><table>"#);
            } else if tag == "<tr>" {
                column = 0;
                out.push_str(tag);
            } else if let Some(attrs) = tag.strip_prefix("<td") {
                out.push_str("<td");
                if let Some(label) = labels.get(column) {
                    out.push_str(" data-column=\"");
                    out.push_str(label);
                    out.push('"');
                }
                column += 1;
                out.push_str(attrs);
            } else if tag == "</table>" {
                out.push_str("</table></div>");
            } else if let Some(attrs) = tag.strip_prefix("<a ") {
                out.push_str(r#"<a target="_blank" rel="noopener noreferrer" "#);
                out.push_str(attrs);
            } else if let Some(attrs) = tag.strip_prefix("<img ") {
                out.push_str(r#"<img class="chat-message-image" loading="lazy" decoding="async" "#);
                out.push_str(attrs);
            } else {
                out.push_str(tag);
            }

            remaining = &remaining[end_idx + 1..];
            continue;
        }

        if in_code_depth > 0 {
            let next_tag = remaining.find('<').unwrap_or(remaining.len());
            out.push_str(&remaining[..next_tag]);
            remaining = &remaining[next_tag..];
            continue;
        }

        if remaining.starts_with("&lt;e:")
            && let Some(end_idx) = remaining.find("&gt;")
        {
            let inner = &remaining[6..end_idx];
            if let Some((pack_str, emoji_str)) = inner.split_once(':')
                && let Some(pack) = EmojiPack::try_from_id(pack_str)
                && !emoji_str.is_empty()
                && emoji_str.len() <= 32
                && !emoji_str.contains(['<', '>', '"', '\'', '&'])
            {
                let name = emojis::get(emoji_str)
                    .map(|e| e.name())
                    .unwrap_or(emoji_str);
                let url = emoji_to_pack_url(emoji_str, pack);
                let safe_url = escape_html_attr(&url);
                let safe_alt = escape_html_attr(emoji_str);
                let safe_name = escape_html_attr(name);
                use std::fmt::Write;
                let _ = write!(
                    out,
                    r#"<img class="chat-inline-emoji" src="{safe_url}" alt="{safe_alt}" title="{safe_name}" draggable="false" loading="lazy" />"#
                );
                remaining = &remaining[end_idx + 4..];
                continue;
            }
        }

        let rem_bytes = remaining.as_bytes();
        let mut non_candidate_len = 0;
        while non_candidate_len < rem_bytes.len() {
            let b = rem_bytes[non_candidate_len];
            if matches!(
                b,
                b'<' | b'&' | b'#' | b'*' | b'0'..=b'9' | 0xE2 | 0xE3 | 0xF0
            ) {
                break;
            }
            non_candidate_len += 1;
        }

        if non_candidate_len > 0 {
            out.push_str(&remaining[..non_candidate_len]);
            remaining = &remaining[non_candidate_len..];
            continue;
        }

        let Some(first_char) = remaining.chars().next() else {
            break;
        };

        let is_candidate = matches!(
            first_char,
            '#' | '*'
                | '0'..='9'
                | '\u{2000}'..='\u{3299}'
                | '\u{1F000}'..='\u{1FAFF}'
        );

        if is_candidate {
            let mut matched: Option<(&'static emojis::Emoji, usize)> = None;
            let mut byte_len = 0;
            let mut char_count = 0;

            for ch in remaining.chars() {
                byte_len += ch.len_utf8();
                char_count += 1;
                if byte_len > 32 || char_count > 12 {
                    break;
                }
                if let Some(emoji) = emojis::get(&remaining[..byte_len]) {
                    matched = Some((emoji, byte_len));
                }
            }

            if let Some((emoji, len)) = matched {
                let emoji_str = emoji.as_str();
                let url = emoji_to_pack_url(emoji_str, default_pack);
                let name = emoji.name();
                let safe_url = escape_html_attr(&url);
                let safe_alt = escape_html_attr(emoji_str);
                let safe_name = escape_html_attr(name);
                use std::fmt::Write;
                let _ = write!(
                    out,
                    r#"<img class="chat-inline-emoji" src="{safe_url}" alt="{safe_alt}" title="{safe_name}" draggable="false" loading="lazy" />"#
                );
                remaining = &remaining[len..];
                continue;
            }
        }

        out.push(first_char);
        remaining = &remaining[first_char.len_utf8()..];
    }

    out
}

/// Рендеринг Markdown сообщения с санитизацией HTML/URL, поддержкой ссылок и эмодзи
pub fn render_chat_markdown(md: &str, default_pack: EmojiPack) -> String {
    let parser = Parser::new_ext(md, markdown_options());
    // Narrow bubbles reflow wide rows. Keep a short plain-text label with each value.
    let mut tables = Vec::new();
    let mut headings = None;
    let events = sanitize_markdown_events(parser).map(|event| {
        match &event {
            Event::Start(Tag::Table(columns)) => {
                tables.push(Vec::new());
                if columns.len() >= 5 {
                    headings = Some(Vec::<String>::with_capacity(columns.len()));
                }
            }
            Event::Start(Tag::TableCell) => {
                if let Some(labels) = &mut headings {
                    labels.push(String::new());
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(label) = headings.as_mut().and_then(|labels| labels.last_mut()) {
                    label.push_str(text);
                }
            }
            Event::End(TagEnd::TableHead) => {
                if let (Some(mut labels), Some(table)) = (headings.take(), tables.last_mut()) {
                    for (index, label) in labels.iter_mut().enumerate() {
                        *label = if label.trim().is_empty() {
                            format!("Столбец {}", index + 1)
                        } else {
                            escape_html_attr(&label[..label.floor_char_boundary(96)])
                        };
                    }
                    *table = labels;
                }
            }
            Event::SoftBreak => return Event::HardBreak,
            _ => {}
        }
        event
    });
    let mut html_raw = String::with_capacity(md.len());
    html::push_html(&mut html_raw, events);

    postprocess_chat_html(&html_raw, default_pack, &tables)
}

/// Компонент отображения Markdown
#[component(inline_props)]
pub fn MarkdownView(content: String) -> View {
    let html_str = render_markdown(&content);
    let el = div()
        .class("markdown-rendered-view")
        .dangerously_set_inner_html(Cow::Owned(html_str));
    View::from(el)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_markdown_basic() {
        let md = "# Title\n\nSome **bold** text and `inline code`.";
        let html = render_markdown(md);
        assert!(html.contains("<h1>Title</h1>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<code>inline code</code>"));
    }

    #[test]
    fn test_render_markdown_table() {
        let md = "| Key | Value |\n|---|---|\n| id | custom-theme |";
        let html = render_markdown(md);
        assert!(html.contains("<table>"));
        assert!(html.contains("<th>Key</th>"));
        assert!(html.contains("<td>id</td>"));
        assert!(html.contains("<td>custom-theme</td>"));
    }

    #[test]
    fn test_render_markdown_code_block() {
        let md = "```json\n{\n  \"name\": \"Test\"\n}\n```";
        let html = render_markdown(md);
        assert!(html.contains("<pre>"));
        assert!(html.contains("<code"));
        assert!(html.contains("\"name\": \"Test\""));
    }

    #[test]
    fn test_render_chat_markdown_formatting_and_emojis() {
        let md = "Привет **мир**!\nИ эмодзи: <e:apple:🍏> 😀";
        let html = render_chat_markdown(md, EmojiPack::Fluent3D);

        assert!(html.contains("<strong>мир</strong>"));
        assert!(html.contains("<br />"));
        assert!(html.contains("emoji-datasource-apple"));
        assert!(html.contains("fluent-emoji-3d"));
    }

    #[test]
    fn test_render_chat_markdown_code_preserves_plain_text() {
        let md = "```rust\nlet x = \"😀\";\n```";
        let html = render_chat_markdown(md, EmojiPack::Fluent3D);
        assert!(html.contains("<pre><code"));
        assert!(html.contains("let x = \"😀\";"));
        assert!(!html.contains("class=\"chat-inline-emoji\""));
    }

    #[test]
    fn chat_breaks_do_not_change_tables_or_code() {
        let md =
            "один\nдва\n\n| ключ | значение |\n|---|---|\n| A | B |\n\n~~~~\n   a\n    b\n~~~~";
        let html = render_chat_markdown(md, EmojiPack::Fluent3D);
        assert_eq!(html.matches("<br />").count(), 1);
        assert!(html.contains(r#"<div class="markdown-table"><table>"#));
        assert!(html.contains("<td>B</td>"));
        assert!(html.contains("</table></div>"));
        assert!(html.contains("   a\n    b\n"));
    }

    #[test]
    fn wide_table_labels_follow_column_order_and_reset_between_tables() {
        let md = "| **Кто** | `Когда` | A & B | \"Тема\" | |\n|---|:---:|---|---|---|\n| A | B | C | D | E |\n| F | G | H | I | J |\n\n| x | y |\n|---|---|\n| a | b |";
        let html = render_chat_markdown(md, EmojiPack::Fluent3D);
        assert_eq!(html.matches("data-column=\"Кто\"").count(), 2);
        assert!(html.contains("data-column=\"Когда\""));
        assert!(html.contains("data-column=\"A &amp; B\""));
        assert!(html.contains("data-column=\"&quot;Тема&quot;\""));
        assert!(html.contains("data-column=\"Столбец 5\""));
        assert!(html.contains("<td>a</td>"));
    }

    #[test]
    fn test_render_chat_markdown_links() {
        let md = "Проверь сайт [Gilvave](https://gilvave.com)";
        let html = render_chat_markdown(md, EmojiPack::Fluent3D);
        assert!(html.contains("href=\"https://gilvave.com\""));
        assert!(html.contains("target=\"_blank\""));
        assert!(html.contains("rel=\"noopener noreferrer\""));
    }

    #[test]
    fn test_render_markdown_blocks_xss_vectors() {
        let script_html = render_chat_markdown("<script>alert(1)</script>", EmojiPack::Fluent3D);
        assert!(!script_html.contains("<script>"));
        assert!(script_html.contains("&lt;script&gt;"));

        let onerror_html =
            render_chat_markdown(r#"<img src=x onerror="alert(1)">"#, EmojiPack::Fluent3D);
        assert!(!onerror_html.contains("<img"));
        assert!(onerror_html.contains("&lt;img"));

        let js_link = render_chat_markdown("[click](javascript:alert(1))", EmojiPack::Fluent3D);
        assert!(!js_link.contains("javascript:"));
        assert!(js_link.contains("href=\"#\""));

        let attr_break =
            render_chat_markdown("<e:apple:\" onerror=\"alert(1)>", EmojiPack::Fluent3D);
        assert!(!attr_break.contains("<img"));
        assert!(attr_break.contains("&lt;e:apple:"));

        let link_attr = render_chat_markdown(
            "[x](https://example.com/?q=\"onclick=\"alert(1))",
            EmojiPack::Fluent3D,
        );
        assert!(!link_attr.contains("onclick=\"alert"));

        let heading_xss =
            r#"# Title { autofocus tabindex=0 onfocus="alert(1)" style="color:red" }"#;
        for html in [
            render_markdown(heading_xss),
            render_chat_markdown(heading_xss, EmojiPack::Fluent3D),
        ] {
            assert_eq!(
                html.trim(),
                r#"<h1>Title { autofocus tabindex=0 onfocus="alert(1)" style="color:red" }</h1>"#
            );
        }

        for (md, forbidden) in [
            ("[smb](file://attacker.example/share/leak)", "file://"),
            ("[local](file:///etc/passwd)", "file:///"),
            ("[case](JaVaScRiPt:alert(1))", "javascript:"),
            ("[vb](vbscript:msgbox(1))", "vbscript:"),
            ("[data](data:text/html,<script>alert(1)</script>)", "data:"),
        ] {
            let html = render_chat_markdown(md, EmojiPack::Fluent3D);
            assert!(
                !html.to_ascii_lowercase().contains(forbidden),
                "unexpected {forbidden:?} in {html:?}"
            );
            assert!(html.contains(r##"href="#""##), "expected href=\"#\" in {html:?}");
        }

        let sub_heading = r#"## Sub {#evil .cls onclick="alert(1)"}"#;
        assert_eq!(
            render_chat_markdown(sub_heading, EmojiPack::Fluent3D).trim(),
            r#"<h2>Sub {#evil .cls onclick="alert(1)"}</h2>"#
        );

        let emoji_trav = render_chat_markdown("<e:apple:../../etc/passwd>", EmojiPack::Fluent3D);
        let src_val = emoji_trav
            .split("src=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or("");
        assert!(
            !src_val.contains(".."),
            "unexpected path traversal in emoji src: {src_val:?}"
        );
    }
}
