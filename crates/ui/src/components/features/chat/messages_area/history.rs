//! A contiguous, chronological window. Local sends always follow confirmed rows.
use std::collections::{HashMap, HashSet};

use gilvave_core::{
    dto::{
        command::CachedHistory,
        messages::{Delivery, MessageView},
        ws::HistoryPosition,
    },
    ids::{ChannelId, MessageId},
    uuid::Uuid,
};
use time::OffsetDateTime;

pub(super) const WINDOW_SIZE: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub channel_id: ChannelId,
    pub id: Uuid,
    pub position: HistoryPosition,
}

#[derive(Default, Debug)]
pub(super) enum Load {
    #[default]
    Idle,
    Loading(Request),
    Failed(HistoryPosition),
}

#[derive(Default, Debug)]
pub(super) struct History {
    pub load: Load,
    pub older: bool,
    pub newer: bool,
    // Events delivered after the request take precedence over its snapshot.
    changed: HashSet<MessageId>,
    edits: HashMap<MessageId, MessageView>,
    tail_advanced: bool,
}

fn key(m: &MessageView) -> (OffsetDateTime, Uuid) {
    (m.created_at, m.id.0)
}

fn confirmed(m: &MessageView) -> bool {
    m.delivery.is_confirmed()
}

pub(super) fn last_confirmed(list: &[MessageView]) -> Option<&MessageView> {
    list.iter().rev().find(|m| confirmed(m))
}

impl History {
    pub fn begin(&mut self, channel_id: ChannelId, position: HistoryPosition) -> Request {
        let request = Request {
            channel_id,
            id: Uuid::new_v4(),
            position,
        };
        self.changed.clear();
        self.edits.clear();
        self.tail_advanced = false;
        self.load = Load::Loading(request);
        request
    }

    pub fn pending(&self, channel_id: ChannelId, id: Uuid) -> Option<HistoryPosition> {
        match self.load {
            Load::Loading(request) if request.channel_id == channel_id && request.id == id => {
                Some(request.position)
            }
            _ => None,
        }
    }

    pub fn removed(&self, rows: &[MessageView], id: MessageId) -> bool {
        self.changed.contains(&id) && !rows.iter().any(|m| m.id == id)
    }

    pub fn cancel(&mut self) {
        self.load = Load::Idle;
        self.changed.clear();
        self.edits.clear();
        self.tail_advanced = false;
    }

    pub fn fail(&mut self, channel_id: ChannelId, id: Uuid) {
        if let Some(position) = self.pending(channel_id, id) {
            self.load = Load::Failed(position);
            self.changed.clear();
            self.edits.clear();
        }
    }

    pub fn edit(&mut self, list: &mut [MessageView], updated: MessageView) {
        if let Some(target) = list.iter_mut().find(|m| m.id == updated.id) {
            self.changed(updated.id);
            *target = updated;
        } else if matches!(self.load, Load::Loading(_)) {
            self.edits.insert(updated.id, updated);
        }
    }

    pub fn delete(&mut self, list: &mut Vec<MessageView>, id: MessageId) {
        self.changed(id);
        self.edits.remove(&id);
        list.retain(|m| m.id != id);
    }

    fn changed(&mut self, id: MessageId) {
        if matches!(self.load, Load::Loading(_)) {
            self.changed.insert(id);
        }
    }

    pub fn next(&self, list: &[MessageView], top: bool, bottom: bool) -> Option<HistoryPosition> {
        if !matches!(self.load, Load::Idle) {
            return None;
        }
        if top && self.older {
            let first = list.first().filter(|m| confirmed(m))?;
            return Some(HistoryPosition::Before(first.created_at, first.id));
        }
        if bottom && self.newer {
            let last = last_confirmed(list)?;
            return Some(HistoryPosition::After(last.created_at, last.id));
        }
        None
    }

