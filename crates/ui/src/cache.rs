use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt;
use gilvave_core::{
    dto::{
        command::{CachedHistory, CommandArgs, CommandResponse, CommandResult},
        messages::MessageView,
        servers::{ChannelView, ServerSmallPart},
        users::friends::FriendView,
    },
    ids::{ChannelId, MessageId, ServerId},
};

use crate::utils::invoke_command;

// Keep SQLite writes ordered even when Tauri schedules its blocking jobs concurrently.
thread_local! {
    static MESSAGE_WRITES: UnboundedSender<CommandArgs> = {
        let (sender, mut receiver) = unbounded::<CommandArgs>();
        wasm_bindgen_futures::spawn_local(async move {
            while let Some(command) = receiver.next().await {
                let _ = invoke_command(command.to_json()).await;
            }
        });
        sender
    };
}

fn enqueue(command: CommandArgs) {
    MESSAGE_WRITES.with(|sender| {
        if sender.unbounded_send(command).is_err() {
            tracing::warn!("Message cache worker stopped");
        }
    });
}

pub struct CacheService;

impl CacheService {
    pub async fn get_cached_messages(
        channel_id: ChannelId,
        limit: usize,
        position: CachedHistory,
    ) -> Vec<MessageView> {
        let cmd = CommandArgs::GetCachedMessages {
            channel_id,
            limit,
            position,
        };
        match invoke_command(cmd.to_json()).await {
            CommandResult::Ok(CommandResponse::GetCachedMessages(messages)) => messages,
            _ => Vec::new(),
        }
    }

    pub fn sync_cached_messages(channel_id: ChannelId, messages: Vec<MessageView>) {
        enqueue(CommandArgs::SyncCachedMessages {
            channel_id,
            messages,
        });
    }

    pub fn save_cached_message(message: MessageView) {
        enqueue(CommandArgs::SaveCachedMessage { message });
    }

    pub fn delete_cached_message(id: MessageId) {
        enqueue(CommandArgs::DeleteCachedMessage { id });
    }

    pub fn clear_cached_messages(channel_id: ChannelId) {
        enqueue(CommandArgs::ClearCachedMessages { channel_id });
    }

    pub async fn get_cached_servers() -> Vec<ServerSmallPart> {
        let cmd = CommandArgs::GetCachedServers;
        match invoke_command(cmd.to_json()).await {
            CommandResult::Ok(CommandResponse::GetCachedServers(servers)) => servers,
            _ => Vec::new(),
        }
    }

    pub async fn sync_cached_servers(servers: Vec<ServerSmallPart>) {
        let cmd = CommandArgs::SyncCachedServers { servers };
        let _ = invoke_command(cmd.to_json()).await;
    }

    pub async fn get_cached_channels(server_id: ServerId) -> Vec<ChannelView> {
        let cmd = CommandArgs::GetCachedChannels { server_id };
        match invoke_command(cmd.to_json()).await {
            CommandResult::Ok(CommandResponse::GetCachedChannels(channels)) => channels,
            _ => Vec::new(),
        }
    }

    pub async fn sync_cached_channels(server_id: ServerId, channels: Vec<ChannelView>) {
        let cmd = CommandArgs::SyncCachedChannels {
            server_id,
            channels,
        };
        let _ = invoke_command(cmd.to_json()).await;
    }

    pub async fn get_cached_friends() -> Vec<FriendView> {
        let cmd = CommandArgs::GetCachedFriends;
        match invoke_command(cmd.to_json()).await {
            CommandResult::Ok(CommandResponse::GetCachedFriends(friends)) => friends,
            _ => Vec::new(),
        }
    }

    pub async fn sync_cached_friends(friends: Vec<FriendView>) {
        let cmd = CommandArgs::SyncCachedFriends { friends };
        let _ = invoke_command(cmd.to_json()).await;
    }
}
