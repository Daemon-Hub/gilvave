//! Message feed container, reactive unread dividers, and gateway synchronization.

mod effects;
pub mod enriched;
pub mod feed;
pub mod header;

use sycamore::{futures::spawn_local_scoped, prelude::*};
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement};

use self::effects::{
    ChannelFeedState, persist_channel_scroll_position, setup_channel_switch_effect,
    setup_gateway_messages_effect,
};
use self::enriched::compute_enriched_messages;
use self::feed::MessagesFeed;
use self::header::ChannelHeader;
use super::chat_input_area::send_channel_message;
use super::chat_scroll::{
    ChannelScrollAnchor, find_top_visible_message, save_channel_scroll_state,
};
use crate::{
    components::common::{ChannelContext, ServerContext, UiModalContext, UserProfileContext},
    gateway::service::WsService,
};
use gilvave_core::ids::{ChannelId, MessageId};

// Re-export for seamless backwards compatibility
pub use super::chat_input_area::ChatInputArea;
pub use super::chat_scroll::save_channel_last_read;
pub use super::expanded_editor_modal::ExpandedMessageEditorModal;

#[component()]
pub fn MessagesArea() -> View {
    let channel_context = use_context::<ChannelContext>();
    let server_context = use_context::<ServerContext>();
    let user_profile = use_context::<UserProfileContext>();
    let modal_context = use_context::<UiModalContext>();
    let channel_name = create_memo(move || {
        channel_context.current.with(|c| {
            c.as_ref()
                .map_or_else(|| "<UNKNOWN>".into(), |ch| ch.name.clone())
        })
    });

    let draft_message = modal_context.draft_message;
    let container = create_node_ref();

    let feed_state = ChannelFeedState {
        unread_marker_id: create_signal::<Option<MessageId>>(None),
        initial_scroll_performed: create_signal::<bool>(false),
        saved_read_marker: create_signal::<Option<(Option<MessageId>, Option<i64>)>>(None),
        active_target_anchor: create_signal::<Option<ChannelScrollAnchor>>(None),
        prev_channel_id: create_signal::<Option<ChannelId>>(None),
        is_loading_history: create_signal::<bool>(false),
        has_more_before: create_signal::<bool>(true),
        is_loading_after: create_signal::<bool>(false),
        has_more_after: create_signal::<bool>(false),
        pending_before_channel: create_signal::<Option<ChannelId>>(None),
        pending_after_channel: create_signal::<Option<ChannelId>>(None),
    };

    let on_scroll = move |event: Event| {
        let el: HtmlElement = match event.current_target() {
            Some(t) => t.unchecked_into(),
            None => return,
        };

        const SCROLL_THRESHOLD: i32 = 80;

        let top = el.scroll_top();
        let sh = el.scroll_height();
        let ch = el.client_height();

        let fits_screen = sh <= ch + 20;
        let is_top = !fits_screen && top <= 20;
        let is_bottom = fits_screen || (sh - ch - top).abs() <= SCROLL_THRESHOLD;

        let Some(ch_id) = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id)) else {
            return;
        };

        if feed_state.initial_scroll_performed.get() {
            if is_bottom {
                if let Some(last_msg) = channel_context.messages.with(|m| m.last().cloned()) {
                    save_channel_last_read(
                        ch_id,
                        last_msg.id,
                        last_msg.created_at.unix_timestamp(),
                    );
                }
                save_channel_scroll_state(ch_id, true, None, 0);
                feed_state
                    .active_target_anchor
                    .set(Some(ChannelScrollAnchor::Bottom));
            } else {
                let (anchor_id, offset) = find_top_visible_message(&el);
                if let Some(a_id) = anchor_id {
                    save_channel_scroll_state(ch_id, false, Some(a_id), offset);
                    feed_state
                        .active_target_anchor
                        .set(Some(ChannelScrollAnchor::Message {
                            message_id: a_id,
                            offset,
                        }));
                }
            }
        }

        if is_top && !feed_state.is_loading_history.get() && feed_state.has_more_before.get() {
            console_log!("fetching older channel history before...");
            feed_state.is_loading_history.set(true);
            spawn_local_scoped(async move {
                let Some(ch_id) = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id))
                else {
                    feed_state.is_loading_history.set(false);
                    return;
                };
                let Some(first_dt) = channel_context
                    .messages
                    .with(|m| m.first().map(|msg| msg.created_at))
                else {
                    feed_state.is_loading_history.set(false);
                    return;
                };
                feed_state.pending_before_channel.set(Some(ch_id));
                let _ = WsService::channel_history_before(ch_id, first_dt).await;
            });
        }
        if is_bottom && feed_state.has_more_after.get() && !feed_state.is_loading_after.get() {
            feed_state.is_loading_after.set(true);
            spawn_local_scoped(async move {
                let Some(ch_id) = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id))
                else {
                    feed_state.is_loading_after.set(false);
                    return;
                };
                let Some(last_dt) = channel_context
                    .messages
                    .with(|m| m.last().map(|msg| msg.created_at))
                else {
                    feed_state.is_loading_after.set(false);
                    return;
                };
                feed_state.pending_after_channel.set(Some(ch_id));
                let _ = WsService::channel_history_after(ch_id, last_dt).await;
            });
        }
    };

    setup_channel_switch_effect(channel_context, container, feed_state);
    setup_gateway_messages_effect(
        channel_context,
        user_profile,
        modal_context,
        container,
        feed_state,
    );

    let on_back = move |_| {
        if let Some(ch) = channel_context.current.get_clone()
            && let Some(node) = container.try_get()
        {
            let el: HtmlElement = node.unchecked_into();
            persist_channel_scroll_position(ch.id, channel_context, &el);
        }
        channel_context.current.set(None);
        modal_context.selected_dm_name.set(None);
    };

    let enriched_messages = create_memo(move || {
        let cur_unread_marker = feed_state.unread_marker_id.get();
        channel_context.messages.with(|msgs| {
            server_context.members.with(|members| {
                user_profile.username.with(|my_username| {
                    user_profile.avatar.with(|my_avatar| {
                        user_profile.friends.with(|friends| {
                            compute_enriched_messages(
                                msgs,
                                members,
                                friends,
                                my_username,
                                my_avatar,
                                cur_unread_marker,
                            )
                        })
                    })
                })
            })
        })
    });

    view! {
        div(class="messages-area") {
            ChannelHeader(channel_name=channel_name, on_back=on_back)

            MessagesFeed(
                channel_name=channel_name,
                enriched_messages=enriched_messages,
                container=container,
                on_scroll=on_scroll,
            )

            ChatInputArea(
                on_send=move || send_channel_message(
                    channel_context,
                    modal_context,
                    draft_message,
                    user_profile,
                    Some(container),
                ),
            )
        }
    }
}
