//! Chat scroll management, date dividers, viewport anchoring, and unread watermark persistence.

use gilvave_core::{
    dto::messages::MessageView,
    ids::{ChannelId, MessageId},
};

use crate::utils::to_local_datetime;

pub fn format_date_divider(date: time::Date) -> String {
    let month_str = match date.month() {
        time::Month::January => "января",
        time::Month::February => "февраля",
        time::Month::March => "марта",
        time::Month::April => "апреля",
        time::Month::May => "мая",
        time::Month::June => "июня",
        time::Month::July => "июля",
        time::Month::August => "августа",
        time::Month::September => "сентября",
        time::Month::October => "октября",
        time::Month::November => "ноября",
        time::Month::December => "декабря",
    };

    let weekday_str = match date.weekday() {
        time::Weekday::Monday => "понедельник",
        time::Weekday::Tuesday => "вторник",
        time::Weekday::Wednesday => "среда",
        time::Weekday::Thursday => "четверг",
        time::Weekday::Friday => "пятница",
        time::Weekday::Saturday => "суббота",
        time::Weekday::Sunday => "воскресенье",
    };

    let now = to_local_datetime(time::OffsetDateTime::now_utc());
    let today = now.date();
    let yesterday = (now - time::Duration::days(1)).date();

    if date == today {
        format!("Сегодня, {} {}", date.day(), month_str)
    } else if date == yesterday {
        format!("Вчера, {} {}", date.day(), month_str)
    } else if date.year() == today.year() {
        format!("{} {}, {}", date.day(), month_str, weekday_str)
    } else {
        format!("{} {} {} г.", date.day(), month_str, date.year())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadMarker {
    pub id: Option<MessageId>,
    pub created_at: Option<time::OffsetDateTime>,
}

impl ReadMarker {
    pub fn precedes(self, row: &MessageView) -> bool {
        self.created_at.is_some_and(|ts| {
            row.created_at > ts
                || (row.created_at == ts && self.id.is_some_and(|id| row.id.0 > id.0))
        })
    }
}

#[cfg(any(target_arch = "wasm32", test))]
fn parse_read_time(value: &str) -> Option<time::OffsetDateTime> {
    if let Some(nanos) = value.strip_prefix("ns:") {
        time::OffsetDateTime::from_unix_timestamp_nanos(nanos.parse().ok()?).ok()
    } else {
        // Earlier clients saved seconds.
        time::OffsetDateTime::from_unix_timestamp(value.parse().ok()?).ok()
    }
}

pub fn get_channel_last_read(channel_id: ChannelId) -> Option<ReadMarker> {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(Some(storage)) = window.local_storage()
    {
        let id_key = format!("gilvave_last_read_id_{channel_id}");
        let ts_key = format!("gilvave_last_read_ts_{channel_id}");
        let msg_id = storage
            .get_item(&id_key)
            .ok()
            .flatten()
            .and_then(|s| MessageId::try_from(s.as_str()).ok());
        let ts = storage
            .get_item(&ts_key)
            .ok()
            .flatten()
            .and_then(|s| parse_read_time(&s));
        if msg_id.is_some() || ts.is_some() {
            return Some(ReadMarker {
                id: msg_id,
                created_at: ts,
            });
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = channel_id;
    None
}

/// Сохранение отметки последнего прочитанного сообщения
pub fn save_channel_last_read(
    channel_id: ChannelId,
    message_id: MessageId,
    ts: time::OffsetDateTime,
) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(Some(storage)) = window.local_storage()
    {
        let id_key = format!("gilvave_last_read_id_{channel_id}");
        let ts_key = format!("gilvave_last_read_ts_{channel_id}");
        let _ = storage.set_item(&id_key, &message_id.to_string());
        let _ = storage.set_item(&ts_key, &format!("ns:{}", ts.unix_timestamp_nanos()));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (channel_id, message_id, ts);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SavedPosition {
    #[default]
    Bottom,
    Message {
        id: MessageId,
        offset: i32,
    },
}

pub fn save_channel_scroll_state(channel_id: ChannelId, position: SavedPosition) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(Some(storage)) = window.local_storage()
    {
        let at_bottom_key = format!("gilvave_scroll_at_bottom_{channel_id}");
        let anchor_id_key = format!("gilvave_scroll_anchor_id_{channel_id}");
        let anchor_offset_key = format!("gilvave_scroll_anchor_offset_{channel_id}");

        if let SavedPosition::Message { id, offset } = position {
            let _ = storage.set_item(&at_bottom_key, "false");
            let _ = storage.set_item(&anchor_id_key, &id.to_string());
            let _ = storage.set_item(&anchor_offset_key, &offset.to_string());
        } else {
            let _ = storage.set_item(&at_bottom_key, "true");
            let _ = storage.remove_item(&anchor_id_key);
            let _ = storage.remove_item(&anchor_offset_key);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (channel_id, position);
    }
}

pub fn get_channel_scroll_state(channel_id: ChannelId) -> SavedPosition {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(Some(storage)) = window.local_storage()
    {
        let at_bottom_key = format!("gilvave_scroll_at_bottom_{channel_id}");
        let anchor_id_key = format!("gilvave_scroll_anchor_id_{channel_id}");
        let anchor_offset_key = format!("gilvave_scroll_anchor_offset_{channel_id}");

        if storage.get_item(&at_bottom_key).ok().flatten().as_deref() != Some("false") {
            return SavedPosition::Bottom;
        }
        let Some(id) = storage
            .get_item(&anchor_id_key)
            .ok()
            .flatten()
            .and_then(|s| MessageId::try_from(s.as_str()).ok())
        else {
            return SavedPosition::Bottom;
        };

        let offset = storage
            .get_item(&anchor_offset_key)
            .ok()
            .flatten()
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);

        return SavedPosition::Message { id, offset };
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = channel_id;
    SavedPosition::Bottom
}

/// Определение верхнего видимого сообщения в области видимости контейнера
#[cfg(target_arch = "wasm32")]
pub fn find_top_visible_message(container: &web_sys::HtmlElement) -> (Option<MessageId>, i32) {
    let c_rect = container.get_bounding_client_rect();
    let threshold = c_rect.top() + 10.0;

    let rows = container.get_elements_by_class_name("message");
    let (mut left, mut right) = (0, rows.length());
    while left < right {
        let mid = left + (right - left) / 2;
        let Some(row) = rows.item(mid) else {
            return (None, 0);
        };
        if row.get_bounding_client_rect().bottom() <= threshold {
            left = mid + 1;
        } else {
            right = mid;
        }
    }
    let Some(el) = rows.item(left) else {
        return (None, 0);
    };
    let id = el
        .get_attribute("data-message-id")
        .and_then(|s| s.parse().ok());
    // Round the same content coordinate on save and restore, even for half-pixel rows.
    let scroll = container.scroll_top();
    let top = f64::from(scroll) + (el.get_bounding_client_rect().top() - c_rect.top());
    let offset = scroll - top.round() as i32;
    (id, offset)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn find_top_visible_message(_container: &web_sys::HtmlElement) -> (Option<MessageId>, i32) {
    (None, 0)
}

/// Вычисление первого непрочитанного сообщения на основе сохраненного водяного знака
pub fn determine_unread_marker_fn(
    saved: Option<ReadMarker>,
    msgs: &[MessageView],
) -> Option<MessageId> {
    let saved = saved?;
    let confirmed = &msgs[..msgs.partition_point(|m| m.delivery.is_confirmed())];
    if let Some(id) = saved.id
        && let Some(index) = confirmed.iter().position(|m| m.id == id)
    {
        return confirmed.get(index + 1).map(|m| m.id);
    }
    let index = confirmed.partition_point(|m| !saved.precedes(m));
    confirmed.get(index).map(|m| m.id)
}

/// Целевая позиция скролла при входе в канал
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelScrollAnchor {
    /// Самый низ (последние сообщения)
    Bottom,
    /// Плашка «Непрочитанные сообщения»
    UnreadMarker(MessageId),
    /// Конкретное сообщение, на котором пользователь остановился при чтении истории
    Message { message_id: MessageId, offset: i32 },
}

/// Чистая логика определения целевой позиции скролла
pub fn determine_target_scroll_pure(
    scroll_state: SavedPosition,
    saved_last_read: Option<ReadMarker>,
    messages: &[MessageView],
) -> (ChannelScrollAnchor, Option<MessageId>) {
    let unread_marker = determine_unread_marker_fn(saved_last_read, messages);

    // Сценарий 3: Пользователь пролистал вверх для чтения истории и вышел
    // Возвращаем в то же самое место независимо от прихода новых сообщений внизу
    if let SavedPosition::Message { id, offset } = scroll_state
        && messages.iter().any(|m| m.id == id)
    {
        return (
            ChannelScrollAnchor::Message {
                message_id: id,
                offset,
            },
            unread_marker,
        );
    }

    // Сценарий 2: Пользователь был в самом низу, но пришли новые сообщения
    // Позиционируем на плашку «Непрочитанные сообщения»
    if let Some(unread_id) = unread_marker {
        return (
            ChannelScrollAnchor::UnreadMarker(unread_id),
            Some(unread_id),
        );
    }

    // Сценарий 1: Пользователь видел последние сообщения (был внизу и новых нет)
    // Либо первый заход в канал без истории
    (ChannelScrollAnchor::Bottom, None)
}

/// Непосредственное применение позиции скролла к HTML-контейнеру
#[cfg(target_arch = "wasm32")]
pub fn apply_channel_scroll_anchor(
    container: &web_sys::HtmlElement,
    anchor: &ChannelScrollAnchor,
) -> bool {
    let c_rect = container.get_bounding_client_rect();
    let current_scroll_top = container.scroll_top();

    match anchor {
        ChannelScrollAnchor::Bottom => {
            let sh = container.scroll_height();
            let ch = container.client_height();
            let target = (sh - ch).max(0);
            container.set_scroll_top(target);
            true
        }
        ChannelScrollAnchor::UnreadMarker(unread_id) => {
            let selector = format!("[data-unread-marker='{unread_id}']");
            if let Ok(Some(marker_el)) = container.query_selector(&selector) {
                let m_rect = marker_el.get_bounding_client_rect();
                let diff = m_rect.top() - c_rect.top();
                let target = (current_scroll_top as f64 + diff - 50.0).max(0.0);
                let target = target.round() as i32;
                container.set_scroll_top(target);
                container.scroll_top().abs_diff(target) <= 1
            } else {
                false
            }
        }
        ChannelScrollAnchor::Message { message_id, offset } => {
            let selector = format!(".message[data-message-id='{message_id}']");
            if let Ok(Some(msg_el)) = container.query_selector(&selector) {
                let el_rect = msg_el.get_bounding_client_rect();
                let diff = el_rect.top() - c_rect.top();
                let target = (current_scroll_top as f64 + diff + (*offset as f64)).max(0.0);
                let target = target.round() as i32;
                container.set_scroll_top(target);
                // The window may not contain enough rows below a saved message on a tall screen.
                container.scroll_top().abs_diff(target) <= 1
            } else {
                false
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub fn apply_channel_scroll_anchor(
    _container: &web_sys::HtmlElement,
    _anchor: &ChannelScrollAnchor,
) -> bool {
    true
}

#[allow(dead_code)]
pub fn scroll_to_bottom(container: &web_sys::HtmlElement) {
    #[cfg(target_arch = "wasm32")]
    container.set_scroll_top(container.scroll_height());
    #[cfg(not(target_arch = "wasm32"))]
    let _ = container;
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mock_message(id: MessageId, ts: i64) -> MessageView {
        MessageView {
            id,
            channel_id: ChannelId::nil(),
            author_id: None,
            author_name: "test_user".to_string(),
            content: "hello".to_string(),
            edited: false,
            reply_to_id: None,
            forwarded_from: None,
            created_at: time::OffsetDateTime::from_unix_timestamp(ts).unwrap(),
            delivery: Default::default(),
        }
    }

    fn marker(m: &MessageView) -> ReadMarker {
        ReadMarker {
            id: Some(m.id),
            created_at: Some(m.created_at),
        }
    }

    #[test]
    fn deleted_read_anchor_uses_time_and_id_and_ignores_local_rows() {
        let row = |i| mock_message(MessageId(gilvave_core::uuid::Uuid::from_u128(i)), 500);
        let mut local = row(5);
        local.delivery = gilvave_core::dto::messages::Delivery::AwaitingAck;
        let rows = [row(1), row(3), local];
        assert_eq!(
            determine_unread_marker_fn(Some(marker(&row(2))), &rows),
            Some(row(3).id)
        );
        assert_eq!(
            determine_unread_marker_fn(Some(marker(&row(3))), &rows),
            None
        );
        assert_eq!(parse_read_time("500"), Some(row(1).created_at));
        assert_eq!(
            parse_read_time("ns:500000000100"),
            Some(row(1).created_at + time::Duration::nanoseconds(100))
        );
        assert_eq!(parse_read_time("ns:invalid"), None);
    }

    #[test]
    fn test_scenario_1_user_at_bottom_no_unreads_stays_at_bottom() {
        let m1 = mock_message(MessageId::new(), 100);
        let m2 = mock_message(MessageId::new(), 200);
        let msgs = vec![m1.clone(), m2.clone()];

        // Saved read watermark = m2 (latest message)
        let saved_read = Some(marker(&m2));
        // Saved scroll state = at_bottom true
        let scroll_state = SavedPosition::Bottom;

        let (target, unread) = determine_target_scroll_pure(scroll_state, saved_read, &msgs);
        assert_eq!(target, ChannelScrollAnchor::Bottom);
        assert_eq!(unread, None);
    }

    #[test]
    fn test_scenario_2_user_at_bottom_new_messages_arrived_anchors_to_unread() {
        let m1 = mock_message(MessageId::new(), 100);
        let m2 = mock_message(MessageId::new(), 200);
        let m3 = mock_message(MessageId::new(), 300);
        let msgs = vec![m1.clone(), m2.clone(), m3.clone()];

        // Saved read watermark = m1 (user read up to m1)
        let saved_read = Some(marker(&m1));
        // Saved scroll state = was at bottom before m2 and m3 arrived
        let scroll_state = SavedPosition::Bottom;

        let (target, unread) = determine_target_scroll_pure(scroll_state, saved_read, &msgs);
        assert_eq!(target, ChannelScrollAnchor::UnreadMarker(m2.id));
        assert_eq!(unread, Some(m2.id));
    }

    #[test]
    fn test_scenario_3_user_scrolled_up_returns_to_exact_message() {
        let m1 = mock_message(MessageId::new(), 100);
        let m2 = mock_message(MessageId::new(), 200);
        let m3 = mock_message(MessageId::new(), 300);
        let msgs = vec![m1.clone(), m2.clone(), m3.clone()];

        // User scrolled up to m1 with 25px offset
        let scroll_state = SavedPosition::Message {
            id: m1.id,
            offset: 25,
        };
        // Even if new messages m2, m3 arrived
        let saved_read = Some(marker(&m1));

        let (target, unread) = determine_target_scroll_pure(scroll_state, saved_read, &msgs);
        assert_eq!(
            target,
            ChannelScrollAnchor::Message {
                message_id: m1.id,
                offset: 25,
            }
        );
        assert_eq!(unread, Some(m2.id));
    }

    #[test]
    fn test_initial_visit_empty_history_defaults_to_bottom() {
        let msgs: Vec<MessageView> = vec![];
        let scroll_state = SavedPosition::Bottom;
        let saved_read = None;

        let (target, unread) = determine_target_scroll_pure(scroll_state, saved_read, &msgs);
        assert_eq!(target, ChannelScrollAnchor::Bottom);
        assert_eq!(unread, None);
    }
}
