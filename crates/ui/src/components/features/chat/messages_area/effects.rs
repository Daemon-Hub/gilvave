use futures_util::StreamExt;
use sycamore::{futures::spawn_local_scoped, prelude::*, web::queue_microtask};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::{
    cache::CacheService,
    components::common::{ChannelContext, UiModalContext, UserProfileContext},
    gateway::{
        handler::{GatewayEvent, subscribe_gateway_events},
        service::WsService,
    },
};
use gilvave_core::ids::{ChannelId, MessageId};

use super::super::chat_scroll::{
    ChannelScrollAnchor, apply_channel_scroll_anchor, determine_channel_target_scroll,
    execute_initial_scroll_restoration, find_top_visible_message, get_channel_last_read,
    save_channel_scroll_state,
};
use super::save_channel_last_read;

#[derive(Clone, Copy)]
pub(super) struct ChannelFeedState {
    pub unread_marker_id: Signal<Option<MessageId>>,
    pub initial_scroll_performed: Signal<bool>,
    pub saved_read_marker: Signal<Option<(Option<MessageId>, Option<i64>)>>,
    pub active_target_anchor: Signal<Option<ChannelScrollAnchor>>,
    pub prev_channel_id: Signal<Option<ChannelId>>,
    pub is_loading_history: Signal<bool>,
    pub has_more_before: Signal<bool>,
    pub is_loading_after: Signal<bool>,
    pub has_more_after: Signal<bool>,
    pub pending_before_channel: Signal<Option<ChannelId>>,
    pub pending_after_channel: Signal<Option<ChannelId>>,
}

pub(super) fn persist_channel_scroll_position(
    channel_id: ChannelId,
    channel_context: ChannelContext,
    el: &HtmlElement,
) {
    const SCROLL_THRESHOLD: i32 = 50;
    let is_bottom =
        (el.scroll_height() - el.client_height() - el.scroll_top()).abs() <= SCROLL_THRESHOLD;
    let fits_screen = el.scroll_height() <= el.client_height() + 20;

    if is_bottom || fits_screen {
        if let Some(last_msg) = channel_context
            .messages
            .with_untracked(|m| m.last().cloned())
        {
            save_channel_last_read(
                channel_id,
                last_msg.id,
                last_msg.created_at.unix_timestamp(),
            );
        }
        save_channel_scroll_state(channel_id, true, None, 0);
    } else {
        let (anchor_id, offset) = find_top_visible_message(el);
        if let Some(a_id) = anchor_id {
            save_channel_scroll_state(channel_id, false, Some(a_id), offset);
        }
    }
}

