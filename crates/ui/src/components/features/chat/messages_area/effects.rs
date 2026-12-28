use futures_util::StreamExt;
use gloo_timers::callback::Timeout;
use sycamore::{futures::spawn_local_scoped, prelude::*, web::queue_microtask};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlElement;

use crate::{
    cache::CacheService,
    components::common::{ChannelContext, UiModalContext},
    gateway::{
        handler::{ChatEvent, ConnectionEvent, subscribe_chat_events},
        service::WsService,
    },
    utils::is_tauri,
};
use gilvave_core::{
    dto::{
        command::CachedHistory,
        messages::{Delivery, MessageView},
        servers::channels::ChannelType,
        ws::HistoryPosition,
    },
    ids::{ChannelId, MessageId},
    uuid::Uuid,
};

use super::super::chat_scroll::{
    ChannelScrollAnchor, ReadMarker, SavedPosition, apply_channel_scroll_anchor,
    determine_target_scroll_pure, find_top_visible_message, get_channel_last_read,
    get_channel_scroll_state, save_channel_last_read, save_channel_scroll_state,
};
use super::history::{History, Load, PageRange, Request, last_confirmed};

#[derive(Clone, Copy)]
pub(super) enum Restore {
    Open(SavedPosition),
    Reply(MessageId),
}

const SCROLL_SETTLE_MS: u32 = 140;

pub(super) struct PendingPosition {
    due: f64,
    timer: Timeout,
}

fn remaining_delay(due: f64, now: f64) -> Option<u32> {
    let remaining = due - now;
    // A system clock adjustment must never leave the save waiting indefinitely.
    (remaining > 0.0 && remaining <= f64::from(SCROLL_SETTLE_MS)).then(|| remaining.ceil() as u32)
}

#[derive(Clone, Copy)]
pub(super) struct ChannelFeedState {
    pub modal: UiModalContext,
    pub channels: ChannelContext,
    pub container: NodeRef,
    pub unread_marker_id: Signal<Option<MessageId>>,
    pub history: Signal<History>,
    pub restoring: Signal<Option<Restore>>,
    pub saved_read_marker: Signal<Option<ReadMarker>>,
    pub resize_anchor: Signal<Option<ChannelScrollAnchor>>,
    pub position_timer: Signal<Option<PendingPosition>>,
}

impl ChannelFeedState {
    fn current(self) -> Option<ChannelId> {
        self.channels
            .current
            .with_untracked(|c| c.as_ref().map(|ch| ch.id))
    }

    fn active(self, channel: ChannelId) -> bool {
        self.history.is_alive() && self.current() == Some(channel)
    }

    fn element(self) -> Option<HtmlElement> {
        self.container.try_get().map(|el| el.unchecked_into())
    }

    fn update(self, change: impl FnOnce(&mut History, &mut Vec<MessageView>)) {
        let mut history = self.history.replace_silent(History::default());
        batch(|| {
            self.channels
                .messages
                .update(|list| change(&mut history, list));
            self.history.set(history);
        });
    }

    fn ready(self) -> bool {
        self.restoring.get_untracked().is_none()
    }

    pub fn persist(self, channel_id: ChannelId, el: &HtmlElement) {
        if !self.ready() {
            return;
        }
        let bottom = el.scroll_height() - el.client_height() - el.scroll_top() <= 50;
        if bottom && !self.history.with_untracked(|h| h.newer) {
            self.mark_tail_read(channel_id);
        } else if let (Some(id), offset) = find_top_visible_message(el) {
            self.resize_anchor
                .set_silent(Some(ChannelScrollAnchor::Message {
                    message_id: id,
                    offset,
                }));
            save_channel_scroll_state(channel_id, SavedPosition::Message { id, offset });
        }
    }

