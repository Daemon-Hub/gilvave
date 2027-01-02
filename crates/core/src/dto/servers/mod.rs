pub mod channels;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::ids::{ServerId, UserId};

pub use channels::{ChannelCreateInfo, ChannelType, ChannelView};

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct ServerSmallPart {
    pub id: ServerId,
    pub name: String,
    #[serde(deserialize_with = "crate::files::deserialize_image")]
    pub icon_url: String,
    #[serde(default)]
    pub is_owner: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct Server {
    pub id: ServerId,
    pub owner_id: UserId,
    pub name: String,
    pub description: String,
    #[serde(deserialize_with = "crate::files::deserialize_image")]
    pub icon_url: String,
    #[serde(deserialize_with = "crate::files::deserialize_image")]
    pub cover: String,
    pub is_public: bool,
    pub members_count: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Hash, Clone)]
pub struct MemberView {
    pub user_id: UserId,
    pub username: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(deserialize_with = "crate::files::deserialize_image")]
    pub avatar: String,
}

impl MemberView {
    #[must_use]
    pub fn display_name(&self) -> &str {
        if self.display_name.is_empty() {
            &self.username
        } else {
            &self.display_name
        }
    }
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct ServerCreateInfo {
    pub name: String,
    pub is_public: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Clone, Default)]
pub struct UpdateServerInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_public: Option<bool>,
}
