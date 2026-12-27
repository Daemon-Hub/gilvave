use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::ids::{ChannelId, MessageId, ServerId, UserId};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ForwardedFrom {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
}

/// Local delivery state. A missing acknowledgment is not evidence of rejection.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Delivery {
    #[default]
    Confirmed,
    Preparing,
    AwaitingAck,
    Unconfirmed,
    Rejected,
    PreparationFailed,
}

impl Delivery {
    #[must_use]
    pub const fn is_confirmed(&self) -> bool {
        matches!(self, Self::Confirmed)
    }

    #[must_use]
    pub const fn is_pending(self) -> bool {
        matches!(self, Self::Preparing | Self::AwaitingAck)
    }

    #[must_use]
    pub const fn is_failed(self) -> bool {
        matches!(self, Self::Rejected | Self::PreparationFailed)
    }

    #[must_use]
    pub const fn accepts_result(self) -> bool {
        matches!(self, Self::AwaitingAck | Self::Unconfirmed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Hash)]
pub struct MessageView {
    pub id: MessageId,
    pub channel_id: ChannelId,
    pub author_id: Option<UserId>,
    pub author_name: String,
    pub content: String,
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub reply_to_id: Option<MessageId>,
    #[serde(default)]
    pub forwarded_from: Option<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Delivery::is_confirmed")]
    pub delivery: Delivery,
}

impl MessageView {
    pub fn parse_forwarded_from(&self) -> Option<ForwardedFrom> {
        self.forwarded_from
            .as_ref()
            .and_then(|val| serde_json::from_value(val.clone()).ok())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct SearchCursor {
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub id: MessageId,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageSearch {
    pub query: String,
    pub server_id: Option<ServerId>,
    pub before: Option<SearchCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchHit {
    pub id: MessageId,
    pub channel_id: ChannelId,
    pub channel_name: String,
    pub server_id: ServerId,
    pub server_name: String,
    pub author_name: String,
    pub excerpt: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub next: Option<SearchCursor>,
}
