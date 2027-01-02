use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use sycamore::prelude::*;

use gilvave_core::{
    dto::{
        messages::MessageView,
        servers::channels::{ChannelType, ChannelView},
        servers::{MemberView, Server, ServerSmallPart},
        users::friends::FriendView,
        voice::{
            CameraDeviceInfo, CaptureTargetInfo, VideoCodecPreference, VideoStreamQuality,
            VoiceParticipantView, VoiceVideoTrackKind,
        },
    },
    ids::{ChannelId, MessageId, ServerId, UserId},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VoiceConnectionStatus {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Clone, Copy)]
pub struct VoiceContext {
    pub current_channel_id: Signal<Option<ChannelId>>,
    pub connection_status: Signal<VoiceConnectionStatus>,
    pub participants: Signal<Vec<VoiceParticipantView>>,
    pub is_speaking: Signal<bool>,
    pub is_camera_on: Signal<bool>,
    pub is_screen_sharing: Signal<bool>,
    pub is_screen_audio_enabled: Signal<bool>,
    pub screen_volume: Signal<f64>,
    pub is_screen_muted: Signal<bool>,
    pub video_codec_preference: Signal<VideoCodecPreference>,
    pub local_camera_stream: Signal<Option<web_sys::MediaStream>>,
    pub local_screen_stream: Signal<Option<web_sys::MediaStream>>,
    pub remote_video_streams: Signal<HashMap<UserId, web_sys::MediaStream>>,
    pub remote_screen_streams: Signal<HashMap<UserId, web_sys::MediaStream>>,
    pub remote_screen_audio_streams: Signal<HashMap<UserId, web_sys::MediaStream>>,
    pub remote_track_codecs: Signal<HashMap<(UserId, VoiceVideoTrackKind), VideoCodecPreference>>,
    pub pinned_user_id: Signal<Option<UserId>>,
    pub selected_screen_user_id: Signal<Option<UserId>>,
    pub is_focus_mode: Signal<bool>,
    pub channel_participants: Signal<HashMap<ChannelId, Vec<VoiceParticipantView>>>,
    pub user_volumes: Signal<HashMap<UserId, f64>>,
    pub is_capture_picker_open: Signal<bool>,
    pub is_quality_menu_open: Signal<bool>,
    pub capture_targets: Signal<Vec<CaptureTargetInfo>>,
    pub screen_quality: Signal<VideoStreamQuality>,
    pub camera_quality: Signal<VideoStreamQuality>,
    pub actual_screen_stats: Signal<Option<(u32, u32, u16)>>,
    pub actual_camera_stats: Signal<Option<(u32, u32, u16)>>,
    pub is_switching_quality: Signal<bool>,
    pub available_cameras: Signal<Vec<CameraDeviceInfo>>,
    pub selected_camera_id: Signal<Option<String>>,
    pub active_camera_capabilities: Signal<Option<(u32, u32, u16)>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NetworkStatus {
    #[default]
    Online,
    Offline,
    Reconnecting,
    Connected,
}

#[derive(Clone, Copy)]
pub struct ConnectivityContext {
    pub status: Signal<NetworkStatus>,
    pub proxy_mode: Signal<gilvave_core::proxy::ProxyMode>,
    pub proxy_status: Signal<gilvave_core::proxy::ProxyStatus>,
}

#[derive(Clone, Copy)]
pub struct ChannelContext {
    pub current: Signal<Option<ChannelView>>,
    pub text: Signal<Vec<ChannelView>>,
    pub voice: Signal<Vec<ChannelView>>,
    pub messages: Signal<Vec<MessageView>>,
    pub jump_to: Signal<Option<(ChannelId, MessageId)>>,
    pub is_direct_exists: Signal<Option<bool>>,
}

impl ChannelContext {
    pub async fn store_channel(self, server_id: ServerId, updated: ChannelView) {
        let list = match updated.r#type {
            ChannelType::TEXT => self.text,
            ChannelType::VOICE => self.voice,
            ChannelType::DIRECT => return,
        };
        if self
            .current
            .with_untracked(|c| c.as_ref().is_some_and(|c| c.id == updated.id))
        {
            self.current.set(Some(updated.clone()));
        }
        list.update(|items| {
            if let Some(item) = items.iter_mut().find(|item| item.id == updated.id) {
                *item = updated;
            } else {
                items.push(updated);
            }
        });
        if crate::utils::is_tauri() {
            let mut all = self.text.get_clone_untracked();
            self.voice
                .with_untracked(|voice| all.extend_from_slice(voice));
            crate::cache::CacheService::sync_cached_channels(server_id, all).await;
        }
    }
}

