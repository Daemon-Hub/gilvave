use sycamore::prelude::*;

use crate::components::{
    common::{
        ChannelContext, ServerContext, UserProfileContext, VoiceContext, classes,
        resolve_user_avatar,
    },
    ui::icons::{HashIcon, Volume2Icon},
};
use gilvave_core::dto::servers::channels::{ChannelType, ChannelView};

#[component(inline_props)]
fn MiniVoiceMember(participant: gilvave_core::dto::voice::VoiceParticipantView) -> View {
    let user_profile = use_context::<UserProfileContext>();
    let server_context = use_context::<ServerContext>();
    let user_id = participant.user_id;
    let initial = participant
        .username
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    let is_speaking = participant.is_speaking && !participant.is_muted;
    let username = participant.username;

    let avatar_memo =
        create_memo(move || resolve_user_avatar(user_id, user_profile, server_context));

    view! {
        div(class=classes(vec![
            "channel-voice-member".into(),
            ("speaking", is_speaking.into()).into(),
            ("muted", participant.is_muted.into()).into(),
        ])) {
            (move || {
                let avatar = avatar_memo.get_clone();
                if !avatar.is_empty() {
                    view! { img(src=avatar, class="voice-member-avatar", alt="") }
                } else {
                    let init = initial.clone();
                    view! { span(class="voice-member-initial") { (init) } }
                }
            })
            span(class="voice-member-name") { (username) }
        }
    }
}

#[component(inline_props)]
pub fn ChannelItem(channel_view: ChannelView) -> View {
    let channel_name = channel_view.name.clone();
    let channel_name_attr = channel_name.clone();
    let channel_id = channel_view.id;
    let channel_type = channel_view.r#type;
    let is_voice = channel_type == ChannelType::VOICE;
    let channel_signal = create_signal(channel_view);

    let context = use_context::<ChannelContext>();
    let voice_ctx = use_context::<VoiceContext>();

    let is_active = create_memo(move || {
        context
            .current
            .with(|c| c.as_ref().is_some_and(|channel| channel.id == channel_id))
    });

    let channel_members = create_memo(move || {
        voice_ctx
            .channel_participants
            .with(|map| map.get(&channel_id).cloned().unwrap_or_default())
    });

    let has_voice_members =
        create_memo(move || is_voice && !channel_members.with(|m| m.is_empty()));

    let on_click = move |_| {
        let channel_item = channel_signal.get_clone();
        let channel_item_id = channel_item.id;

        let context = use_context::<ChannelContext>();
        if let Some(prev) = context.current.with(|c| c.as_ref().cloned())
            && prev.id == channel_item_id
        {
            return;
        }

        web_sys::console::log_1(
            &format!("[CHANNEL_ITEM] clicked channel: {channel_item_id}").into(),
        );
        context.current.set(Some(channel_item));
    };

    view! {
        div(class="channel-item-wrapper") {
            div(
                class=classes(vec![
                    "channel-item".into(),
                    ("voice", is_voice.into()).into(),
                    ("active", is_active.into()).into(),
                ]),
                data-channel-id=channel_id.to_string(),
                data-channel-name=channel_name_attr,
                on:click=on_click,
            ) {
                span(class="channel-icon") {
                    (if is_voice {
                        view! { Volume2Icon() }
                    } else {
                        view! { HashIcon() }
                    })
                }
                span(class="channel-name-text") {
                    (channel_name)
                }
            }

            (if has_voice_members.get() {
                view! {
                    div(class="channel-voice-members") {
                        Keyed(
                            list=channel_members,
                            view=|p| view! { MiniVoiceMember(participant=p) },
                            key=|p| p.user_id,
                        )
                    }
                }
            } else {
                view! {}
            })
        }
    }
}