    pub fn accepts(
        &self,
        channel: ChannelId,
        request_id: Uuid,
        page: &[MessageView],
        has_more: bool,
    ) -> Option<HistoryPosition> {
        let position = self.pending(channel, request_id)?;
        let ordered = page.windows(2).all(|pair| match position {
            HistoryPosition::After(..) => key(&pair[0]) < key(&pair[1]),
            _ => key(&pair[0]) > key(&pair[1]),
        });
        let inside = page.iter().all(|m| {
            m.channel_id == channel
                && confirmed(m)
                && match position {
                    HistoryPosition::Latest | HistoryPosition::Around(_) => true,
                    HistoryPosition::Before(ts, id) => key(m) < (ts, id.0),
                    HistoryPosition::After(ts, id) => key(m) > (ts, id.0),
                }
        });
        (ordered && inside && (!has_more || !page.is_empty())).then_some(position)
    }

    pub fn accepts_cache(&self, position: CachedHistory, cached: &[MessageView]) -> bool {
        let requested = match self.load {
            Load::Loading(r) => r.position,
            Load::Failed(p) => p,
            Load::Idle => return false,
        };
        match (position, requested) {
            (CachedHistory::Latest, HistoryPosition::Latest) => true,
            (CachedHistory::Around(id), HistoryPosition::Around(anchor)) => {
                id == anchor && cached.iter().any(|m| m.id == id && confirmed(m))
            }
            _ => false,
        }
    }

    pub fn show_cache(&self, list: &mut Vec<MessageView>, mut cached: Vec<MessageView>) {
        cached.retain(|m| confirmed(m) && !self.changed.contains(&m.id));
        for row in &mut cached {
            if let Some(edit) = self.edits.get(&row.id) {
                row.clone_from(edit);
            }
        }
        merge(list, cached);
    }

    pub fn apply(
        &mut self,
        list: &mut Vec<MessageView>,
        position: HistoryPosition,
        mut page: Vec<MessageView>,
        has_more: bool,
        has_newer: bool,
    ) {
        // A stale cache and the server page can be separated by an arbitrary gap.
        // Only the server's contiguous range is safe to use for the next cursor.
        if matches!(
            position,
            HistoryPosition::Latest | HistoryPosition::Around(_)
        ) {
            self.newer = has_newer || self.tail_advanced;
            let bounds = page.last().zip(page.first()).map(|(a, b)| (key(a), key(b)));
            // A live event at the tail must not become a cursor for an older window.
            list.retain(|m| {
                !confirmed(m)
                    || (self.changed.contains(&m.id)
                        && bounds.is_none_or(|(lo, hi)| {
                            (!has_more || key(m) >= lo) && (!self.newer || key(m) <= hi)
                        }))
            });
        }
        page.retain(|m| !self.changed.contains(&m.id));
        for row in &mut page {
            if let Some(edit) = self.edits.remove(&row.id) {
                *row = edit;
            }
        }
        if matches!(position, HistoryPosition::After(..)) {
            self.newer = has_more || self.tail_advanced;
        } else {
            page.reverse();
            self.older = has_more;
        }
        merge(list, page);
        let len = list.partition_point(confirmed);
        if len > WINDOW_SIZE {
            if matches!(position, HistoryPosition::Before(..)) {
                list.drain(WINDOW_SIZE..len);
                self.newer = true;
            } else {
                list.drain(..len - WINDOW_SIZE);
                self.older = true;
            }
        }
        self.cancel();
    }

    pub fn insert_live(&mut self, list: &mut Vec<MessageView>, msg: MessageView, follow: bool) {
        let confirmed_len = list.partition_point(confirmed);
        let index = match list[..confirmed_len].binary_search_by_key(&key(&msg), key) {
            Ok(_) => return,
            Err(i) => i,
        };
        // Jumping across an unloaded tail would skip all the messages in between.
        if index == confirmed_len && (self.newer || (!follow && confirmed_len >= WINDOW_SIZE)) {
            self.newer = true;
            self.tail_advanced = true;
            return;
        }
        self.changed(msg.id);
        list.insert(index, msg);
        if confirmed_len >= WINDOW_SIZE {
            if follow {
                list.remove(0);
                self.older = true;
            } else {
                list.remove(confirmed_len);
                self.newer = true;
            }
        }
    }

    pub fn acknowledge(
        &mut self,
        list: &mut Vec<MessageView>,
        client_id: MessageId,
        id: MessageId,
        created_at: OffsetDateTime,
    ) -> bool {
        let Some(index) = list
            .iter()
            .position(|m| m.id == client_id && m.delivery.accepts_result())
        else {
            return false;
        };
        let mut msg = list.remove(index);
        msg.id = id;
        msg.created_at = created_at;
        msg.delivery = Delivery::Confirmed;
        self.insert_live(list, msg, true);
        true
    }
}

