//! Authenticated workspace container (sidebar, channels, chat, members, modals, search bar).

mod gestures;
mod header;
mod peel_corner;

pub(crate) use header::header_server_view;
pub(crate) use peel_corner::SidebarCornerPeel;

use gestures::{setup_android_back_button, use_swipe_gestures};
use sycamore::{futures::spawn_local_scoped, prelude::*};

use gilvave_core::dto::{
    messages::MessageView,
    servers::{
        MemberView, Server, ServerSmallPart,
        channels::{ChannelType, ChannelView},
    },
};

use crate::{
    cache::CacheService,
    components::{
        common::{
            AppTheme, ChannelContext, CreateServerContext, CreateServerOrigin, CustomTheme,
            EmojiPack, HomeTab, ModalView, OverviewTab, ScreenWrapper, ServerContext,
            UiModalContext, UserProfileContext, VoiceConnectionStatus, VoiceContext, classes,
            is_mobile_device, load_close_to_tray, load_show_greeting, load_show_quick_actions,
            load_windowed_mode, save_close_to_tray, save_show_greeting, save_show_quick_actions,
            save_windowed_mode,
        },
        features::{
            channels::{
                channel_panel::ChannelPanel, create_channel_modal::CreateChannelModal,
                voice_channel_area::VoiceChannelArea,
            },
            chat::{
                forward_modal::ForwardMessageModal,
                messages_area::{ExpandedMessageEditorModal, MessagesArea},
            },
            home::{home_dashboard::HomeDashboard, home_nav_panel::HomeNavPanel},
            members::members_panel::MembersPanel,
            profile::{ProfileSettingsModal, ThemeCatalogModal, ThemeJsonEditorModal},
            servers::{ServerOverviewModal, ServerSettingsModal, ServerSidebar, SidebarControls},
        },
        ui::icons::{CloseSmallIcon, HashIcon, HomeIcon},
    },
    gateway::service::WsService,
    http::api::Api,
};