    // Rotation and the soft keyboard change the viewport before the next scroll event.
    pub fn observe_size(self) {
        let Some(el) = self.element() else { return };
        let callback = wasm_bindgen::closure::Closure::<dyn Fn()>::new(move || {
            if self.history.is_alive()
                && self.ready()
                && let Some(anchor) = self.resize_anchor.get_untracked()
                && let Some(container) = self.element()
                && container.client_height() > 0
            {
                apply_channel_scroll_anchor(&container, &anchor);
                if container.scroll_height() <= container.client_height() + 1 {
                    self.load_near_edge(true, true);
                }
            }
        });
        if let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) {
            observer.observe(&el);
            on_cleanup(move || {
                observer.disconnect();
                drop(callback);
            });
        }
    }

    fn mark_tail_read(self, channel_id: ChannelId) {
        self.resize_anchor
            .set_silent(Some(ChannelScrollAnchor::Bottom));
        let last = self
            .channels
            .messages
            .with_untracked(|list| last_confirmed(list).map(|m| (m.id, m.created_at)));
        if let Some((id, created_at)) = last {
            save_channel_last_read(channel_id, id, created_at);
        }
        save_channel_scroll_state(channel_id, SavedPosition::Bottom);
    }

    pub fn scroll(self, el: HtmlElement) {
        let Some(channel_id) = self.current() else {
            return;
        };
        if !self.ready() {
            return;
        }
        let top = el.scroll_top();
        let remaining = el.scroll_height() - el.client_height() - top;
        if top <= 160 || remaining <= 160 {
            self.load_near_edge(top <= 160, remaining <= 160);
        }
        // Extend the deadline without allocating another JS callback on each frame.
        let due = js_sys::Date::now() + f64::from(SCROLL_SETTLE_MS);
        self.position_timer.update_silent(|pending| match pending {
            Some(position) => position.due = due,
            None => {
                *pending = Some(PendingPosition {
                    due,
                    timer: self.save_after(channel_id, SCROLL_SETTLE_MS),
                });
            }
        });
    }

    fn save_after(self, channel_id: ChannelId, delay: u32) -> Timeout {
        Timeout::new(delay, move || {
            if !self.active(channel_id) {
                return;
            }
            let Some(mut pending) = self.position_timer.replace_silent(None) else {
                return;
            };
            if let Some(delay) = remaining_delay(pending.due, js_sys::Date::now()) {
                pending.timer = self.save_after(channel_id, delay);
                self.position_timer.set_silent(Some(pending));
            } else if let Some(el) = self.element() {
                self.persist(channel_id, &el);
            }
        })
    }

    fn load_near_edge(self, top: bool, bottom: bool) {
        let next = self.history.with_untracked(|history| {
            self.channels
                .messages
                .with_untracked(|list| history.next(list, top, bottom))
        });
        if let Some(position) = next {
            self.request(position);
        }
    }

    fn highlight(self, id: MessageId) {
        if let Some(el) = self.element()
            && let Ok(Some(row)) = el.query_selector(&format!(".message[data-message-id='{id}']"))
        {
            let _ = row.set_attribute("data-highlight", "true");
            spawn_local(async move {
                gloo_timers::future::TimeoutFuture::new(1500).await;
                let _ = row.remove_attribute("data-highlight");
            });
        }
    }

    pub fn open_reply(self, id: MessageId) {
        if let Some(el) = self.element()
            && let Ok(Some(row)) = el.query_selector(&format!(".message[data-message-id='{id}']"))
        {
            row.scroll_into_view_with_bool(false);
            self.highlight(id);
        } else {
            self.position_timer.set_silent(None);
            self.restoring.set(Some(Restore::Reply(id)));
            self.request(HistoryPosition::Around(id));
        }
    }

    pub fn jump_to_latest(self) {
        if let Some(channel_id) = self.current() {
            self.position_timer.set_silent(None);
            save_channel_scroll_state(channel_id, SavedPosition::Bottom);
            self.restoring
                .set(Some(Restore::Open(SavedPosition::Bottom)));
            self.saved_read_marker.set(None);
            self.request(HistoryPosition::Latest);
        }
    }

    fn open(self, channel_id: ChannelId) -> CachedHistory {
        if let Some((channel, id)) = self.channels.jump_to.get_untracked()
            && channel == channel_id
        {
            self.channels.jump_to.set_silent(None);
            self.restoring.set(Some(Restore::Reply(id)));
            self.request(HistoryPosition::Around(id));
            return CachedHistory::Around(id);
        }
        let saved = get_channel_scroll_state(channel_id);
        self.restoring.set(Some(Restore::Open(saved)));
        match saved {
            SavedPosition::Message { id, .. } => {
                self.request(HistoryPosition::Around(id));
                CachedHistory::Around(id)
            }
            SavedPosition::Bottom => {
                self.request(HistoryPosition::Latest);
                CachedHistory::Latest
            }
        }
    }

    pub fn request(self, position: HistoryPosition) {
        let Some(channel_id) = self.current() else {
            return;
        };
        self.history.update(|h| h.begin(channel_id, position));
    }

    fn send_request(self, request: Request) {
        let Request {
            channel_id,
            position,
            ..
        } = request;
        spawn_local_scoped(async move {
            if !self.waiting_for(request) {
                return;
            }
            if matches!(
                position,
                HistoryPosition::Latest | HistoryPosition::Around(_)
            ) {
                let _ = WsService::join_channel(channel_id).await;
                if self.active(channel_id)
                    && self.channels.current.with_untracked(|c| {
                        c.as_ref().is_some_and(|ch| {
                            ch.r#type == ChannelType::DIRECT || ch.name.starts_with('@')
                        })
                    })
                {
                    let _ = WsService::check_direct_channel(channel_id).await;
                }
            }
            if !self.waiting_for(request) {
                return;
            }
            if WsService::channel_history(channel_id, request.id, position)
                .await
                .is_ok()
            {
                gloo_timers::future::TimeoutFuture::new(15_000).await;
            }
            if self.waiting_for(request) {
                self.history.update(|h| h.fail(channel_id, request.id));
            }
        });
    }

    fn waiting_for(self, request: Request) -> bool {
        self.active(request.channel_id)
            && self
                .history
                .with_untracked(|h| h.pending(request.channel_id, request.id).is_some())
    }

    fn initial_scroll(self, channel_id: ChannelId, preview: bool) {
        let (Some(el), Some(restore)) = (self.element(), self.restoring.get_untracked()) else {
            return;
        };
        let position = match restore {
            Restore::Open(saved) => saved,
            Restore::Reply(id) => SavedPosition::Message { id, offset: -36 },
        };
        let saved = self.saved_read_marker.get_untracked();
        let (anchor, marker) = self
            .channels
            .messages
            .with_untracked(|list| determine_target_scroll_pure(position, saved, list));
        self.unread_marker_id.set(marker);
        // A cached preview is provisional. Only the requested server window can
        // mark messages as read or replace the stored pixel offset.
        if preview {
            apply_channel_scroll_anchor(&el, &anchor);
            return;
        }
        self.restoring.set(None);
        self.resize_anchor.set_silent(Some(anchor));
        if !apply_channel_scroll_anchor(&el, &anchor)
            && !matches!(anchor, ChannelScrollAnchor::Bottom)
            && self.history.with_untracked(|h| h.newer)
        {
            self.restoring.set(Some(restore));
            self.load_near_edge(false, true);
            return;
        }
        if let Restore::Reply(id) = restore {
            self.highlight(id);
        }
        if saved.is_none() || matches!(restore, Restore::Reply(_)) {
            self.persist(channel_id, &el);
        }
    }

    fn page(
        self,
        channel_id: ChannelId,
        request_id: Uuid,
        messages: Vec<MessageView>,
        has_more: bool,
        has_newer: bool,
    ) {
        if !self.active(channel_id) {
            return;
        }
        let Some(position) = self
            .history
            .with_untracked(|h| h.accepts(channel_id, request_id, &messages, has_more))
        else {
            self.fail(channel_id, request_id);
            return;
        };
        // A long absence can put the first unread row outside the latest page.
        if position == HistoryPosition::Latest
            && has_more
            && matches!(
                self.restoring.get_untracked(),
                Some(Restore::Open(SavedPosition::Bottom))
            )
            && let Some(marker) = self.saved_read_marker.get_untracked()
            && let Some(id) = marker.id
            && messages.last().is_some_and(|first| marker.precedes(first))
            && !messages.iter().any(|m| m.id == id)
        {
            self.request(HistoryPosition::Around(id));
            return;
        }
        if let HistoryPosition::Around(anchor) = position
            && (!messages.iter().any(|m| m.id == anchor)
                || self.history.with_untracked(|h| {
                    self.channels
                        .messages
                        .with_untracked(|rows| h.removed(rows, anchor))
                }))
        {
            if matches!(self.restoring.get_untracked(), Some(Restore::Reply(_))) {
                self.history.update(History::cancel);
                self.restoring.set(None);
                crate::components::ui::context_menu::clipboard::show_toast(
                    &self.modal,
                    true,
                    "Исходное сообщение недоступно".into(),
                );
                if self.channels.messages.with_untracked(Vec::is_empty) {
                    self.jump_to_latest();
                }
            } else {
                // The saved row was deleted. Fall back once, retaining its timestamp.
                self.saved_read_marker.update(|saved| {
                    if let Some(marker) = saved {
                        marker.id = None;
                    }
                });
                self.restoring
                    .set(Some(Restore::Open(SavedPosition::Bottom)));
                self.request(HistoryPosition::Latest);
            }
            return;
        }
        let initial = matches!(
            position,
            HistoryPosition::Latest | HistoryPosition::Around(_)
        );
        let restoring = !self.ready();
        let anchor = if restoring {
            None
        } else {
            self.visible_anchor()
        };
        if !messages.is_empty() {
            self.channels.is_direct_exists.set(Some(true));
        }
        let bounds = PageRange::from_page(&messages);
        self.update(|h, list| h.apply(list, position, messages, has_more, has_newer));
        if is_tauri() {
            self.channels.messages.with_untracked(|list| {
                if let Some(range) = bounds {
                    let page = range.rows(list);
                    if !page.is_empty() {
                        CacheService::sync_cached_messages(channel_id, page.to_vec());
                    }
                } else if initial && last_confirmed(list).is_none() {
                    CacheService::clear_cached_messages(channel_id);
                }
            });
        }
        if restoring {
            self.initial_scroll(channel_id, false);
        } else if let Some(anchor) = anchor {
            self.restore(channel_id, anchor);
        }
        queue_microtask(move || {
            if self.active(channel_id)
                && self.ready()
                && let Some(el) = self.element()
                && el.client_height() > 0
                && el.scroll_height() <= el.client_height() + 1
            {
                self.load_near_edge(true, true);
            }
        });
    }

    fn fail(self, channel_id: ChannelId, request_id: Uuid) {
        if self.active(channel_id)
            && self
                .history
                .with_untracked(|h| h.pending(channel_id, request_id).is_some())
        {
            self.history.update(|h| h.fail(channel_id, request_id));
        }
    }

    fn visible_anchor(self) -> Option<ChannelScrollAnchor> {
        let el = self.element()?;
        let (id, offset) = find_top_visible_message(&el);
        id.map(|message_id| ChannelScrollAnchor::Message { message_id, offset })
    }

    fn restore(self, channel: ChannelId, anchor: ChannelScrollAnchor) {
        self.resize_anchor.set_silent(Some(anchor));
        queue_microtask(move || {
            if self.active(channel)
                && self.ready()
                && let Some(el) = self.element()
            {
                apply_channel_scroll_anchor(&el, &anchor);
            }
        });
    }

    fn at_tail(self) -> bool {
        self.ready()
            && !self.history.with_untracked(|h| h.newer)
            && self
                .element()
                .is_some_and(|el| el.scroll_height() - el.client_height() - el.scroll_top() <= 100)
    }
}