/// Cache the reconciled rows inside the server's bounds, including any newer edits.
/// SQLite may delete gaps only in this contiguous slice, never beyond either cursor.
pub(super) struct PageRange {
    lower: (OffsetDateTime, Uuid),
    upper: (OffsetDateTime, Uuid),
}

impl PageRange {
    pub fn from_page(page: &[MessageView]) -> Option<Self> {
        let a = key(page.first()?);
        let b = key(page.last()?);
        Some(Self {
            lower: a.min(b),
            upper: a.max(b),
        })
    }

    pub fn rows<'a>(&self, rows: &'a [MessageView]) -> &'a [MessageView] {
        let confirmed = &rows[..rows.partition_point(confirmed)];
        let start = confirmed.partition_point(|m| key(m) < self.lower);
        let end = confirmed.partition_point(|m| key(m) <= self.upper);
        &confirmed[start..end]
    }
}

/// Both inputs are sorted. The common append path never moves the existing rows.
fn merge(list: &mut Vec<MessageView>, mut page: Vec<MessageView>) {
    if page.is_empty() {
        return;
    }
    let end = list.partition_point(confirmed);
    if end == 0 || key(&page[0]) > key(&list[end - 1]) {
        if end == list.len() {
            list.append(&mut page);
        } else {
            list.splice(end..end, page);
        }
    } else if page.last().is_some_and(|last| key(last) < key(&list[0])) {
        list.splice(..0, page);
    } else {
        // The cache or a live delivery may overlap the requested page.
        let mut merged = Vec::with_capacity(list.len() + page.len());
        let mut rows = page.into_iter().peekable();
        for item in list.drain(..) {
            while let Some(row) = rows.next_if(|m| !confirmed(&item) || key(m) < key(&item)) {
                merged.push(row);
            }
            if rows.peek().is_some_and(|m| m.id == item.id) {
                rows.next();
            }
            merged.push(item);
        }
        merged.extend(rows);
        *list = merged;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gilvave_core::ids::UserId;

    fn message(content: &str) -> MessageView {
        MessageView {
            id: MessageId::new(),
            channel_id: ChannelId::new(),
            author_id: Some(UserId::new()),
            author_name: "Alice".into(),
            content: content.into(),
            edited: false,
            reply_to_id: None,
            forwarded_from: None,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            delivery: Delivery::Confirmed,
        }
    }

    #[test]
    fn incoming_message_preserves_pending_sends() {
        let mut pending = message("uploading");
        pending.delivery = Delivery::AwaitingAck;
        let mut incoming = message("hello");
        incoming.channel_id = pending.channel_id;
        let mut list = vec![pending.clone()];
        let mut history = History::default();
        history.insert_live(&mut list, incoming.clone(), false);
        history.insert_live(&mut list, incoming.clone(), false);
        assert_eq!(list, [incoming, pending]);
    }

    #[test]
    fn out_of_order_confirmation_replaces_only_its_own_pending_send() {
        let mut first = message("first");
        first.delivery = Delivery::AwaitingAck;
        let second = MessageView {
            id: MessageId::new(),
            content: "second".into(),
            ..first.clone()
        };
        let confirmed = MessageView {
            id: MessageId::new(),
            delivery: Delivery::Confirmed,
            ..second.clone()
        };
        let mut list = vec![first.clone(), second.clone()];
        let mut history = History::default();
        history.acknowledge(&mut list, second.id, confirmed.id, confirmed.created_at);
        history.insert_live(&mut list, confirmed.clone(), true);
        assert_eq!(list, [confirmed, first]);
    }

    fn row(i: usize) -> MessageView {
        MessageView {
            id: MessageId(Uuid::from_u128(i as u128)),
            channel_id: ChannelId::nil(),
            ..message("duplicate content")
        }
    }

    #[test]
    fn identical_sends_and_broadcast_before_confirmation_do_not_duplicate() {
        let mut history = History::default();
        let first = MessageView {
            delivery: Delivery::AwaitingAck,
            ..row(1)
        };
        let second = MessageView {
            id: row(2).id,
            ..first.clone()
        };
        let mut list = vec![first.clone(), second.clone()];
        let delivered = row(3);
        history.insert_live(&mut list, delivered.clone(), true);
        history.acknowledge(&mut list, second.id, delivered.id, delivered.created_at);
        history.acknowledge(&mut list, second.id, delivered.id, delivered.created_at);
        assert_eq!(list, [delivered, first]);
    }

    #[test]
    fn stale_and_mixed_pages_cannot_finish_another_request() {
        let mut history = History::default();
        let channel = ChannelId::nil();
        let prior = history.begin(channel, HistoryPosition::Latest);
        let next = history.begin(channel, HistoryPosition::Latest);
        assert!(history.accepts(channel, prior.id, &[], false).is_none());
        assert!(
            history
                .accepts(ChannelId::new(), next.id, &[], false)
                .is_none()
        );
        assert!(
            history
                .accepts(channel, next.id, &[message("different channel")], false)
                .is_none()
        );
        assert!(
            history
                .accepts(channel, next.id, &[row(2), row(3)], true)
                .is_none()
        );
        assert!(history.accepts(channel, next.id, &[], true).is_none());
        history.fail(channel, prior.id);
        assert_eq!(
            history.accepts(channel, next.id, &[], false),
            Some(HistoryPosition::Latest)
        );
        history.fail(channel, next.id);
        assert!(matches!(
            history.load,
            Load::Failed(HistoryPosition::Latest)
        ));
    }

    #[test]
    fn replacing_cache_retains_live_events_local_sends_and_deletions() {
        let mut history = History::default();
        history.begin(ChannelId::nil(), HistoryPosition::Latest);
        let mut list = vec![MessageView {
            delivery: Delivery::AwaitingAck,
            ..row(7)
        }];
        history.insert_live(&mut list, row(6), true);
        history.changed(row(4).id);
        history.show_cache(&mut list, vec![row(1), row(4), row(6)]);
        history.apply(
            &mut list,
            HistoryPosition::Latest,
            vec![row(5), row(4), row(3)],
            true,
            false,
        );
        assert_eq!(ids(&list), [3, 5, 6, 7]);
        assert!(history.older);
        assert!(!history.newer);
    }

    fn ids(rows: &[MessageView]) -> Vec<u128> {
        rows.iter().map(|m| m.id.0.as_u128()).collect()
    }

    #[test]
    fn around_accepts_only_its_own_preview_and_preserves_both_boundaries() {
        let mut history = History::default();
        let position = HistoryPosition::Around(row(20).id);
        let request = history.begin(ChannelId::nil(), position);
        let cache = CachedHistory::Around(row(20).id);
        let mut list = Vec::new();
        let preview = (10..=30).map(row).collect::<Vec<_>>();
        assert!(!history.accepts_cache(cache, &[row(200)]));
        assert!(!history.accepts_cache(CachedHistory::Latest, &preview));
        assert!(history.accepts_cache(cache, &preview));
        history.show_cache(&mut list, preview);
        history.insert_live(&mut list, row(100), false);
        let page = (15..25).rev().map(row).collect::<Vec<_>>();
        assert_eq!(
            history.accepts(ChannelId::nil(), request.id, &page, true),
            Some(position)
        );
        history.apply(&mut list, position, page, true, true);
        assert!(!history.accepts_cache(cache, &list));
        assert_eq!(ids(&list), (15..25).collect::<Vec<_>>());
        assert_eq!(
            history.next(&list, true, false),
            Some(HistoryPosition::Before(
                OffsetDateTime::UNIX_EPOCH,
                row(15).id
            ))
        );
        assert_eq!(
            history.next(&list, false, true),
            Some(HistoryPosition::After(
                OffsetDateTime::UNIX_EPOCH,
                row(24).id
            ))
        );
    }

    #[test]
    fn reconciled_cache_excludes_pending_and_deleted_rows_and_keeps_last_edit() {
        let mut history = History::default();
        let position = HistoryPosition::Before(OffsetDateTime::UNIX_EPOCH, row(11).id);
        history.begin(ChannelId::nil(), position);
        let mut list = vec![
            row(11),
            MessageView {
                delivery: Delivery::AwaitingAck,
                ..row(101)
            },
        ];
        let page = (5..=10).rev().map(row).collect::<Vec<_>>();
        let Some(range) = PageRange::from_page(&page) else {
            panic!("missing bounds");
        };
        history.edit(
            &mut list,
            MessageView {
                content: "first".into(),
                ..row(7)
            },
        );
        history.edit(
            &mut list,
            MessageView {
                content: "second".into(),
                ..row(7)
            },
        );
        history.edit(&mut list, row(8));
        history.delete(&mut list, row(8).id);
        history.delete(&mut list, row(5).id);
        assert!(history.removed(&list, row(8).id));
        history.apply(&mut list, position, page, true, false);
        let cached = range.rows(&list);
        assert_eq!(ids(cached), [6, 7, 9, 10]);
        assert_eq!(cached[1].content, "second");
        assert_eq!(ids(&list), [6, 7, 9, 10, 11, 101]);
    }

    #[test]
    fn canceled_history_cannot_repopulate_a_cleared_channel() {
        let mut history = History::default();
        let channel = ChannelId::nil();
        let r = history.begin(channel, HistoryPosition::Latest);
        history.cancel();
        assert_eq!(history.accepts(channel, r.id, &[row(3)], false), None);
        assert!(!history.accepts_cache(CachedHistory::Latest, &[row(3)]));
    }

    #[test]
    fn thousands_of_equal_timestamps_can_be_traversed_in_both_directions() {
        const TOTAL: usize = 3200;
        let channel = ChannelId::nil();
        let mut history = History::default();
        let mut list = Vec::new();
        let mut position = HistoryPosition::Latest;
        let mut before = TOTAL + 1;
        loop {
            let request = history.begin(channel, position);
            assert!(history.next(&list, true, false).is_none());
            let start = before.saturating_sub(40).max(1);
            let page: Vec<_> = (start..before).rev().map(row).collect();
            assert_eq!(
                history.accepts(channel, request.id, &page, start > 1),
                Some(position)
            );
            history.apply(&mut list, position, page, start > 1, false);
            assert!(list.len() <= WINDOW_SIZE);
            assert_eq!(
                ids(&list),
                (start as u128..(start + list.len()) as u128).collect::<Vec<_>>()
            );
            let Some(next) = history.next(&list, true, false) else {
                break;
            };
            assert_eq!(
                next,
                HistoryPosition::Before(OffsetDateTime::UNIX_EPOCH, row(start).id)
            );
            position = next;
            before = start;
        }
        assert_eq!(list[0].id, row(1).id);
        history.insert_live(&mut list, row(TOTAL + 1), false);
        assert_eq!(list.last().map(|m| m.id), Some(row(WINDOW_SIZE).id));
        let mut last = WINDOW_SIZE;
        while let Some(after) = history.next(&list, false, true) {
            assert_eq!(
                after,
                HistoryPosition::After(OffsetDateTime::UNIX_EPOCH, row(last).id)
            );
            let request = history.begin(channel, after);
            let end = (last + 40).min(TOTAL + 1);
            let page: Vec<_> = (last + 1..=end).map(row).collect();
            assert_eq!(
                history.accepts(channel, request.id, &page, end < TOTAL + 1),
                Some(after)
            );
            history.apply(&mut list, after, page, end < TOTAL + 1, false);
            assert_eq!(
                ids(&list),
                ((end - WINDOW_SIZE + 1) as u128..=end as u128).collect::<Vec<_>>()
            );
            last = end;
        }
        assert_eq!(last, TOTAL + 1);
    }

    #[test]
    fn pending_and_failed_messages_are_never_network_cursors() {
        let history = History {
            older: true,
            newer: true,
            ..History::default()
        };
        let list = [
            row(3),
            MessageView {
                delivery: Delivery::AwaitingAck,
                ..row(4)
            },
            MessageView {
                delivery: Delivery::Rejected,
                ..row(5)
            },
        ];
        assert_eq!(
            history.next(&list, false, true),
            Some(HistoryPosition::After(
                OffsetDateTime::UNIX_EPOCH,
                row(3).id
            ))
        );
        assert_eq!(history.next(&list[1..], true, true), None);
    }
}
