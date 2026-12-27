use sycamore::{futures::spawn_local_scoped, prelude::*};

use crate::{
    cache::CacheService,
    components::common::{
        ChannelContext, ScreenWrapper, ServerContext, UiModalContext, UserProfileContext,
        VoiceContext, save_close_to_tray, save_show_greeting, save_show_quick_actions,
        save_windowed_mode,
    },
    gateway::service::WsService,
    http::api::Api,
};

use super::sync::{cache_member_avatars, sync_profile_to_context, sync_servers_to_context};

pub(super) fn setup_preference_effects(ui_modal_context: UiModalContext) {
    create_effect(move || {
        let theme = ui_modal_context.app_theme.get_clone();
        let customs = ui_modal_context.custom_themes.get_clone();
        theme.apply(&customs);
    });

    create_effect(move || {
        let pack = ui_modal_context.emoji_pack.get();
        pack.save();
    });

    create_effect(move || {
        let windowed = ui_modal_context.is_windowed_mode.get();
        save_windowed_mode(windowed);
    });

    create_effect(move || {
        let show_greeting = ui_modal_context.is_show_greeting.get();
        save_show_greeting(show_greeting);
    });

    create_effect(move || {
        crate::components::common::save_wrap_markdown(ui_modal_context.wrap_markdown.get());
    });

    create_effect(move || {
        let show_quick = ui_modal_context.is_show_quick_actions.get();
        save_show_quick_actions(show_quick);
    });

    create_effect(move || {
        let close_to_tray = ui_modal_context.is_close_to_tray.get();
        save_close_to_tray(close_to_tray);
        if crate::utils::is_tauri() {
            wasm_bindgen_futures::spawn_local(async move {
                let _ = crate::utils::invoke_command(
                    gilvave_core::dto::command::CommandArgs::SetCloseToTray {
                        enabled: close_to_tray,
                    }
                    .to_json(),
                )
                .await;
            });
        }
    });
}

pub(super) fn setup_server_members_effect(server_context: ServerContext) {
    let last_members_server_id = create_signal::<Option<gilvave_core::ids::ServerId>>(None);
    create_effect(move || {
        let current_srv_id = server_context
            .current
            .with(|s| s.as_ref().map(|srv| srv.id));
        if let Some(server_id) = current_srv_id {
            let already_loaded = last_members_server_id.get_untracked() == Some(server_id)
                && server_context.members.with_untracked(|m| !m.is_empty());
            if !already_loaded {
                last_members_server_id.set(Some(server_id));
                spawn_local_scoped(async move {
                    let _ = WsService::server_online(server_id).await;
                    if let Ok(members) = Api::get_members(server_id).await
                        && server_context
                            .current
                            .with_untracked(|s| s.as_ref().map(|srv| srv.id))
                            == Some(server_id)
                    {
                        cache_member_avatars(server_context, &members);
                        server_context.members.set(members);
                    }
                });
            }
        } else {
            last_members_server_id.set(None);
            server_context.members.set(vec![]);
            server_context
                .online_users
                .set(std::collections::HashSet::new());
        }
    });
}