#[derive(Clone, Copy)]
pub struct ServerContext {
    pub current: Signal<Option<Server>>,
    pub list: Signal<Vec<ServerSmallPart>>,
    pub members: Signal<Vec<Rc<MemberView>>>,
    pub online_users: Signal<HashSet<UserId>>,
    pub voice_avatars: Signal<HashMap<UserId, String>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum CreateServerOrigin {
    #[default]
    Sidebar,
    #[allow(dead_code)]
    Dashboard,
    OverviewTab,
    OverviewHome,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum OverviewTab {
    #[default]
    Saved,
    My,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ModalView {
    Home,
    Create,
    Join,
}

#[derive(Clone, Copy)]
pub struct CreateServerContext {
    pub is_modal_open: Signal<bool>,
    pub modal_view: Signal<ModalView>,
    pub server_name: Signal<String>,
    pub is_public: Signal<bool>,
    pub public_servers: Signal<Vec<Server>>,
    pub expanded_id: Signal<Option<ServerId>>,
    pub from_dashboard: Signal<bool>,
    pub origin: Signal<CreateServerOrigin>,
    pub public_servers_page: Signal<u32>,
    pub has_more_public_servers: Signal<bool>,
}

#[derive(Clone, Copy)]
pub struct UserProfileContext {
    pub user_id: Signal<Option<UserId>>,
    pub username: Signal<String>,
    pub display_name: Signal<String>,
    pub avatar: Signal<String>,
    pub banner: Signal<String>,
    pub bio: Signal<String>,
    pub is_muted: Signal<bool>,
    pub is_deafened: Signal<bool>,
    pub friends: Signal<Vec<FriendView>>,
    pub friends_loading: Signal<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum HomeTab {
    #[default]
    Chats,
    Dashboard,
}

impl UserProfileContext {
    pub fn apply_profile(self, user: &gilvave_core::dto::users::profile::UserView) {
        let avatar = gilvave_core::files::profile_image_url(user.avatar());
        let banner = gilvave_core::files::profile_image_url(user.banner());
        if let Some(storage) = web_sys::window()
            .and_then(|w| w.local_storage().ok())
            .flatten()
        {
            let _ = storage.set_item("gilvave_cached_user_id", &user.id.to_string());
            let _ = storage.set_item("gilvave_cached_username", &user.username);
            let _ = storage.set_item("gilvave_cached_avatar", &avatar);
            let _ = storage.set_item("gilvave_cached_banner", &banner);
            let _ = storage.set_item("gilvave_cached_display_name", &user.profile.name);
            let _ = storage.set_item("gilvave_cached_bio", user.bio());
        }
        if crate::utils::is_tauri() {
            for (url, name) in [(&avatar, "avatar.webp"), (&banner, "banner.webp")] {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let mut warm = super::media::cache_viewed_media(url, name);
                    warm();
                }
            }
        }
        if self.user_id.get_untracked() != Some(user.id) {
            self.user_id.set(Some(user.id));
        }
        self.username.set(user.username.clone());
        self.avatar.set(avatar);
        self.banner.set(banner);
        self.display_name.set(user.profile.name.clone());
        self.bio.set(user.bio().to_owned());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerTab {
    Overview,
    Appearance,
    Channels,
    Members,
    Access,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Profile,
    Appearance,
    System,
    Network,
    Security,
    Sessions,
}

use super::emoji::EmojiPack;
use super::theme::{AppTheme, CustomTheme};

#[derive(Clone, Copy, PartialEq)]
pub enum SaveState {
    Editing,
    Saving,
    Failed(&'static str),
}

#[derive(Clone, Copy)]
pub struct UiModalContext {
    pub settings_save: Signal<SaveState>,
    pub search_open: Signal<bool>,
    pub image_crop: Signal<Option<super::media::ImageCrop>>,
    pub server_tab: Signal<Option<ServerTab>>,
    pub is_server_settings_open: Signal<bool>,
    pub is_create_channel_open: Signal<bool>,
    pub create_channel_type: Signal<ChannelType>,
    pub is_profile_settings_open: Signal<bool>,
    pub settings_tab: Signal<Option<SettingsTab>>,
    pub show_logout_confirm: Signal<bool>,
    pub wrap_markdown: Signal<bool>,
    pub selected_dm_name: Signal<Option<String>>,
    pub home_tab: Signal<HomeTab>,
    pub draft_message: Signal<String>,
    pub is_message_editor_open: Signal<bool>,
    pub app_theme: Signal<AppTheme>,
    pub custom_themes: Signal<Vec<CustomTheme>>,
    pub emoji_pack: Signal<EmojiPack>,
    pub is_windowed_mode: Signal<bool>,
    pub is_close_to_tray: Signal<bool>,
    pub memory_saver: Option<Signal<bool>>,
    pub is_show_greeting: Signal<bool>,
    pub is_show_quick_actions: Signal<bool>,
    pub is_theme_catalog_open: Signal<bool>,
    pub is_theme_json_editor_open: Signal<bool>,
    pub theme_json_editor_content: Signal<String>,
    pub replying_to: Signal<Option<MessageView>>,
    pub editing_message: Signal<Option<MessageView>>,
    pub forwarding_message: Signal<Option<MessageView>>,
    pub is_forward_modal_open: Signal<bool>,
    pub is_server_overview_open: Signal<bool>,
    pub server_overview_tab: Signal<OverviewTab>,
    pub toast_message: Signal<Option<(bool, String)>>,
    pub lightbox_image: Signal<Option<(String, String)>>,
    pub active_fullscreen_video: Signal<Option<super::media::ActiveFullscreenVideo>>,
    pub pending_attachments: Signal<Vec<super::media::PendingAttachment>>,
    pub pending_deleted_file_ids: Signal<Vec<gilvave_core::ids::FileId>>,
    pub is_uploading_attachment: Signal<bool>,
    pub file_cache_rev: Signal<u64>,
}