#[component]
pub fn HomePanel() -> View {
    let screen_wrapper = use_context::<ScreenWrapper>();
    let is_home_screen: MaybeDyn<bool> = (move || screen_wrapper.is_home()).into();

    let user_profile = UserProfileContext {
        user_id: create_signal(None),
        username: create_signal(String::default()),
        avatar: create_signal(String::default()),
        banner: create_signal(String::default()),
        bio: create_signal(String::default()),
        is_muted: create_signal(false),
        is_deafened: create_signal(false),
        friends: create_signal(Vec::new()),
    };
    provide_context(user_profile);

    let initial_custom_themes = CustomTheme::load_all();
    CustomTheme::sync_preview_styles(&initial_custom_themes);

    let ui_modal_context = UiModalContext {
        is_server_settings_open: create_signal(false),
        is_create_channel_open: create_signal(false),
        create_channel_type: create_signal(ChannelType::TEXT),
        is_profile_settings_open: create_signal(false),
        selected_dm_name: create_signal(None),
        home_tab: create_signal(HomeTab::Chats),
        draft_message: create_signal(String::new()),
        is_message_editor_open: create_signal(false),
        app_theme: create_signal(AppTheme::load_saved()),
        custom_themes: create_signal(initial_custom_themes),
        emoji_pack: create_signal(EmojiPack::load_saved()),
        is_windowed_mode: create_signal(load_windowed_mode()),
        is_close_to_tray: create_signal(load_close_to_tray()),
        is_show_greeting: create_signal(load_show_greeting()),
        is_show_quick_actions: create_signal(load_show_quick_actions()),
        is_theme_catalog_open: create_signal(false),
        is_theme_json_editor_open: create_signal(false),
        theme_json_editor_content: create_signal(String::new()),
        replying_to: create_signal(None),
        editing_message: create_signal(None),
        forwarding_message: create_signal(None),
        is_forward_modal_open: create_signal(false),
        is_server_overview_open: create_signal(false),
        server_overview_tab: create_signal(OverviewTab::Saved),
        toast_message: create_signal(None),
        lightbox_image: create_signal(None),
        active_fullscreen_video: create_signal(None),
        pending_attachments: create_signal(Vec::new()),
        pending_deleted_file_ids: create_signal(Vec::new()),
        is_uploading_attachment: create_signal(false),
    };
    provide_context(ui_modal_context);

    let create_server_context = CreateServerContext {
        is_modal_open: create_signal(false),
        modal_view: create_signal(ModalView::Home),
        server_name: create_signal(String::new()),
        is_public: create_signal(true),
        public_servers: create_signal::<Vec<Server>>(vec![]),
        expanded_id: create_signal::<Option<gilvave_core::ids::ServerId>>(None),
        from_dashboard: create_signal(false),
        origin: create_signal(CreateServerOrigin::Sidebar),
        public_servers_page: create_signal(1),
        has_more_public_servers: create_signal(false),
    };
    provide_context(create_server_context);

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

    let server_context = ServerContext {
        current: create_signal::<Option<Server>>(None),
        list: create_signal::<Vec<ServerSmallPart>>(vec![]),
        members: create_signal::<Vec<MemberView>>(vec![]),
        online_users: create_signal::<std::collections::HashSet<gilvave_core::ids::UserId>>(
            std::collections::HashSet::new(),
        ),
        known_avatars: create_signal::<std::collections::HashMap<gilvave_core::ids::UserId, String>>(
            std::collections::HashMap::new(),
        ),
    };
    provide_context(server_context);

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

    let channel_context = ChannelContext {
        text: create_signal::<Vec<ChannelView>>(vec![]),
        voice: create_signal::<Vec<ChannelView>>(vec![]),
        current: create_signal::<Option<ChannelView>>(None),
        messages: create_signal::<Vec<MessageView>>(vec![]),
        is_direct_exists: create_signal::<Option<bool>>(None),
    };
    provide_context(channel_context);

    let cached_codec = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
        .and_then(|s| s.get_item("gilvave_video_codec").ok().flatten())
        .map(|val| match val.as_str() {
            "VP8" => gilvave_core::dto::voice::VideoCodecPreference::Vp8,
            "H264" => gilvave_core::dto::voice::VideoCodecPreference::H264,
            "VP9" => gilvave_core::dto::voice::VideoCodecPreference::Vp9,
            "AV1" => gilvave_core::dto::voice::VideoCodecPreference::Av1,
            _ => gilvave_core::dto::voice::VideoCodecPreference::Vp8,
        })
        .unwrap_or_default();

    let cached_screen_volume = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
        .and_then(|s| s.get_item("gilvave_screen_volume").ok().flatten())
        .and_then(|val| val.parse::<f64>().ok())
        .map(|v| v.clamp(0.0, 1.0))
        .unwrap_or(1.0);

    let cached_screen_quality = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
        .and_then(|s| s.get_item("gilvave_screen_quality").ok().flatten())
        .and_then(|val| {
            serde_json::from_str::<gilvave_core::dto::voice::VideoStreamQuality>(&val).ok()
        })
        .unwrap_or_else(gilvave_core::dto::voice::VideoStreamQuality::default_screen);

    let cached_camera_quality = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
        .and_then(|s| s.get_item("gilvave_camera_quality").ok().flatten())
        .and_then(|val| {
            serde_json::from_str::<gilvave_core::dto::voice::VideoStreamQuality>(&val).ok()
        })
        .unwrap_or_else(gilvave_core::dto::voice::VideoStreamQuality::default_camera);

    let cached_camera_id = web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
        .and_then(|s| s.get_item("gilvave_selected_camera_id").ok().flatten())
        .filter(|val| !val.trim().is_empty());

    let voice_context = VoiceContext {
        current_channel_id: create_signal(None),
        connection_status: create_signal(VoiceConnectionStatus::Disconnected),
        participants: create_signal(Vec::new()),
        is_speaking: create_signal(false),
        is_camera_on: create_signal(false),
        is_screen_sharing: create_signal(false),
        is_screen_audio_enabled: create_signal(false),
        screen_volume: create_signal(cached_screen_volume),
        is_screen_muted: create_signal(false),
        video_codec_preference: create_signal(cached_codec),
        local_camera_stream: create_signal(None),
        local_screen_stream: create_signal(None),
        remote_video_streams: create_signal(std::collections::HashMap::new()),
        remote_screen_streams: create_signal(std::collections::HashMap::new()),
        remote_screen_audio_streams: create_signal(std::collections::HashMap::new()),
        remote_track_codecs: create_signal(std::collections::HashMap::new()),
        pinned_user_id: create_signal(None),
        selected_screen_user_id: create_signal(None),
        is_focus_mode: create_signal(false),
        channel_participants: create_signal(std::collections::HashMap::new()),
        user_volumes: create_signal(std::collections::HashMap::new()),
        is_capture_picker_open: create_signal(false),
        capture_targets: create_signal(Vec::new()),
        screen_quality: create_signal(cached_screen_quality),
        camera_quality: create_signal(cached_camera_quality),
        actual_screen_stats: create_signal(None),
        actual_camera_stats: create_signal(None),
        is_switching_quality: create_signal(false),
        available_cameras: create_signal(Vec::new()),
        selected_camera_id: create_signal(cached_camera_id),
        active_camera_capabilities: create_signal(None),
    };
    provide_context(voice_context);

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

    let handle_home_click = move |_| {
        let ch_context = use_context::<ChannelContext>();
        let active_channel_id = ch_context.current.with(|c| c.as_ref().map(|ch| ch.id));
        ch_context.current.set(None);
        if let Some(channel_id) = active_channel_id {
            spawn_local_scoped(async move {
                let _ = WsService::left_channel(channel_id).await;
            });
        }
        let context = use_context::<ServerContext>();
        context.current.set(None);
        context.online_users.set(std::collections::HashSet::new());
        let m_ctx = use_context::<UiModalContext>();
        m_ctx.selected_dm_name.set(None);
    };

    let is_home_active = create_memo(move || server_context.current.with(|c| c.is_none()));
    let home_pill_class = move || {
        if is_home_active.get() {
            "home-pill active"
        } else {
            "home-pill"
        }
    };
    let home_btn_class = move || {
        if is_home_active.get() {
            "home-avatar-btn active"
        } else {
            "home-avatar-btn"
        }
    };

    let discord_content_class = create_memo(move || {
        if server_context.current.with(|c| c.is_some()) {
            "discord-content in-server"
        } else {
            match ui_modal_context.home_tab.get() {
                HomeTab::Chats => "discord-content in-home show-chats",
                HomeTab::Dashboard => "discord-content in-home show-dashboard",
            }
        }
    });

    let is_server_settings_open = ui_modal_context.is_server_settings_open;
    let is_create_channel_open = ui_modal_context.is_create_channel_open;
    let is_profile_settings_open = ui_modal_context.is_profile_settings_open;
    let is_theme_catalog_open = ui_modal_context.is_theme_catalog_open;
    let is_theme_json_editor_open = ui_modal_context.is_theme_json_editor_open;
    let is_message_editor_open = ui_modal_context.is_message_editor_open;
    let is_forward_modal_open = ui_modal_context.is_forward_modal_open;
    let is_server_overview_open = ui_modal_context.is_server_overview_open;
    let is_fullbleed: MaybeDyn<bool> =
        (move || is_mobile_device() || !ui_modal_context.is_windowed_mode.get()).into();

    let active_channel_type = create_memo(move || {
        channel_context
            .current
            .with(|c| c.as_ref().map(|ch| ch.r#type))
    });

    let should_show_members = create_memo(move || {
        let is_server_selected = server_context.current.with(|c| c.is_some());
        let in_voice = active_channel_type.get() == Some(ChannelType::VOICE)
            || voice_context.current_channel_id.get().is_some();
        is_server_selected && !in_voice
    });

    let context_menu_ctx = use_context::<crate::components::ui::ContextMenuContext>();
    let on_context_menu = move |event: web_sys::MouseEvent| {
        crate::components::ui::context_menu::handle_global_context_menu(
            &event,
            &context_menu_ctx,
            Some(&ui_modal_context),
            Some(&channel_context),
            Some(&server_context),
            Some(&user_profile),
        );
    };

    // Android hardware back button handler
    setup_android_back_button(ui_modal_context, channel_context, create_server_context);

    // Mobile swipe gestures
    let (on_touch_start, on_touch_end) =
        use_swipe_gestures(channel_context, ui_modal_context, server_context);

    view! {
        div(
            class=classes(vec![
                "discord-container".into(),
                "home-panel-container".into(),
                ("active", is_home_screen.clone()).into(),
                ("fullbleed", is_fullbleed.clone()).into(),
            ]),
            on:contextmenu=on_context_menu,
            on:touchstart=on_touch_start,
            on:touchend=on_touch_end,
        ) {
            div(class="discord-sidebar") {
                div(class="discord-sidebar-top") {
                    div(class="home-button-wrapper") {
                        div(class=home_pill_class)
                        button(
                            class=home_btn_class,
                            on:click=handle_home_click,
                            title="Главная (Личные сообщения и друзья)",
                        ) {
                            div(class="home-avatar-inner") {
                                (if user_profile.avatar.with(|a| !a.is_empty()) {
                                    let av = user_profile.avatar.get_clone();
                                    view! { img(src=av, alt="") }
                                } else {
                                    let initial = user_profile.username.with(|u| u.chars().next().unwrap_or('?').to_uppercase().to_string());
                                    view! { span { (initial) } }
                                })
                            }
                            div(class="home-badge") {
                                HomeIcon()
                            }
                        }
                    }

                    SidebarCornerPeel()
                }

                div(class="discord-sidebar-servers") {
                    ServerSidebar()
                }

                div(class="discord-sidebar-bottom") {
                    div(class="separator")
                    SidebarControls()
                }
            }

            div(class="discord-main") {
                div(class="discord-header") {
                    (header_server_view(server_context.current, ui_modal_context))

                    div(class="search-bar") {
                        span(class="search-bar-icon") {
                            svg(viewBox="0 0 24 24") {
                                circle(cx="11", cy="11", r="7")
                                line(x1="20", y1="20", x2="16.35", y2="16.35")
                            }
                        }
                        input(
                            r#type="text",
                            class="search-bar-input",
                            placeholder="Поиск...",
                        )
                        span(class="search-bar-shortcut") { "Ctrl K" }
                    }
                }

                div(class=discord_content_class) {
                    (if server_context.current.with(|c| c.is_some()) {
                        view! {
                            ChannelPanel()

                            (match active_channel_type.get() {
                                Some(ChannelType::TEXT) | Some(ChannelType::DIRECT) => view! { MessagesArea() },
                                Some(ChannelType::VOICE) => view! { VoiceChannelArea() },
                                None => view! {
                                    div(class="no-channel-selected") {
                                        div(class="no-channel-content") {
                                            span(class="no-channel-icon") { HashIcon() }
                                            h3 { "Выберите канал" }
                                            p { "Выберите текстовый или голосовой канал в списке слева, чтобы начать общение." }
                                        }
                                    }
                                },
                            })
                        }
                    } else {
                        view! {
                            HomeNavPanel()
                            HomeDashboard()
                        }
                    })
                }
            }

            (move || {
                if should_show_members.get() {
                    view! { MembersPanel() }
                } else {
                    view! {}
                }
            })
        }

        (move || if is_server_settings_open.get() {
            view! { ServerSettingsModal() }
        } else {
            view! {}
        })
        (move || if is_create_channel_open.get() {
            view! { CreateChannelModal() }
        } else {
            view! {}
        })
        (move || if is_profile_settings_open.get() {
            view! { ProfileSettingsModal() }
        } else {
            view! {}
        })
        (move || if is_theme_catalog_open.get() {
            view! { ThemeCatalogModal() }
        } else {
            view! {}
        })
        (move || if is_theme_json_editor_open.get() {
            view! { ThemeJsonEditorModal() }
        } else {
            view! {}
        })
        (move || if is_message_editor_open.get() {
            view! { ExpandedMessageEditorModal() }
        } else {
            view! {}
        })
        (move || if is_forward_modal_open.get() {
            view! { ForwardMessageModal() }
        } else {
            view! {}
        })
        (move || if is_server_overview_open.get() {
            view! { ServerOverviewModal() }
        } else {
            view! {}
        })
        (move || if let Some((is_err, msg)) = ui_modal_context.toast_message.get_clone() {
            let alert_class = if is_err {
                "global-toast-notification error"
            } else {
                "global-toast-notification success"
            };
            let toast_sig = ui_modal_context.toast_message;
            view! {
                div(class=alert_class) {
                    span(class="toast-text") { (msg) }
                    button(
                        class="toast-close-btn",
                        on:click=move |_| toast_sig.set(None),
                    ) {
                        CloseSmallIcon()
                    }
                }
            }
        } else {
            view! {}
        })
        (move || if let Some(active) = ui_modal_context.active_fullscreen_video.get_clone() {
            view! {
                crate::components::features::chat::attachments::FullscreenVideoModal(active=active)
            }
        } else {
            view! {}
        })
        (move || if ui_modal_context.lightbox_image.with(|img| img.is_some()) {
            view! {
                ImageLightbox(lightbox_sig=ui_modal_context.lightbox_image)
            }
        } else {
            view! {}
        })
    }
}

#[component(inline_props)]
fn ImageLightbox(lightbox_sig: Signal<Option<(String, String)>>) -> View {
    let Some((src, alt)) = lightbox_sig.get_clone() else {
        return view! {};
    };
    let is_vid = crate::components::common::media::is_video_source(&src, &alt);
    let canonical_url = if src.starts_with("http://") || src.starts_with("https://") {
        src.clone()
    } else if let Some(fid) = crate::components::common::media::parse_file_id_from_url(&src) {
        format!("{}/files/{}", gilvave_core::settings::BASE_HTTP_URL, fid)
    } else if src.starts_with('/') {
        format!("{}{}", gilvave_core::settings::BASE_HTTP_URL, src)
    } else {
        src.clone()
    };
    let is_ready = src.starts_with("data:") || src.starts_with("blob:");
    let is_remote = crate::utils::is_tauri() && !is_ready;
    let is_loading = create_signal(false);
    let is_img_error = create_signal(false);
    let src_sig = create_signal(canonical_url.clone());
    let alt_sig = create_signal(alt.clone());

    if is_remote {
        let src_for_cache = canonical_url.clone();
        let alt_for_cache = alt.clone();
        let fid = crate::components::common::media::parse_file_id_from_url(&src_for_cache)
            .map(|id| id.to_string())
            .unwrap_or_else(|| {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                src_for_cache.hash(&mut hasher);
                format!("{:016x}", hasher.finish())
            });
        let cmd = gilvave_core::dto::command::CommandArgs::GetCachedMedia {
            file_id: fid,
            filename: alt_for_cache,
            download_url: Some(src_for_cache.clone()),
        };
        wasm_bindgen_futures::spawn_local(async move {
            if let gilvave_core::dto::command::CommandResult::Ok(
                gilvave_core::dto::command::CommandResponse::GetCachedMedia(Some(data_url)),
            ) = crate::utils::invoke_command(cmd.to_json()).await
                && is_img_error.get_untracked()
            {
                src_sig.set(data_url);
                is_img_error.set(false);
            }
        });
    }

    view! {
        div(
            class="chat-image-lightbox-overlay",
            on:click=move |e: web_sys::MouseEvent| {
                if let Some(target) = e.target()
                    && let Some(current) = e.current_target()
                    && target == current
                {
                    lightbox_sig.set(None);
                }
            },
        ) {
            div(class="lightbox-content", on:click=move |e: web_sys::MouseEvent| e.stop_propagation()) {
                button(
                    class="lightbox-close-btn",
                    title="Закрыть (Esc)",
                    on:click=move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        lightbox_sig.set(None);
                    },
                ) {
                    CloseSmallIcon()
                }
                (if is_vid {
                    view! {
                        video(
                            class="lightbox-full-video",
                            src=move || src_sig.get_clone(),
                            title=move || alt_sig.get_clone(),
                            controls=true,
                            autoplay=true,
                            playsinline=true,
                        )
                    }
                } else {
                    view! {
                        (move || if is_loading.get() {
                            view! {
                                div(class="lightbox-loading-box") {
                                    div(class="chat-media-spinner")
                                    span(class="lightbox-loading-text") { "Загрузка изображения..." }
                                }
                            }
                        } else if is_img_error.get() {
                            view! {
                                div(class="lightbox-error-box") {
                                    svg(
                                        viewBox="0 0 24 24",
                                        fill="none",
                                        stroke="currentColor",
                                        "stroke-width"="2",
                                        "stroke-linecap"="round",
                                        "stroke-linejoin"="round",
                                        class="lightbox-error-icon",
                                    ) {
                                        circle(cx="12", cy="12", r="10")
                                        line(x1="12", y1="8", x2="12", y2="12")
                                        line(x1="12", y1="16", x2="12.01", y2="16")
                                    }
                                    span(class="lightbox-error-title") { "Не удалось загрузить изображение" }
                                    span(class="lightbox-error-sub") { (alt_sig.get_clone()) }
                                }
                            }
                        } else {
                            view! {
                                img(
                                    class="lightbox-full-img",
                                    src=move || src_sig.get_clone(),
                                    alt=move || alt_sig.get_clone(),
                                    on:error=move |_| {
                                        if src_sig.with_untracked(|s| !s.is_empty()) {
                                            is_img_error.set(true);
                                        }
                                    },
                                )
                            }
                        })
                    }
                })
            }
        }
    }
}

fn cache_member_avatars(server_context: ServerContext, members: &[MemberView]) {
    server_context.known_avatars.update(|map| {
        for member in members {
            if member.avatar.is_empty() {
                map.remove(&member.user_id);
            } else {
                map.insert(member.user_id, member.avatar.clone());
            }
        }
    });
}

async fn sync_servers_to_context(server_context: ServerContext) -> bool {
    match Api::get_user_servers().await {
        Ok(servers) => {
            server_context.list.set(servers.clone());
            CacheService::sync_cached_servers(servers).await;
            true
        }
        Err(err) => {
            web_sys::console::warn_1(
                &format!("[HOME_PANEL] get_user_servers failed: {err:?}").into(),
            );
            false
        }
    }
}

async fn sync_profile_to_context(user_profile: UserProfileContext) -> bool {
    if let Ok(user) = Api::get_profile().await {
        let avatar = user.avatar().to_string();
        let bio = user.bio().to_string();
        user_profile.user_id.set(Some(user.id));
        user_profile.username.set(user.username.clone());
        user_profile.avatar.set(avatar.clone());
        user_profile.bio.set(bio.clone());

        if let Some(storage) = web_sys::window()
            .and_then(|w| w.local_storage().ok())
            .flatten()
        {
            let _ = storage.set_item("gilvave_cached_user_id", &user.id.to_string());
            let _ = storage.set_item("gilvave_cached_username", &user.username);
            let _ = storage.set_item("gilvave_cached_avatar", &avatar);
            let _ = storage.set_item("gilvave_cached_bio", &bio);
        }

        if let Ok(friends) = Api::get_friends().await {
            CacheService::sync_cached_friends(friends.clone()).await;
            user_profile.friends.set(friends);
        }
        true
    } else {
        false
    }
}