pub(super) fn setup_home_session_and_gateway(
    screen_wrapper: ScreenWrapper,
    user_profile: UserProfileContext,
    ui_modal_context: UiModalContext,
    server_context: ServerContext,
    channel_context: ChannelContext,
    voice_context: VoiceContext,
) {
    let session_active = create_signal(false);
    let gw_listener_started = create_signal(false);

    create_effect(move || {
        if !screen_wrapper.is_home() {
            session_active.set(false);
            if crate::voice::VoiceManager::is_connected() {
                let uid = user_profile.user_id.get_untracked();
                wasm_bindgen_futures::spawn_local(async move {
                    crate::voice::VoiceManager::disconnect(voice_context, uid).await;
                });
            }
            return;
        }
        if session_active.get_untracked() {
            return;
        }
        session_active.set(true);

        // 1. Instant 0ms cache restore from localStorage & SQLite
        if let Some(storage) = web_sys::window()
            .and_then(|w| w.local_storage().ok())
            .flatten()
        {
            if let Ok(Some(name)) = storage.get_item("gilvave_cached_username") {
                user_profile.username.set(name);
            }
            if let Ok(Some(avatar)) = storage.get_item("gilvave_cached_avatar") {
                user_profile.avatar.set(avatar);
            }
            if let Ok(Some(banner)) = storage.get_item("gilvave_cached_banner") {
                user_profile.banner.set(banner);
            }
            if let Ok(Some(bio)) = storage.get_item("gilvave_cached_bio") {
                user_profile.bio.set(bio);
            }
            if let Ok(Some(id_str)) = storage.get_item("gilvave_cached_user_id")
                && let Ok(uuid) = gilvave_core::uuid::Uuid::parse_str(&id_str)
            {
                user_profile
                    .user_id
                    .set(Some(gilvave_core::ids::UserId::from(uuid)));
            }
        }

        spawn_local_scoped(async move {
            let cached = CacheService::get_cached_servers().await;
            if !cached.is_empty() && screen_wrapper.is_home() {
                server_context.list.set(cached);
            }
            let cached_friends = CacheService::get_cached_friends().await;
            if !cached_friends.is_empty() && screen_wrapper.is_home() {
                user_profile.friends.set(cached_friends);
            }
        });

        // 2. Start WebSocket background connection loop
        spawn_local_scoped(async move {
            let _ = WsService::listen_web_socket().await;
        });

        // 3. Initial network fetch & retry loop for delayed connections or empty cache
        spawn_local_scoped(async move {
            let servers_synced = sync_servers_to_context(server_context).await;
            let _ = sync_profile_to_context(user_profile).await;

            if !servers_synced && server_context.list.with(|l| l.is_empty()) {
                for delay_sec in [1, 2, 3, 5] {
                    gloo_timers::future::sleep(core::time::Duration::from_secs(delay_sec)).await;
                    if !screen_wrapper.is_home() || !server_context.list.with(|l| l.is_empty()) {
                        break;
                    }
                    if sync_servers_to_context(server_context).await {
                        let _ = sync_profile_to_context(user_profile).await;
                        break;
                    }
                }
            }
        });

        // 4. Subscribe to gateway events only once per mounted HomePanel
        if !gw_listener_started.get_untracked() {
            gw_listener_started.set(true);
            let mut gw_rx = crate::gateway::handler::subscribe_gateway_events();
            spawn_local_scoped(async move {
                use futures_util::StreamExt;
                while let Some(event) = gw_rx.next().await {
                    if !screen_wrapper.is_home() {
                        continue;
                    }
                    match event {
                        crate::gateway::handler::GatewayEvent::Connected => {
                            sync_servers_to_context(server_context).await;
                            sync_profile_to_context(user_profile).await;
                            if let Some(srv) = server_context.current.get_clone() {
                                let _ = WsService::server_online(srv.id).await;
                            }
                            crate::voice::VoiceManager::on_ws_reconnected(voice_context);
                        }
                        crate::gateway::handler::GatewayEvent::ServerOnline {
                            server_id,
                            online_users,
                        } => {
                            let is_current = server_context
                                .current
                                .with(|c| c.as_ref().map(|s| s.id) == Some(server_id));
                            if is_current {
                                server_context
                                    .online_users
                                    .set(online_users.into_iter().collect());
                            }
                        }
                        crate::gateway::handler::GatewayEvent::UserOnline { user_id } => {
                            server_context.online_users.update(|set| {
                                set.insert(user_id);
                            });
                        }
                        crate::gateway::handler::GatewayEvent::UserOffline { user_id } => {
                            server_context.online_users.update(|set| {
                                set.remove(&user_id);
                            });
                        }
                        crate::gateway::handler::GatewayEvent::Disconnected => {
                            if voice_context.current_channel_id.get_untracked().is_some() {
                                crate::voice::VoiceManager::on_ws_disconnected(
                                    voice_context,
                                    user_profile.user_id.get_untracked(),
                                );
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceCallMoved { channel_id }
                            if voice_context.current_channel_id.get_untracked()
                                == Some(channel_id) =>
                        {
                            crate::voice::VoiceManager::disconnect(
                                voice_context,
                                user_profile.user_id.get_untracked(),
                            )
                            .await;
                            crate::components::ui::context_menu::show_toast(
                                &ui_modal_context,
                                true,
                                "Голосовой звонок перенесён в другое окно.".into(),
                            );
                        }
                        crate::gateway::handler::GatewayEvent::VoiceRoomJoined {
                            channel_id,
                            participants,
                        } => {
                            voice_context.channel_participants.update(|map| {
                                map.insert(channel_id, participants.clone());
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                voice_context.participants.set(participants);
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceParticipantJoined {
                            channel_id,
                            participant,
                        } => {
                            let joined_user_id = participant.user_id;
                            voice_context.channel_participants.update(|map| {
                                let list = map.entry(channel_id).or_default();
                                list.retain(|p| p.user_id != participant.user_id);
                                list.push(participant.clone());
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                voice_context.participants.update(|list| {
                                    list.retain(|p| p.user_id != participant.user_id);
                                    list.push(participant);
                                });
                            }
                            if let Some(srv_id) = server_context
                                .current
                                .with_untracked(|s| s.as_ref().map(|srv| srv.id))
                            {
                                let is_current_srv_voice = channel_context
                                    .voice
                                    .with_untracked(|chs| chs.iter().any(|c| c.id == channel_id));
                                let known_member = server_context.members.with_untracked(|m| {
                                    m.iter().any(|mem| mem.user_id == joined_user_id)
                                });
                                if is_current_srv_voice && !known_member {
                                    spawn_local_scoped(async move {
                                        if let Ok(members) = Api::get_members(srv_id).await
                                            && server_context
                                                .current
                                                .with_untracked(|s| s.as_ref().map(|srv| srv.id))
                                                == Some(srv_id)
                                        {
                                            cache_member_avatars(server_context, &members);
                                            server_context.members.set(members);
                                        }
                                    });
                                }
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceParticipantLeft {
                            channel_id,
                            user_id,
                        } => {
                            voice_context.channel_participants.update(|map| {
                                if let Some(list) = map.get_mut(&channel_id) {
                                    list.retain(|p| p.user_id != user_id);
                                }
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                crate::voice::VoiceManager::remove_participant_audio(user_id);
                                voice_context.remote_video_streams.update(|map| {
                                    map.remove(&user_id);
                                });
                                voice_context.remote_screen_streams.update(|map| {
                                    map.remove(&user_id);
                                });
                                voice_context.remote_screen_audio_streams.update(|map| {
                                    map.remove(&user_id);
                                });
                                voice_context.remote_track_codecs.update(|map| {
                                    map.remove(&(
                                        user_id,
                                        gilvave_core::dto::voice::VoiceVideoTrackKind::Camera,
                                    ));
                                    map.remove(&(
                                        user_id,
                                        gilvave_core::dto::voice::VoiceVideoTrackKind::Screen,
                                    ));
                                });
                                if voice_context.selected_screen_user_id.get() == Some(user_id) {
                                    voice_context.selected_screen_user_id.set(None);
                                }
                                if voice_context.pinned_user_id.get() == Some(user_id) {
                                    voice_context.pinned_user_id.set(None);
                                }
                                voice_context.participants.update(|list| {
                                    list.retain(|p| p.user_id != user_id);
                                });
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceStateUpdate {
                            channel_id,
                            user_id,
                            is_muted,
                            is_deafened,
                        } => {
                            voice_context.channel_participants.update(|map| {
                                if let Some(list) = map.get_mut(&channel_id)
                                    && let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                {
                                    p.is_muted = is_muted;
                                    p.is_deafened = is_deafened;
                                }
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                voice_context.participants.update(|list| {
                                    if let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                    {
                                        p.is_muted = is_muted;
                                        p.is_deafened = is_deafened;
                                    }
                                });
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceSpeaking {
                            channel_id,
                            user_id,
                            is_speaking,
                        } => {
                            voice_context.channel_participants.update(|map| {
                                if let Some(list) = map.get_mut(&channel_id)
                                    && let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                {
                                    p.is_speaking = is_speaking;
                                }
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                voice_context.participants.update(|list| {
                                    if let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                    {
                                        p.is_speaking = is_speaking;
                                    }
                                });
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceVideoState {
                            channel_id,
                            user_id,
                            is_camera_on,
                            is_screen_sharing,
                        } => {
                            voice_context.channel_participants.update(|map| {
                                if let Some(list) = map.get_mut(&channel_id)
                                    && let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                {
                                    p.is_camera_on = is_camera_on;
                                    p.is_screen_sharing = is_screen_sharing;
                                }
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                if !is_camera_on {
                                    voice_context.remote_video_streams.update(|map| {
                                        map.remove(&user_id);
                                    });
                                    voice_context.remote_track_codecs.update(|map| {
                                        map.remove(&(
                                            user_id,
                                            gilvave_core::dto::voice::VoiceVideoTrackKind::Camera,
                                        ));
                                    });
                                }
                                if !is_screen_sharing {
                                    voice_context.remote_screen_streams.update(|map| {
                                        map.remove(&user_id);
                                    });
                                    voice_context.remote_screen_audio_streams.update(|map| {
                                        map.remove(&user_id);
                                    });
                                    voice_context.remote_track_codecs.update(|map| {
                                        map.remove(&(
                                            user_id,
                                            gilvave_core::dto::voice::VoiceVideoTrackKind::Screen,
                                        ));
                                    });
                                    if voice_context.selected_screen_user_id.get() == Some(user_id)
                                    {
                                        voice_context.selected_screen_user_id.set(None);
                                    }
                                }
                                voice_context.participants.update(|list| {
                                    if let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                    {
                                        p.is_camera_on = is_camera_on;
                                        p.is_screen_sharing = is_screen_sharing;
                                    }
                                });

                                if is_camera_on || is_screen_sharing {
                                    crate::voice::VoiceManager::try_match_pending_video_tracks(
                                        user_id,
                                        is_camera_on,
                                        is_screen_sharing,
                                        voice_context,
                                    );
                                }
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceTrackCodec {
                            channel_id,
                            user_id,
                            track_kind,
                            codec,
                        } => {
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                voice_context.remote_track_codecs.update(|map| {
                                    map.insert((user_id, track_kind), codec);
                                });
                            }
                            crate::voice::VoiceManager::apply_remote_track_codec(
                                channel_id, user_id, track_kind, codec,
                            );
                        }
                        crate::gateway::handler::GatewayEvent::VoiceStreamQualityUpdate {
                            channel_id,
                            user_id,
                            track_kind,
                            quality,
                        } => {
                            voice_context.channel_participants.update(|map| {
                                if let Some(list) = map.get_mut(&channel_id)
                                    && let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                {
                                    match track_kind {
                                        gilvave_core::dto::voice::VoiceVideoTrackKind::Camera => {
                                            p.camera_quality = Some(quality);
                                        }
                                        gilvave_core::dto::voice::VoiceVideoTrackKind::Screen => {
                                            p.screen_quality = Some(quality);
                                        }
                                    }
                                }
                            });
                            if voice_context.current_channel_id.get() == Some(channel_id) {
                                voice_context.participants.update(|list| {
                                    if let Some(p) = list.iter_mut().find(|p| p.user_id == user_id)
                                    {
                                        match track_kind {
                                            gilvave_core::dto::voice::VoiceVideoTrackKind::Camera => {
                                                p.camera_quality = Some(quality);
                                            }
                                            gilvave_core::dto::voice::VoiceVideoTrackKind::Screen => {
                                                p.screen_quality = Some(quality);
                                            }
                                        }
                                    }
                                });
                            }
                        }
                        crate::gateway::handler::GatewayEvent::VoiceRoomReassigned {
                            channel_id,
                        } if voice_context.current_channel_id.get_untracked()
                            == Some(channel_id) =>
                        {
                            crate::voice::VoiceManager::on_room_reassigned(
                                channel_id,
                                voice_context,
                                user_profile,
                            );
                        }
                        crate::gateway::handler::GatewayEvent::VoiceSignal {
                            channel_id,
                            signal,
                        } if voice_context.current_channel_id.get() == Some(channel_id) => {
                            crate::voice::VoiceManager::enqueue_signal(channel_id, signal);
                        }
                        _ => {}
                    }
                }
            });
        }
    });
}
