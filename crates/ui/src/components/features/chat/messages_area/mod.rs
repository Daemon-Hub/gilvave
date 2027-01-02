//! Message feed container, reactive unread dividers, and gateway synchronization.

mod effects;
pub mod enriched;
pub mod feed;
pub mod header;
mod history;

use sycamore::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Event;

use self::effects::{ChannelFeedState, setup_channel_switch_effect, setup_gateway_messages_effect};
use self::enriched::{Avatars, compute_enriched_messages};
use self::feed::MessagesFeed;
use self::header::ChannelHeader;
use self::history::{History, Load};
use super::chat_input_area::send_channel_message;
use crate::components::common::{
    ChannelContext, ServerContext, UiModalContext, UserProfileContext,
};

// Re-export for seamless backwards compatibility
pub use super::chat_input_area::ChatInputArea;
pub use super::expanded_editor_modal::ExpandedMessageEditorModal;

#[derive(Clone, Copy)]
pub(super) struct ReplyNavigation(ChannelFeedState);

impl ReplyNavigation {
    pub fn open(self, id: gilvave_core::ids::MessageId) {
        self.0.open_reply(id);
    }
}

#[component()]
pub fn MessagesArea() -> View {
    let channel_context = use_context::<ChannelContext>();
    let server_context = use_context::<ServerContext>();
    let user_profile = use_context::<UserProfileContext>();
    let modal_context = use_context::<UiModalContext>();
    let channel_name = create_selector(move || {
        channel_context.current.with(|c| {
            c.as_ref()
                .map_or_else(|| "<UNKNOWN>".into(), |ch| ch.name.clone())
        })
    });

    let draft_message = modal_context.draft_message;
    let container = create_node_ref();

    let feed_state = ChannelFeedState {
        channels: channel_context,
        modal: modal_context,
        container,
        unread_marker_id: create_signal(None),
        restoring: create_signal(None),
        saved_read_marker: create_signal(None),
        history: create_signal(History::default()),
        position_timer: create_signal(None),
        resize_anchor: create_signal(None),
    };
    provide_context(ReplyNavigation(feed_state));
    let on_scroll = move |event: Event| {
        if let Some(el) = event.current_target() {
            feed_state.scroll(el.unchecked_into());
        }
    };
    on_mount(move || feed_state.observe_size());
    setup_gateway_messages_effect(feed_state);
    setup_channel_switch_effect(feed_state);
    let on_back = move |_| {
        channel_context.current.set(None);
        modal_context.selected_dm_name.set(None);
    };
    let at_start = create_selector(move || {
        feed_state.history.with(|h| {
            !h.older && matches!(h.load, Load::Idle) && feed_state.restoring.get().is_none()
        })
    });
    let retry = create_selector(move || {
        feed_state.history.with(|h| match h.load {
            Load::Failed(position) => Some(position),
            _ => None,
        })
    });
    let newer = create_selector(move || feed_state.history.with(|h| h.newer));

    let avatars = create_memo(move || {
        let me = user_profile.user_id.get();
        server_context.members.with(|members| {
            user_profile.friends.with(|friends| {
                user_profile.username.with(|username| {
                    user_profile.display_name.with(|display_name| {
                        user_profile.avatar.with(|avatar| {
                            Avatars::new(members, friends, me, username, display_name, avatar)
                        })
                    })
                })
            })
        })
    });
    let enriched_messages = create_memo(move || {
        let unread = feed_state.unread_marker_id.get();
        channel_context
            .messages
            .with(|msgs| avatars.with(|avatars| compute_enriched_messages(msgs, avatars, unread)))
    });

    view! {
        div(class="messages-area", data-wrap-markdown=move || if modal_context.wrap_markdown.get() { "true" } else { "false" }) {
            ChannelHeader(channel_name=channel_name, on_back=on_back)

            MessagesFeed(
                channel_name=channel_name,
                enriched_messages=enriched_messages,
                container=container,
                at_start=at_start,
                on_scroll=on_scroll,
            )

            (if let Some(position) = retry.get() {
                view! {
                    button(class="history-action", on:click=move |_| feed_state.request(position)) {
                        "Повторить загрузку сообщений"
                    }
                }
            } else if newer.get() {
                view! {
                    button(class="history-action", on:click=move |_| {
                        feed_state.jump_to_latest();
                    }) { "К последним сообщениям ↓" }
                }
            } else { view! {} })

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