pub(super) fn setup_channel_switch_effect(
    channel_context: ChannelContext,
    container: NodeRef,
    state: ChannelFeedState,
) {
    create_effect(move || {
        let cur = channel_context.current.get_clone();

        if let Some(prev_id) = state.prev_channel_id.get_untracked()
            && cur.as_ref().map(|c| c.id) != Some(prev_id)
        {
            spawn_local_scoped(async move {
                let _ = WsService::left_channel(prev_id).await;
            });

            if let Some(node) = container.try_get() {
                let el: HtmlElement = node.unchecked_into();
                persist_channel_scroll_position(prev_id, channel_context, &el);
            }
        }
        state.prev_channel_id.set(cur.as_ref().map(|c| c.id));

        channel_context.messages.set(vec![]);
        state.initial_scroll_performed.set(false);
        state.unread_marker_id.set(None);
        state.active_target_anchor.set(None);
        state.is_loading_history.set(false);
        state.has_more_before.set(true);
        state.is_loading_after.set(false);
        state.has_more_after.set(false);

        let saved = cur.as_ref().and_then(|ch| get_channel_last_read(ch.id));
        state.saved_read_marker.set(saved);

        if let Some(ch) = cur {
            let ch_id = ch.id;
            let is_dm = ch.r#type == gilvave_core::dto::servers::channels::ChannelType::DIRECT
                || ch.name.starts_with('@');

            if is_dm {
                channel_context.is_direct_exists.set(None);
                state.pending_before_channel.set(Some(ch_id));
                spawn_local_scoped(async move {
                    let _ = WsService::join_channel(ch_id).await;
                    let _ = WsService::check_direct_channel(ch_id).await;
                    let _ =
                        WsService::channel_history_before(ch_id, time::OffsetDateTime::now_utc())
                            .await;
                });
            } else {
                channel_context.is_direct_exists.set(Some(true));
                state.pending_before_channel.set(Some(ch_id));
                spawn_local_scoped(async move {
                    let _ = WsService::join_channel(ch_id).await;
                    let _ =
                        WsService::channel_history_before(ch_id, time::OffsetDateTime::now_utc())
                            .await;
                });
            }

            spawn_local_scoped(async move {
                let cached = CacheService::get_cached_messages(ch_id, 100, None).await;
                if channel_context
                    .current
                    .with_untracked(|c| c.as_ref().map(|ch| ch.id))
                    != Some(ch_id)
                {
                    return;
                }
                if !cached.is_empty() {
                    channel_context.is_direct_exists.set(Some(true));
                    channel_context.messages.update(|list| {
                        if list.is_empty() {
                            *list = cached.clone();
                        } else {
                            for msg in &cached {
                                if !list.iter().any(|m| m.id == msg.id) {
                                    list.push(msg.clone());
                                }
                            }
                            list.sort_by_key(|m| m.created_at);
                        }
                    });

                    if !state.initial_scroll_performed.get() {
                        let (target_anchor, marker_id) =
                            determine_channel_target_scroll(ch_id, saved, &cached);

                        if saved.is_none() {
                            if let Some(last_msg) = cached.last() {
                                save_channel_last_read(
                                    ch_id,
                                    last_msg.id,
                                    last_msg.created_at.unix_timestamp(),
                                );
                            }
                            save_channel_scroll_state(ch_id, true, None, 0);
                            state.saved_read_marker.set(
                                cached
                                    .last()
                                    .map(|m| (Some(m.id), Some(m.created_at.unix_timestamp()))),
                            );
                        }

                        state.unread_marker_id.set(marker_id);
                        state.active_target_anchor.set(Some(target_anchor.clone()));

                        if let Some(node) = container.try_get() {
                            let el: HtmlElement = node.unchecked_into();
                            execute_initial_scroll_restoration(el, target_anchor);
                            state.initial_scroll_performed.set(true);
                        }
                    }
                }
            });
        }
    });
}

