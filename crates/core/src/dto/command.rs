use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    dto::{
        messages::MessageView,
        servers::{ChannelView, ServerSmallPart},
        users::friends::FriendView,
    },
    error::ErrorInfo,
    ids::{ChannelId, MessageId, ServerId},
    settings::DeviceInfo,
};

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
    // Offline Cache Commands (Desktop/Mobile SQLite cache)
    GetCachedMessages {
        channel_id: ChannelId,
        limit: usize,
        before: Option<MessageId>,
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
