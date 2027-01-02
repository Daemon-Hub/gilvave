use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    dto::{
        messages::MessageView,
        servers::{ChannelView, ServerSmallPart},
        users::friends::FriendView,
        voice::{
            CaptureTargetInfo, IceServerConfig, MediaBackendCapability, NativeScreenStreamInfo,
            VideoCodecPreference, VideoStreamQuality, VoiceSignalData, VoiceVideoTrackKind,
        },
    },
    error::ErrorInfo,
    ids::{ChannelId, MessageId, ServerId, UserId},
    proxy::{
        ManualProxy, ProxyMode, ProxyPasswordChange, ProxySaveResult, ProxySettingsView,
        ProxyStatus, ProxyTestResult,
    },
    settings::DeviceInfo,
};

/// A local history window addressed by message ID in the channel's SQLite index.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum CachedHistory {
    Latest,
    Before(MessageId),
    Around(MessageId),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileDownloadProgress {
    pub file_id: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilePickerKind {
    Images,
    Media,
    Json,
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedFileMeta {
    /// Present when the selected regular file is non-empty and within `max_bytes`.
    /// `None` when the file exceeds `max_bytes` or is empty, so the UI can report
    /// the limit without transferring file contents.
    pub token: Option<String>,
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WebviewMemoryTarget {
    Normal,
    Low,
}

// TODO(security): Replace derived Debug on CommandArgs and CommandResponse or wrap sensitive
// fields (SetAccessToken, SetRefreshToken, GetAccessToken, GetRefreshToken, and future proxy
// credentials) in a redacting secret type so tokens/passwords cannot leak into tracing or
// WebviewLayer logs.
#[derive(Debug, Serialize, Deserialize)]
pub enum CommandArgs {
    GetAccessToken,
    GetRefreshToken,
    SetAccessToken {
        token: String,
    },
    SetRefreshToken {
        token: String,
    },
    GetDeviceInfo,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    WindowStartDragging,
    OpenDevTools,
    GetCloseToTray,
    SetCloseToTray {
        enabled: bool,
    },
    SetWebviewMemoryTarget(WebviewMemoryTarget),
    // Offline Cache Commands (Desktop/Mobile SQLite cache)
    GetCachedMessages {
        channel_id: ChannelId,
        limit: usize,
        position: CachedHistory,
    },
    SyncCachedMessages {
        channel_id: ChannelId,
        messages: Vec<MessageView>,
    },
    SaveCachedMessage {
        message: MessageView,
    },
    UpdateCachedMessage {
        id: MessageId,
        content: String,
        edited: bool,
    },
    DeleteCachedMessage {
        id: MessageId,
    },
    ClearCachedMessages {
        channel_id: ChannelId,
    },
    GetCachedServers,
    SyncCachedServers {
        servers: Vec<ServerSmallPart>,
    },
    GetCachedChannels {
        server_id: ServerId,
    },
    SyncCachedChannels {
        server_id: ServerId,
        channels: Vec<ChannelView>,
    },
    GetCachedFriends,
    SyncCachedFriends {
        friends: Vec<FriendView>,
    },
    SaveCachedFile {
        file_id: String,
        filename: String,
        download_url: Option<String>,
    },
    GetCachedMedia {
        file_id: String,
        filename: String,
        download_url: Option<String>,
    },
    OpenFile {
        file_id: String,
        filename: String,
        download_url: Option<String>,
    },
    SaveFileToDownloads {
        file_id: String,
        filename: String,
        download_url: Option<String>,
    },
    CancelFileDownload {
        file_id: String,
    },
    PickFiles {
        kind: FilePickerKind,
        multiple: bool,
        max_bytes: u64,
    },
    ReadPickedFile {
        token: String,
        max_bytes: u64,
    },
    // Native Voice & Streaming Commands (Desktop/Mobile hardware backend)
    VoiceGetCapabilities,
    VoiceListCaptureTargets,
    VoiceConnect {
        channel_id: ChannelId,
        ice_servers: Vec<IceServerConfig>,
        muted: bool,
        deafened: bool,
    },
    VoiceDisconnect,
    VoiceHandleSignal {
        channel_id: ChannelId,
        signal: VoiceSignalData,
    },
    VoiceSetMuted {
        muted: bool,
    },
    VoiceSetDeafened {
        deafened: bool,
    },
    VoiceSetRemoteVolume {
        user_id: UserId,
        volume: f32,
    },
    VoiceSetCamera {
        enabled: bool,
        codec: VideoCodecPreference,
        quality: VideoStreamQuality,
    },
    VoiceStartScreenShare {
        target_id: String,
        include_audio: bool,
        codec: VideoCodecPreference,
        quality: VideoStreamQuality,
    },
    VoiceStopScreenShare,
    VoiceSetScreenAudio {
        enabled: bool,
    },
    VoiceSetCodec {
        codec: VideoCodecPreference,
    },
    VoiceSetStreamQuality {
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    },
    VoiceIceRestart,
    // Proxy Engine Commands
    GetProxySettings,
    SetProxySettings {
        mode: ProxyMode,
        password: ProxyPasswordChange,
    },
    TestProxy {
        manual: ManualProxy,
        password: ProxyPasswordChange,
    },
    GetProxyStatus,
    RestartApp,
}

impl CommandArgs {
    pub fn to_json(self) -> Value {
        json!({"command": self})
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum CommandResponse {
    GetAccessToken(String),
    GetRefreshToken(String),
    SetAccessToken,
    SetRefreshToken,
    GetDeviceInfo(DeviceInfo),
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    WindowStartDragging,
    OpenDevTools,
    GetCloseToTray(bool),
    SetCloseToTray,
    SetWebviewMemoryTarget,
    // Offline Cache Responses
    GetCachedMessages(Vec<MessageView>),
    SyncCachedMessages,
    SaveCachedMessage,
    UpdateCachedMessage,
    DeleteCachedMessage,
    ClearCachedMessages,
    GetCachedServers(Vec<ServerSmallPart>),
    SyncCachedServers,
    GetCachedChannels(Vec<ChannelView>),
    SyncCachedChannels,
    GetCachedFriends(Vec<FriendView>),
    SyncCachedFriends,
    SaveCachedFile,
    GetCachedMedia(Option<String>),
    OpenFile,
    SaveFileToDownloads(String),
    CancelFileDownload,
    PickFiles(Vec<PickedFileMeta>),
    // Native Voice & Streaming Responses
    VoiceCapabilities(MediaBackendCapability),
    VoiceCaptureTargets(Vec<CaptureTargetInfo>),
    VoiceNativeScreenStarted(NativeScreenStreamInfo),
    VoiceAck,
    // Proxy Engine Responses
    ProxySettings(ProxySettingsView),
    SetProxySettings(ProxySaveResult),
    ProxyTest(ProxyTestResult),
    ProxyStatus(ProxyStatus),
    RestartApp,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum CommandResult {
    Ok(CommandResponse),
    Error(ErrorInfo),
}

impl CommandResult {
    pub fn is_ok(&self) -> bool {
        match self {
            Self::Ok(_) => true,
            Self::Error(_) => false,
        }
    }
}
