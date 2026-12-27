//! Message content validation, sanitization, BiDi override removal, and Zalgo capping.

use super::unicode::{is_bidi_override, is_combining_mark};

/// Максимальная допустимая длина сообщения чата в символах
pub const MAX_MESSAGE_CHARS: usize = 16_384;

/// Жесткий верхний лимит сырого размера сообщения в байтах (защита от payload-бомб через скрытые URL)
pub const MAX_RAW_MESSAGE_BYTES: usize = 128 * 1024;

/// Максимальная длина обычной технической ссылки вложения (`https://`, `/files/`, `file:`)
const MAX_EXEMPT_ATTACHMENT_URL_BYTES: usize = 2048;

/// Максимальная длина встроенного `data:image/` URL, не учитываемого в лимите символов
const MAX_EXEMPT_DATA_IMAGE_BYTES: usize = 64 * 1024;

/// Порог длины сообщения, после которого текст сворачивается под кнопку «Далее»
pub const MESSAGE_COLLAPSE_CHARS: usize = 1_024;

/// Порог длины набираемого сообщения, начиная с которого над полем ввода появляется плавающий счётчик символов
pub const MESSAGE_COUNTER_VISIBLE_CHARS: usize = 4_096;

/// Санитизирует текст сообщения чата:
/// 1. Вырезает символы переворота BiDi, которые могут инвертировать отображение и подменять ссылки
/// 2. Вырезает невидимые символы нулевой ширины (сохраняя корректные ZWJ и селекторы вариантов в эмодзи)
/// 3. Ограничивает количество комбинируемых диакритических знаков до максимум 2 на символ (нейтрализация Zalgo)
/// 4. Сохраняет естественный мультиязычный текст (кириллицу, латиницу, акценты, эмодзи, фрагменты кода)
#[must_use]
pub fn sanitize_message(content: &str) -> String {
    if content.is_ascii() {
        return content.to_owned();
    }

    let mut sanitized = String::with_capacity(content.len());
    let mut consecutive_combining = 0;
    let mut consecutive_zwj = 0;

    for c in content.chars() {
        // Немедленно отбрасываем BiDi-оверрайды
        if is_bidi_override(c) {
            continue;
        }

        // Отбрасываем отдельные невидимые символы
        if matches!(
            c,
            '\u{200B}' // Пробел нулевой ширины
                | '\u{FEFF}' // BOM / Неразрывный пробел нулевой ширины
                | '\u{00AD}' // Мягкий перенос
                | '\u{2060}' // Соединитель слов
                | '\u{180E}' // Разделитель монгольских гласных
                | '\u{E0000}'..='\u{E007F}' // Блок тегов
                | '\u{FFF0}'..='\u{FFFF}' // Блок спецсимволов
        ) {
            continue;
        }

        // Ограничиваем подряд идущие ZWJ (соединители нулевой ширины для эмодзи) максимум до 1
        if c == '\u{200D}' || c == '\u{200C}' {
            consecutive_zwj += 1;
            if consecutive_zwj > 1 {
                continue;
            }
            sanitized.push(c);
            continue;
        } else {
            consecutive_zwj = 0;
        }

        // Ограничиваем подряд идущие диакритические знаки максимум до 2 на базовый символ (нейтрализует Zalgo)
        if is_combining_mark(c) {
            consecutive_combining += 1;
            if consecutive_combining > 2 {
                continue; // отбрасываем 3-й и последующие диакритические знаки
            }
        } else {
            consecutive_combining = 0;
        }

        sanitized.push(c);
    }

    sanitized
}

/// Считает введённые символы. Для файла учитывает имя, для картинки пропускает всю разметку.
#[must_use]
pub fn count_typed_chars(content: &str) -> usize {
    let mut remaining = content;
    let mut count = 0;
    while let Some((prefix, body)) = remaining.split_once('[') {
        let Some((name, _)) = body.as_bytes().split_once(|&b| b == b']') else {
            break;
        };
        let Some((name, tail)) = body.split_at_checked(name.len()) else {
            break;
        };
        if let Some(target) = tail.strip_prefix("](") {
            let Some((url, rest)) = target.split_once(')') else {
                break;
            };
            let image = prefix.strip_suffix('!');
            if (url.len() <= MAX_EXEMPT_ATTACHMENT_URL_BYTES
                && (url.starts_with("file:")
                    || url.starts_with("file_id:")
                    || url.starts_with("blob:")
                    || (image.is_some()
                        && (url.starts_with("http://") || url.starts_with("https://")))
                    || url.contains("/files/")))
                || (url.len() <= MAX_EXEMPT_DATA_IMAGE_BYTES && url.starts_with(DATA_IMAGE))
            {
                count += match image {
                    Some(text) => count_plain_chars(text),
                    None => count_plain_chars(prefix) + name.chars().count(),
                };
                remaining = rest;
                continue;
            }
        }
        count += count_plain_chars(prefix) + count_plain_chars(name) + 1;
        remaining = tail;
    }
    count + count_plain_chars(remaining)
}

const DATA_IMAGE: &str = "data:image/";

#[inline]
fn count_plain_chars(text: &str) -> usize {
    if text.len() < DATA_IMAGE.len() || !text.contains(DATA_IMAGE) {
        return text.chars().count();
    }
    count_inline_images(text)
}

fn count_inline_images(mut text: &str) -> usize {
    let mut count = 0;
    while let Some((prefix, data)) = text.split_once(DATA_IMAGE) {
        count += prefix.chars().count();
        let end = data
            .find([' ', '\t', '\n', '\r', ')', '"'])
            .unwrap_or(data.len());
        let (payload, rest) = data.split_at(end);
        if DATA_IMAGE.len() + payload.len() > MAX_EXEMPT_DATA_IMAGE_BYTES {
            count += DATA_IMAGE.len() + payload.chars().count();
        }
        text = rest;
    }
    count + text.chars().count()
}

/// Возвращает очищенный текст, сохраняя исходные пробелы.
///
/// # Errors
/// Отклоняет пустой текст и превышение лимита байтов или символов.
pub fn validate_message(content: &str) -> Result<String, &'static str> {
    if content.len() > MAX_RAW_MESSAGE_BYTES {
        return Err("Сообщение превышает допустимый размер в байтах");
    }

    let sanitized = sanitize_message(content);

    let trimmed = sanitized.trim();

    if trimmed.is_empty() {
        return Err("Сообщение не может быть пустым");
    }

    if count_typed_chars(trimmed) > MAX_MESSAGE_CHARS {
        return Err("Сообщение слишком длинное (максимум 16384 символов)");
    }

    Ok(sanitized)
}