pub(super) fn setup_gateway_messages_effect(
    channel_context: ChannelContext,
    user_profile: UserProfileContext,
    modal_context: UiModalContext,
    container: NodeRef,
    state: ChannelFeedState,
) {
    spawn_local_scoped(async move {
        web_sys::console::log_1(&"[MESSAGES_AREA] subscribing to gateway events...".into());
        let mut events = subscribe_gateway_events();
        while let Some(event) = events.next().await {
            match event {
                GatewayEvent::DirectChannelStatus { channel_id, exists } => {
                    let cur_channel_id =
                        channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    if cur_channel_id == Some(channel_id) {
                        if exists {
                            channel_context.is_direct_exists.set(Some(true));
                        } else {
                            let has_messages = channel_context.messages.with(|m| !m.is_empty());
                            channel_context.is_direct_exists.set(Some(has_messages));
                        }
                    }
                }
                GatewayEvent::MessageNew(msg) => {
                    web_sys::console::log_1(
                        &format!("[MESSAGES_AREA] received MessageNew: {:?}", msg).into(),
                    );
                    let cur_channel_id =
                        channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    if cur_channel_id != Some(msg.channel_id) {
                        continue;
                    }
                    channel_context.is_direct_exists.set(Some(true));

                    let Some(node) = container.try_get() else {
                        continue;
                    };
                    let el = node.unchecked_into::<HtmlElement>();
                    let old_scroll_top = el.scroll_top();
                    let old_scroll_height = el.scroll_height();
                    let old_client_height = el.client_height();

                    const SCROLL_THRESHOLD: i32 = 120;
                    let was_bottom = old_scroll_height <= old_client_height + 20
                        || (old_scroll_height - old_client_height - old_scroll_top).abs()
                            <= SCROLL_THRESHOLD;
                    let is_own = user_profile
                        .username
                        .with(|u| !u.is_empty() && u == &msg.author_name)
                        || (msg.author_id.is_some() && msg.author_id == user_profile.user_id.get());

                    const MAX_LOADED_MESSAGES: usize = 300;
                    let msg_id = msg.id;
                    let msg_ch_id = msg.channel_id;
                    let msg_ts = msg.created_at.unix_timestamp();
                    let msg_to_cache = msg.clone();
                    spawn_local_scoped(async move {
                        CacheService::save_cached_message(msg_to_cache).await;
                    });

                    channel_context.messages.update(|list| {
                        if list.iter().any(|m| m.id == msg_id) {
                            return;
                        }

                        if is_own {
                            if let Some(idx) = list.iter().position(|m| m.is_pending) {
                                list.remove(idx);
                            }
                        } else {
                            list.retain(|m| !m.is_pending);
                        }
                        list.push(msg);
                        if list.len() > MAX_LOADED_MESSAGES {
                            list.remove(0);
                        }
                        list.sort_by_key(|m| m.created_at);
                    });

                    queue_microtask(move || {
                        if is_own || was_bottom {
                            el.set_scroll_top((el.scroll_height() - el.client_height()).max(0));
                            if let Some(window) = web_sys::window() {
                                let el_clone = el.clone();
                                let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
                                    el_clone.set_scroll_top(
                                        (el_clone.scroll_height() - el_clone.client_height())
                                            .max(0),
                                    );
                                });
                                let _ = window.request_animation_frame(cb.unchecked_ref());
                            }
                            save_channel_last_read(msg_ch_id, msg_id, msg_ts);
                            save_channel_scroll_state(msg_ch_id, true, None, 0);
                        } else if state.unread_marker_id.get().is_none() {
                            state.unread_marker_id.set(Some(msg_id));
                        }
                    });
                }
                GatewayEvent::ChannelHistoryBefore(messages) => {
                    web_sys::console::log_1(
                        &format!(
                            "[MESSAGES_AREA] received ChannelHistoryBefore with {} items",
                            messages.len()
                        )
                        .into(),
                    );
                    let cur_ch_id = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    let target_ch_id = messages
                        .first()
                        .map(|m| m.channel_id)
                        .or_else(|| state.pending_before_channel.get_untracked());
                    if target_ch_id.is_some()
                        && target_ch_id == state.pending_before_channel.get_untracked()
                    {
                        state.pending_before_channel.set(None);
                    }
                    state.is_loading_history.set(false);
                    if messages.is_empty() {
                        if let Some(target_id) = target_ch_id
                            && cur_ch_id == Some(target_id)
                        {
                            state.has_more_before.set(false);
                            let was_empty = channel_context.messages.with(|m| m.is_empty());
                            if !was_empty && !state.initial_scroll_performed.get() {
                                channel_context.messages.set(vec![]);
                                spawn_local_scoped(async move {
                                    CacheService::clear_cached_messages(target_id).await;
                                });
                            }
                        }
                        continue;
                    }
                    let Some(target_id) = target_ch_id else {
                        continue;
                    };
                    let msgs_clone = messages.clone();
                    spawn_local_scoped(async move {
                        CacheService::sync_cached_messages(target_id, msgs_clone).await;
                    });
                    if cur_ch_id != Some(target_id) {
                        continue;
                    }
                    let Some(node) = container.try_get() else {
                        continue;
                    };
                    let el = node.unchecked_into::<HtmlElement>();
                    let old_scroll_top = el.scroll_top();
                    let old_scroll_height = el.scroll_height();
                    let was_empty = channel_context.messages.with(|m| m.is_empty());
                    let has_initial_scroll = state.initial_scroll_performed.get();
                    let (anchor_id, anchor_offset) = if has_initial_scroll {
                        find_top_visible_message(&el)
                    } else {
                        (None, 0)
                    };

                    const MAX_LOADED_MESSAGES: usize = 1000;
                    channel_context.messages.update(|list| {
                        if !messages.is_empty() {
                            if (was_empty || !has_initial_scroll)
                                && let (Some(min_time), Some(max_time)) = (
                                    messages.iter().map(|m| m.created_at).min(),
                                    messages.iter().map(|m| m.created_at).max(),
                                )
                            {
                                let server_set: std::collections::HashSet<_> =
                                    messages.iter().map(|m| m.id).collect();

                                // Reconcile deletions only within the server's returned window on initial load
                                list.retain(|m| {
                                    if m.is_pending {
                                        return true;
                                    }
                                    if m.created_at >= min_time && m.created_at <= max_time {
                                        server_set.contains(&m.id)
                                    } else {
                                        true
                                    }
                                });
                            }

                            for msg in messages {
                                if let Some(existing) = list.iter_mut().find(|m| m.id == msg.id) {
                                    existing.content = msg.content;
                                    existing.edited = msg.edited;
                                    existing.forwarded_from = msg.forwarded_from;
                                    existing.reply_to_id = msg.reply_to_id;
                                } else {
                                    list.push(msg);
                                }
                            }
                        }

                        list.sort_by_key(|m| m.created_at);
                        if list.len() > MAX_LOADED_MESSAGES {
                            let excess = list.len() - MAX_LOADED_MESSAGES;
                            list.drain(0..excess);
                        }
                    });

                    let all_msgs = channel_context.messages.get_clone();
                    let current_ch_id = target_id;

                    if was_empty || !has_initial_scroll {
                        let (target_anchor, marker_id) = determine_channel_target_scroll(
                            current_ch_id,
                            state.saved_read_marker.get(),
                            &all_msgs,
                        );

                        if state.saved_read_marker.get().is_none()
                            && let Some(last_msg) = all_msgs.last()
                        {
                            save_channel_last_read(
                                current_ch_id,
                                last_msg.id,
                                last_msg.created_at.unix_timestamp(),
                            );
                            save_channel_scroll_state(current_ch_id, true, None, 0);
                            state.saved_read_marker.set(Some((
                                Some(last_msg.id),
                                Some(last_msg.created_at.unix_timestamp()),
                            )));
                        }

                        state.unread_marker_id.set(marker_id);
                        state.active_target_anchor.set(Some(target_anchor.clone()));
                        execute_initial_scroll_restoration(el.clone(), target_anchor);
                        state.initial_scroll_performed.set(true);
                    } else {
                        let el_clone = el.clone();
                        queue_microtask(move || {
                            let delta = el_clone.scroll_height() - old_scroll_height;
                            if delta > 0 {
                                el_clone.set_scroll_top(old_scroll_top + delta);
                            }
                            if let Some(a_id) = anchor_id {
                                apply_channel_scroll_anchor(
                                    &el_clone,
                                    &ChannelScrollAnchor::Message {
                                        message_id: a_id,
                                        offset: anchor_offset,
                                    },
                                );
                            }
                            #[cfg(target_arch = "wasm32")]
                            if let Some(window) = web_sys::window() {
                                let c = el_clone.clone();
                                let a_id_opt = anchor_id;
                                let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
                                    let d2 = c.scroll_height() - old_scroll_height;
                                    if d2 > 0 {
                                        c.set_scroll_top(old_scroll_top + d2);
                                    }
                                    if let Some(a_id) = a_id_opt {
                                        apply_channel_scroll_anchor(
                                            &c,
                                            &ChannelScrollAnchor::Message {
                                                message_id: a_id,
                                                offset: anchor_offset,
                                            },
                                        );
                                    }
                                });
                                let _ = window.request_animation_frame(cb.unchecked_ref());
                            }
                        });
                    }
                }
                GatewayEvent::ChannelHistoryAfter(messages) => {
                    web_sys::console::log_1(
                        &format!(
                            "[MESSAGES_AREA] received ChannelHistoryAfter with {} items",
                            messages.len()
                        )
                        .into(),
                    );
                    let cur_ch_id = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    let target_ch_id = messages
                        .first()
                        .map(|m| m.channel_id)
                        .or_else(|| state.pending_after_channel.get_untracked());
                    if target_ch_id.is_some()
                        && target_ch_id == state.pending_after_channel.get_untracked()
                    {
                        state.pending_after_channel.set(None);
                    }
                    state.is_loading_after.set(false);
                    if messages.is_empty() {
                        if target_ch_id.is_some() && target_ch_id == cur_ch_id {
                            state.has_more_after.set(false);
                        }
                        continue;
                    }
                    let Some(target_id) = target_ch_id else {
                        continue;
                    };
                    let msgs_clone = messages.clone();
                    spawn_local_scoped(async move {
                        CacheService::sync_cached_messages(target_id, msgs_clone).await;
                    });
                    if cur_ch_id != Some(target_id) {
                        continue;
                    }

                    const MAX_LOADED_MESSAGES: usize = 1000;
                    channel_context.messages.update(|list| {
                        for msg in messages {
                            if let Some(existing) = list.iter_mut().find(|m| m.id == msg.id) {
                                existing.content = msg.content;
                                existing.edited = msg.edited;
                                existing.forwarded_from = msg.forwarded_from;
                                existing.reply_to_id = msg.reply_to_id;
                            } else {
                                list.push(msg);
                            }
                        }

                        list.sort_by_key(|m| m.created_at);
                        if list.len() > MAX_LOADED_MESSAGES {
                            let excess = list.len() - MAX_LOADED_MESSAGES;
                            list.drain(0..excess);
                        }
                    });
                }
                GatewayEvent::MessageUpdate(updated) => {
                    web_sys::console::log_1(
                        &format!("[MESSAGES_AREA] received MessageUpdate: {:?}", updated).into(),
                    );
                    let cur_channel_id =
                        channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    if cur_channel_id != Some(updated.channel_id) {
                        continue;
                    }

                    let upd_id = updated.id;
                    let upd_content = updated.content.clone();
                    let upd_edited = updated.edited;
                    spawn_local_scoped(async move {
                        CacheService::update_cached_message(upd_id, upd_content, upd_edited).await;
                    });

                    channel_context.messages.update(|list| {
                        if let Some(target) = list.iter_mut().find(|m| m.id == updated.id) {
                            target.content = updated.content;
                            target.edited = true;
                        }
                    });
                }
                GatewayEvent::MessageDelete {
                    channel_id,
                    message_id,
                } => {
                    web_sys::console::log_1(
                        &format!("[MESSAGES_AREA] received MessageDelete: message_id={message_id}")
                            .into(),
                    );
                    let cur_channel_id =
                        channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    if cur_channel_id != Some(channel_id) {
                        continue;
                    }

                    let del_id = message_id;
                    spawn_local_scoped(async move {
                        CacheService::delete_cached_message(del_id).await;
                    });

                    let el_opt = container
                        .try_get()
                        .map(|n| n.unchecked_into::<HtmlElement>());
                    let (was_bottom, anchor_opt) = if let Some(ref el) = el_opt {
                        let sh = el.scroll_height();
                        let ch = el.client_height();
                        let st = el.scroll_top();
                        const SCROLL_THRESHOLD: i32 = 120;
                        let bottom = sh <= ch + 20 || (sh - ch - st).abs() <= SCROLL_THRESHOLD;
                        let anchor = if !bottom {
                            find_top_visible_message(el)
                        } else {
                            (None, 0)
                        };
                        (bottom, anchor)
                    } else {
                        (true, (None, 0))
                    };

                    channel_context.messages.update(|list| {
                        list.retain(|m| m.id != message_id);
                    });
                    if modal_context
                        .replying_to
                        .with(|r| r.as_ref().map(|m| m.id) == Some(message_id))
                    {
                        modal_context.replying_to.set(None);
                    }
                    if modal_context
                        .editing_message
                        .with(|e| e.as_ref().map(|m| m.id) == Some(message_id))
                    {
                        modal_context.editing_message.set(None);
                        modal_context.draft_message.set(String::new());
                    }

                    if let Some(el) = el_opt {
                        queue_microtask(move || {
                            if was_bottom {
                                el.set_scroll_top((el.scroll_height() - el.client_height()).max(0));
                                if let Some(window) = web_sys::window() {
                                    let el_clone = el.clone();
                                    let cb =
                                        wasm_bindgen::closure::Closure::once_into_js(move || {
                                            el_clone.set_scroll_top(
                                                (el_clone.scroll_height()
                                                    - el_clone.client_height())
                                                .max(0),
                                            );
                                        });
                                    let _ = window.request_animation_frame(cb.unchecked_ref());
                                }
                            } else if let (Some(anchor_id), offset) = anchor_opt {
                                apply_channel_scroll_anchor(
                                    &el,
                                    &ChannelScrollAnchor::Message {
                                        message_id: anchor_id,
                                        offset,
                                    },
                                );
                            }
                        });
                    }
                }
                GatewayEvent::ChannelMessagesCleared { channel_id } => {
                    web_sys::console::log_1(
                        &format!("[MESSAGES_AREA] received ChannelMessagesCleared: channel_id={channel_id}")
                            .into(),
                    );
                    let cur_channel_id =
                        channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
                    if cur_channel_id == Some(channel_id) {
                        channel_context.messages.set(vec![]);
                        modal_context.replying_to.set(None);
                        modal_context.editing_message.set(None);
                    }
                    spawn_local_scoped(async move {
                        CacheService::clear_cached_messages(channel_id).await;
                    });
                }
                _ => {}
            }
        }
    });
}
