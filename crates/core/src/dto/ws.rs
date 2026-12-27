use serde::{Deserialize, Serialize};

use crate::{
    dto::{
        messages::MessageView,
        voice::{
            IceServerConfig, VideoCodecPreference, VideoStreamQuality, VoiceParticipantView,
            VoiceSignalData, VoiceVideoTrackKind,
        },
    },
    ids::{ChannelId, MessageId, ServerId, UserId},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", content = "d")]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServerRecieve {
    HeartbeatAck,
    Hello,
    Error {
        message: String,
    },
    JoinSuccess,
    DirectChannelStatus {
        channel_id: ChannelId,
        exists: bool,
    },
    #[serde(alias = "MESSAGE_CREATE")]
    MessageNew(MessageView),
    MessageAccepted {
        channel_id: ChannelId,
        client_id: MessageId,
        message_id: MessageId,
        #[serde(with = "time::serde::rfc3339")]
        created_at: time::OffsetDateTime,
    },
    MessageRejected {
        channel_id: ChannelId,
        client_id: MessageId,
    },
    MessageUpdate(MessageView),
    MessageDelete {
        channel_id: ChannelId,
        message_id: MessageId,
    },
    ChannelMessagesCleared {
        channel_id: ChannelId,
    },
    ChannelHistoryBefore(Vec<MessageView>),
    ChannelHistoryAfter(Vec<MessageView>),
    ChannelHistoryPage {
        channel_id: ChannelId,
        request_id: uuid::Uuid,
        messages: Vec<MessageView>,
        has_more: bool,
        #[serde(default)]
        has_newer: bool,
    },
    ChannelHistoryFailed {
        channel_id: ChannelId,
        request_id: uuid::Uuid,
    },
    ServerOnline {
        server_id: ServerId,
        online_users: Vec<UserId>,
    },
    UserOnline {
        user_id: UserId,
    },
    UserOffline {
        user_id: UserId,
    },
    VoiceRoomJoined {
        channel_id: ChannelId,
        participants: Vec<VoiceParticipantView>,
    },
    VoiceParticipantJoined {
        channel_id: ChannelId,
        participant: VoiceParticipantView,
    },
    VoiceParticipantLeft {
        channel_id: ChannelId,
        user_id: UserId,
    },
    VoiceCallMoved {
        channel_id: ChannelId,
    },
    VoiceRoomReassigned {
        channel_id: ChannelId,
    },
    VoiceStateUpdate {
        channel_id: ChannelId,
        user_id: UserId,
        is_muted: bool,
        is_deafened: bool,
    },
    VoiceSignal {
        channel_id: ChannelId,
        signal: VoiceSignalData,
    },
    VoiceSpeaking {
        channel_id: ChannelId,
        user_id: UserId,
        is_speaking: bool,
    },
    VoiceVideoState {
        channel_id: ChannelId,
        user_id: UserId,
        is_camera_on: bool,
        is_screen_sharing: bool,
    },
    VoiceTrackCodec {
        channel_id: ChannelId,
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        codec: VideoCodecPreference,
    },
    VoiceStreamQualityUpdate {
        channel_id: ChannelId,
        user_id: UserId,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    },
    VoiceIceServers {
        ice_servers: Vec<IceServerConfig>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", content = "d")]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServerSend {
    Heartbeat,
    MessageCreate {
        channel_id: ChannelId,
        content: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forwarded_from: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_id: Option<MessageId>,
    },
    #[serde(alias = "MESSAGE_EDIT")]
    MessageUpdate {
        channel_id: ChannelId,
        message_id: MessageId,
        content: String,
    },
    MessageDelete {
        channel_id: ChannelId,
        message_id: MessageId,
    },
    ClearChannelMessages {
        channel_id: ChannelId,
    },
    ServerOnline {
        server_id: ServerId,
    },
    JoinChannel {
        channel_id: ChannelId,
    },
    CheckDirectChannel {
        channel_id: ChannelId,
    },
    InitDirectByMessage {
        channel_id: ChannelId,
        content: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forwarded_from: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_id: Option<MessageId>,
    },
    LeftChannel {
        channel_id: ChannelId,
    },
    ChannelHistoryLatest {
        channel_id: ChannelId,
        request_id: uuid::Uuid,
    },
    ChannelHistoryAround {
        channel_id: ChannelId,
        request_id: uuid::Uuid,
        message_id: MessageId,
    },
    ChannelHistoryBefore {
        channel_id: ChannelId,
        #[serde(with = "time::serde::rfc3339")]
        timestamp: time::OffsetDateTime,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<uuid::Uuid>,
    },
    ChannelHistoryAfter {
        channel_id: ChannelId,
        #[serde(with = "time::serde::rfc3339")]
        timestamp: time::OffsetDateTime,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<MessageId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<uuid::Uuid>,
    },
    JoinVoiceChannel {
        channel_id: ChannelId,
    },
    ResumeVoiceChannel {
        channel_id: ChannelId,
        session_epoch: u64,
    },
    LeftVoiceChannel {
        channel_id: ChannelId,
    },
    VoiceStateUpdate {
        channel_id: ChannelId,
        is_muted: bool,
        is_deafened: bool,
    },
    VoiceSignal {
        channel_id: ChannelId,
        signal: VoiceSignalData,
    },
    VoiceSpeaking {
        channel_id: ChannelId,
        is_speaking: bool,
    },
    VoiceVideoState {
        channel_id: ChannelId,
        is_camera_on: bool,
        is_screen_sharing: bool,
    },
    VoiceStreamQualityUpdate {
        channel_id: ChannelId,
        track_kind: VoiceVideoTrackKind,
        quality: VideoStreamQuality,
    },
}

/// Before and After are exclusive. Around includes the saved message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryPosition {
    Latest,
    Around(MessageId),
    Before(time::OffsetDateTime, MessageId),
    After(time::OffsetDateTime, MessageId),
}

impl HistoryPosition {
    #[must_use]
    pub const fn command(self, channel_id: ChannelId, request_id: uuid::Uuid) -> ServerSend {
        match self {
            Self::Latest => ServerSend::ChannelHistoryLatest {
                channel_id,
                request_id,
            },
            Self::Around(message_id) => ServerSend::ChannelHistoryAround {
                channel_id,
                request_id,
                message_id,
            },
            Self::Before(timestamp, message_id) => ServerSend::ChannelHistoryBefore {
                channel_id,
                timestamp,
                message_id: Some(message_id),
                request_id: Some(request_id),
            },
            Self::After(timestamp, message_id) => ServerSend::ChannelHistoryAfter {
                channel_id,
                timestamp,
                message_id: Some(message_id),
                request_id: Some(request_id),
            },
        }
    }
}
