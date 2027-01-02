//! Authenticated workspace container (sidebar, channels, chat, members, modals, search bar).

mod gateway_effects;
mod gestures;
mod header;
mod lightbox;
mod peel_corner;
mod search;
pub(crate) use search::MobileSearchButton;
mod sync;
mod voice_avatars;

pub(crate) use header::header_server_view;
pub(crate) use peel_corner::SidebarCornerPeel;

use gateway_effects::{
    setup_home_session_and_gateway, setup_preference_effects, setup_server_members_effect,
};
use gestures::{setup_android_back_button, use_swipe_gestures};
use lightbox::ImageLightbox;
use sycamore::prelude::*;

use gilvave_core::dto::{
    messages::MessageView,
    servers::{
        Server, ServerSmallPart,
        channels::{ChannelType, ChannelView},
    },
    users::profile::UserView,
};

use crate::components::{
    common::{
        AppTheme, ChannelContext, CreateServerContext, CreateServerOrigin, CustomTheme, EmojiPack,
        HomeTab, ModalView, OverviewTab, ScreenWrapper, ServerContext, UiModalContext,
        UserProfileContext, VoiceConnectionStatus, VoiceContext, classes, is_mobile_device,
        load_close_to_tray, load_show_greeting, load_show_quick_actions, load_windowed_mode,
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
};

#[component(inline_props)]
pub fn HomePanel(initial_profile: Signal<Option<UserView>>) -> View {
    let screen_wrapper = use_context::<ScreenWrapper>();
    let is_home_screen: MaybeDyn<bool> = (move || screen_wrapper.is_home()).into();

    let user_profile = UserProfileContext {
        user_id: create_signal(None),
        username: create_signal(String::default()),
        display_name: create_signal(String::default()),
        avatar: create_signal(String::default()),
        banner: create_signal(String::default()),
        bio: create_signal(String::default()),
        is_muted: create_signal(false),
        is_deafened: create_signal(false),
        friends: create_signal(Vec::new()),
        friends_loading: create_signal(true),
    };
    provide_context(user_profile);

    let initial_custom_themes = CustomTheme::load_all();
    CustomTheme::sync_preview_styles(&initial_custom_themes);

    let ui_modal_context = UiModalContext {
        settings_save: create_signal(crate::components::common::SaveState::Editing),
        search_open: create_signal(false),
        image_crop: create_signal(None),
        server_tab: create_signal(None),
        is_server_settings_open: create_signal(false),
        is_create_channel_open: create_signal(false),
        create_channel_type: create_signal(ChannelType::TEXT),
        is_profile_settings_open: create_signal(false),
        settings_tab: create_signal(None),
        show_logout_confirm: create_signal(false),
        wrap_markdown: create_signal(crate::components::common::load_wrap_markdown()),
        selected_dm_name: create_signal(None),
        home_tab: create_signal(HomeTab::Chats),
        draft_message: create_signal(String::new()),
        is_message_editor_open: create_signal(false),
        app_theme: create_signal(AppTheme::load_saved()),
        custom_themes: create_signal(initial_custom_themes),
        emoji_pack: create_signal(EmojiPack::load_saved()),
        is_windowed_mode: create_signal(load_windowed_mode()),
        is_close_to_tray: create_signal(load_close_to_tray()),
        memory_saver: crate::components::common::load_memory_saver().map(create_signal),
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
        file_cache_rev: create_signal(0),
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

    setup_preference_effects(ui_modal_context);

    let server_context = ServerContext {
        current: create_signal::<Option<Server>>(None),
        list: create_signal::<Vec<ServerSmallPart>>(vec![]),
        members: create_signal(Vec::new()),
        online_users: create_signal::<std::collections::HashSet<gilvave_core::ids::UserId>>(
            std::collections::HashSet::new(),
        ),
        voice_avatars: create_signal::<std::collections::HashMap<gilvave_core::ids::UserId, String>>(
            std::collections::HashMap::new(),
        ),
    };
    provide_context(server_context);

    setup_server_members_effect(server_context);

    let channel_context = ChannelContext {
        text: create_signal::<Vec<ChannelView>>(vec![]),
        voice: create_signal::<Vec<ChannelView>>(vec![]),
        current: create_signal::<Option<ChannelView>>(None),
        messages: create_signal::<Vec<MessageView>>(vec![]),
        jump_to: create_signal(None),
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
        is_quality_menu_open: create_signal(false),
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
    voice_avatars::setup_voice_avatar_effect(server_context, voice_context);

    if let Some(enabled) = ui_modal_context.memory_saver {
        use gilvave_core::dto::command::{CommandArgs, WebviewMemoryTarget};

        // Realtime media needs predictable latency even when the window is in the tray.
        let target = create_selector(move || {
            if enabled.get()
                && voice_context.connection_status.get() == VoiceConnectionStatus::Disconnected
                && ui_modal_context
                    .active_fullscreen_video
                    .with(Option::is_none)
            {
                WebviewMemoryTarget::Low
            } else {
                WebviewMemoryTarget::Normal
            }
        });
        create_effect(move || {
            let command = CommandArgs::SetWebviewMemoryTarget(target.get());
            wasm_bindgen_futures::spawn_local(async move {
                let _ = crate::utils::invoke_command(command.to_json()).await;
            });
        });
    }

    setup_home_session_and_gateway(
        screen_wrapper,
        initial_profile,
        user_profile,
        ui_modal_context,
        server_context,
        channel_context,
        voice_context,
    );

    let handle_home_click = move |_| {
        let ch_context = use_context::<ChannelContext>();
        ch_context.current.set(None);
        let context = use_context::<ServerContext>();
        context.current.set(None);
        context.online_users.set(std::collections::HashSet::new());
        let m_ctx = use_context::<UiModalContext>();
        m_ctx.selected_dm_name.set(None);
    };

    let is_home_active = create_selector(move || server_context.current.with(|c| c.is_none()));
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

    let active_channel_type = create_selector(move || {
        channel_context
            .current
            .with(|c| c.as_ref().map(|ch| ch.r#type))
    });

    let in_voice = create_selector(move || {
        active_channel_type.get() == Some(ChannelType::VOICE)
            || voice_context.current_channel_id.get().is_some()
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

    setup_android_back_button(
        ui_modal_context,
        channel_context,
        create_server_context,
        voice_context,
    );

    let (on_touch_start, on_touch_end, on_touch_cancel) =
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
            on:touchcancel=on_touch_cancel,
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

                    search::MessageSearchBar()
                }

                div(class=discord_content_class) {
                    (if !is_home_active.get() {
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
                    } else if screen_wrapper.is_home() {
                        view! {
                            HomeNavPanel()
                            HomeDashboard()
                        }
                    } else {
                        view! {}
                    })
                }
            }

            (move || {
                if !is_home_active.get() {
                    view! { MembersPanel(hidden=in_voice) }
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
        (move || if let Some(crop) = ui_modal_context.image_crop.get_clone() {
            view! { crate::components::features::identity::CropDialog(crop=crop) }
        } else { view! {} })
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
