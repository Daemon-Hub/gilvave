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
pub fn sanitize_message(content: &str) -> String {
    let bytes = content.as_bytes();
    let is_all_ascii = {
        let (chunks, rem) = bytes.as_chunks::<8>();
        let mut has_high = false;
        for chunk in chunks {
            let word = u64::from_le_bytes(*chunk);
            if (word & 0x8080_8080_8080_8080) != 0 {
                has_high = true;
                break;
            }
        }
        if !has_high {
            for &b in rem {
                if b >= 0x80 {
                    has_high = true;
                    break;
                }
            }
        }
        !has_high
    };

    if is_all_ascii {
        return content.to_string();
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

/// Подсчитывает количество реальных напечатанных пользователем символов в сообщении,
/// исключая технические URL вложений (data-URL, S3-ссылки, file-ID).
pub fn count_typed_chars(content: &str) -> usize {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut count = 0;
    let mut i = 0;

    while i < len {
        // Проверяем начало изображения ![alt](url)
        if bytes[i] == b'!' && i + 1 < len && bytes[i + 1] == b'[' {
            let mut j = i + 2;
            while j < len && bytes[j] != b']' {
                j += 1;
            }
            if j < len && bytes[j] == b']' && j + 1 < len && bytes[j + 1] == b'(' {
                let mut k = j + 2;
                while k < len && bytes[k] != b')' {
                    k += 1;
                }
                if k < len && bytes[k] == b')' {
                    let link_target = &bytes[j + 2..k];
                    let is_data_img = link_target.starts_with(b"data:image/")
                        && link_target.len() <= MAX_EXEMPT_DATA_IMAGE_BYTES;
                    let is_attachment_target = is_data_img
                        || (link_target.len() <= MAX_EXEMPT_ATTACHMENT_URL_BYTES
                            && (link_target.starts_with(b"file:")
                                || link_target.starts_with(b"file_id:")
                                || link_target.starts_with(b"blob:")
                                || link_target.starts_with(b"/files/")
                                || link_target.starts_with(b"http://")
                                || link_target.starts_with(b"https://")
                                || link_target.windows(7).any(|w| w == b"/files/")));
                    if is_attachment_target {
                        // Изображения-вложения не считаются за напечатанный текст
                        i = k + 1;
                        continue;
                    }
                }
            }
        }

        // Проверяем ссылку на файл [name](file:id) или [name](url)
        if bytes[i] == b'[' {
            let mut j = i + 1;
            while j < len && bytes[j] != b']' {
                j += 1;
            }
            if j < len && bytes[j] == b']' && j + 1 < len && bytes[j + 1] == b'(' {
                let mut k = j + 2;
                while k < len && bytes[k] != b')' {
                    k += 1;
                }
                if k < len && bytes[k] == b')' {
                    let link_target = &bytes[j + 2..k];
                    let is_data_img = link_target.starts_with(b"data:image/")
                        && link_target.len() <= MAX_EXEMPT_DATA_IMAGE_BYTES;
                    if is_data_img
                        || (link_target.len() <= MAX_EXEMPT_ATTACHMENT_URL_BYTES
                            && (link_target.starts_with(b"file:")
                                || link_target.starts_with(b"file_id:")
                                || link_target.starts_with(b"blob:")
                                || link_target.windows(7).any(|w| w == b"/files/")))
                    {
                        // Учитываем видимое имя файла [name], но пропускаем технический URL вложения
                        let name_bytes = &bytes[i + 1..j];
                        for &b in name_bytes {
                            if (b & 0xC0) != 0x80 {
                                count += 1;
                            }
                        }
                        i = k + 1;
                        continue;
                    }
                }
            }
        }

        // Проверяем прямые data:image/... URL ограниченной длины
        if i + 11 <= len && &bytes[i..i + 11] == b"data:image/" {
            let start = i;
            while i < len
                && i - start <= MAX_EXEMPT_DATA_IMAGE_BYTES
                && bytes[i] != b' '
                && bytes[i] != b'\t'
                && bytes[i] != b'\n'
                && bytes[i] != b'\r'
                && bytes[i] != b')'
                && bytes[i] != b'"'
            {
                i += 1;
            }
            if i - start <= MAX_EXEMPT_DATA_IMAGE_BYTES {
                continue;
            }
            i = start;
        }

        // SWAR fast-path: scan 8 bytes of plain ASCII text in a single step
        if let Some(chunk) = bytes.get(i..i + 8)
            && let Ok(arr) = <[u8; 8]>::try_from(chunk)
        {
            let word = u64::from_le_bytes(arr);
            let has_high_bit = (word & 0x8080_8080_8080_8080) != 0;

            let xor_excl = word ^ 0x2121_2121_2121_2121;
            let has_excl =
                (xor_excl.wrapping_sub(0x0101_0101_0101_0101) & !xor_excl & 0x8080_8080_8080_8080)
                    != 0;

            let xor_brack = word ^ 0x5B5B_5B5B_5B5B_5B5B;
            let has_brack = (xor_brack.wrapping_sub(0x0101_0101_0101_0101)
                & !xor_brack
                & 0x8080_8080_8080_8080)
                != 0;

            let xor_d = word ^ 0x6464_6464_6464_6464;
            let has_d =
                (xor_d.wrapping_sub(0x0101_0101_0101_0101) & !xor_d & 0x8080_8080_8080_8080) != 0;

            if !has_high_bit && !has_excl && !has_brack && !has_d {
                count += 8;
                i += 8;
                continue;
            }
        }

        if (bytes[i] & 0xC0) != 0x80 {
            count += 1;
        }
        i += 1;
    }

    count
}

/// Валидирует содержимое сообщения чата:
/// - Отклоняет слишком большие payload в байтах до разбора
/// - Очищает от вредоносных эксплойтов Unicode
/// - Отклоняет визуально пустые сообщения (состоящие только из пробелов или удалённых скрытых символов)
/// - Ограничивает максимальную длину напечатанного сообщения (не более 16384 символов)
pub fn validate_message(content: &str) -> Result<String, &'static str> {
    if content.len() > MAX_RAW_MESSAGE_BYTES {
        return Err("Сообщение превышает допустимый размер в байтах");
    }

    let sanitized = sanitize_message(content);
    if sanitized.len() > MAX_RAW_MESSAGE_BYTES {
        return Err("Сообщение превышает допустимый размер в байтах");
    }

    let trimmed = sanitized.trim();

    if trimmed.is_empty() {
        return Err("Сообщение не может быть пустым");
    }

    if count_typed_chars(trimmed) > MAX_MESSAGE_CHARS {
        return Err("Сообщение слишком длинное (максимум 16384 символов)");
    }

    Ok(sanitized)
}