pub(super) fn setup_channel_switch_effect(state: ChannelFeedState) {
    // The request owns its timeout. A reply, retry or channel change drops both.
    let pending = create_selector(move || {
        state.history.with(|history| match history.load {
            Load::Loading(request) => Some(request),
            _ => None,
        })
    });
    create_effect(move || {
        if let Some(request) = pending.get() {
            state.send_request(request);
        }
    });
    let channel = create_selector(move || {
        state.channels.current.with(|c| {
            c.as_ref().map(|ch| {
                (
                    ch.id,
                    ch.r#type == ChannelType::DIRECT || ch.name.starts_with('@'),
                )
            })
        })
    });
    create_effect(move || {
        let Some((channel_id, direct)) = channel.get() else {
            return;
        };
        state.position_timer.set_silent(None);
        state.resize_anchor.set_silent(None);
        state.history.set(History::default());
        state.unread_marker_id.set(None);
        state
            .saved_read_marker
            .set(get_channel_last_read(channel_id));
        state.channels.messages.set(Vec::new());
        state
            .channels
            .is_direct_exists
            .set((!direct).then_some(true));
        let position = state.open(channel_id);
        if is_tauri() {
            spawn_local_scoped(async move {
                let cached = CacheService::get_cached_messages(channel_id, 80, position).await;
                if cached.is_empty()
                    || !state.active(channel_id)
                    || state.ready()
                    || !state
                        .history
                        .with_untracked(|h| h.accepts_cache(position, &cached))
                {
                    return;
                }
                state.update(|h, list| h.show_cache(list, cached));
                state.initial_scroll(channel_id, true);
            });
        }
        on_cleanup(move || {
            if state.restoring.is_alive()
                && let Some(el) = state.element()
            {
                state.persist(channel_id, &el);
            }
            spawn_local(async move {
                let _ = WsService::left_channel(channel_id).await;
            });
        });
    });
    create_effect(move || {
        if let Some((channel_id, id)) = state.channels.jump_to.get()
            && state.active(channel_id)
        {
            state.channels.jump_to.set_silent(None);
            state.open_reply(id);
        }
    });
}

pub(super) fn setup_gateway_messages_effect(state: ChannelFeedState) {
    let modal = state.modal;
    let mut events = subscribe_chat_events();
    let channels = state.channels;
    spawn_local_scoped(async move {
        while let Some(event) = events.next().await {
            let Some(current) = state.current() else {
                continue;
            };
            match event {
                ChatEvent::Connection(ConnectionEvent::Connected) => {
                    if state.ready()
                        && let Some(el) = state.element()
                    {
                        state.persist(current, &el);
                    }
                    state.saved_read_marker.set(get_channel_last_read(current));
                    state.open(current);
                }
                ChatEvent::Connection(ConnectionEvent::Disconnected) => {
                    let follow = state.at_tail();
                    channels.messages.update(|list| {
                        for row in list
                            .iter_mut()
                            .rev()
                            .take_while(|m| !m.delivery.is_confirmed())
                        {
                            if row.delivery == Delivery::AwaitingAck {
                                row.delivery = Delivery::Unconfirmed;
                            }
                        }
                    });
                    if follow {
                        state.restore(current, ChannelScrollAnchor::Bottom);
                    }
                    state.history.update(|h| {
                        if let Load::Loading(r) = h.load {
                            h.fail(r.channel_id, r.id);
                        }
                    });
                }
                ChatEvent::DirectChannelStatus { channel_id, exists } if current == channel_id => {
                    channels.is_direct_exists.set(Some(exists));
                }
                ChatEvent::HistoryPage {
                    channel_id,
                    request_id,
                    messages,
                    has_more,
                    has_newer,
                } => {
                    state.page(channel_id, request_id, messages, has_more, has_newer);
                }
                ChatEvent::HistoryFailed {
                    channel_id,
                    request_id,
                } => state.fail(channel_id, request_id),
                ChatEvent::MessageAccepted {
                    channel_id,
                    client_id,
                    message_id,
                    created_at,
                } if current == channel_id => {
                    let newer = state.history.with_untracked(|h| h.newer);
                    let mut matched = false;
                    state.update(|h, list| {
                        matched = h.acknowledge(list, client_id, message_id, created_at)
                    });
                    if !matched {
                        continue;
                    }
                    channels.is_direct_exists.set(Some(true));
                    if newer
                        || matches!(
                            state.restoring.get_untracked(),
                            Some(Restore::Open(SavedPosition::Message { .. }) | Restore::Reply(_))
                        )
                    {
                        state.jump_to_latest();
                    } else {
                        state.restore(current, ChannelScrollAnchor::Bottom);
                        state.mark_tail_read(current);
                    }
                }
                ChatEvent::MessageRejected {
                    channel_id,
                    client_id,
                } if current == channel_id => {
                    let follow = state.at_tail();
                    channels.messages.update(|list| {
                        if let Some(m) = list
                            .iter_mut()
                            .find(|m| m.id == client_id && m.delivery.accepts_result())
                        {
                            m.delivery = Delivery::Rejected;
                        }
                    });
                    if follow {
                        state.restore(current, ChannelScrollAnchor::Bottom);
                    }
                }
                ChatEvent::MessageNew(msg) if current == msg.channel_id => {
                    channels.is_direct_exists.set(Some(true));
                    if channels
                        .messages
                        .with_untracked(|list| list.iter().any(|m| m.id == msg.id))
                    {
                        continue;
                    }
                    let follow = state.at_tail();
                    let id = msg.id;
                    state.update(|h, list| h.insert_live(list, msg, follow));
                    if follow {
                        state.restore(current, ChannelScrollAnchor::Bottom);
                        state.mark_tail_read(current);
                    } else if state.unread_marker_id.get_untracked().is_none() {
                        state.unread_marker_id.set(Some(id));
                    }
                }
                ChatEvent::MessageUpdate(updated) if current == updated.channel_id => {
                    let anchor = if state.at_tail() {
                        Some(ChannelScrollAnchor::Bottom)
                    } else {
                        state.visible_anchor()
                    };
                    state.update(|h, list| h.edit(list, updated));
                    if let Some(anchor) = anchor {
                        state.restore(current, anchor);
                    }
                }
                ChatEvent::MessageDelete {
                    channel_id,
                    message_id,
                } if current == channel_id => {
                    let anchor = if state.at_tail() {
                        Some(ChannelScrollAnchor::Bottom)
                    } else {
                        state.visible_anchor()
                    };
                    state.update(|h, list| h.delete(list, message_id));
                    if modal
                        .replying_to
                        .with_untracked(|r| r.as_ref().is_some_and(|m| m.id == message_id))
                    {
                        modal.replying_to.set(None);
                    }
                    if modal
                        .editing_message
                        .with_untracked(|e| e.as_ref().is_some_and(|m| m.id == message_id))
                    {
                        modal.editing_message.set(None);
                        modal.draft_message.set(String::new());
                    }
                    if let Some(anchor) = anchor {
                        state.restore(current, anchor);
                    }
                }
                ChatEvent::ChannelMessagesCleared { channel_id } if current == channel_id => {
                    state.position_timer.set_silent(None);
                    state.history.set(History::default());
                    state.restoring.set(None);
                    state.unread_marker_id.set(None);
                    state.saved_read_marker.set(None);
                    state
                        .resize_anchor
                        .set_silent(Some(ChannelScrollAnchor::Bottom));
                    save_channel_scroll_state(current, SavedPosition::Bottom);
                    channels
                        .messages
                        .update(|list| list.retain(|m| !m.delivery.is_confirmed()));
                    modal.replying_to.set(None);
                    modal.editing_message.set(None);
                }
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{SCROLL_SETTLE_MS, remaining_delay};

    #[test]
    fn scrolling_moves_the_save_deadline_without_an_extra_full_delay() {
        let first = 1_000.0 + f64::from(SCROLL_SETTLE_MS);
        assert_eq!(remaining_delay(first + 32.0, first), Some(32));
        assert_eq!(remaining_delay(first + 0.2, first), Some(1));
        assert_eq!(remaining_delay(first, first), None);
        assert_eq!(remaining_delay(first, first + 50.0), None);
        assert_eq!(remaining_delay(first, 100.0), None);
    }
}
