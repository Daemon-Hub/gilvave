use gilvave_core::dto::command::{CommandArgs, CommandResponse, CommandResult};

use crate::DbState;

use super::{run_db, run_db_optional_read};

pub(super) async fn handle_cache_command(command: CommandArgs, db_arc: DbState) -> CommandResult {
    match command {
        CommandArgs::GetCachedMessages {
            channel_id,
            limit,
            position,
        } => {
            run_db_optional_read(
                db_arc,
                "get_cached_messages",
                || CommandResponse::GetCachedMessages(Vec::new()),
                move |conn| {
                    crate::database::get_cached_messages(conn, channel_id, limit, position)
                        .map(CommandResponse::GetCachedMessages)
                        .map_err(|e| format!("Failed to get cached messages: {e}"))
                },
            )
            .await
        }
        CommandArgs::SyncCachedMessages {
            channel_id,
            messages,
        } => {
            run_db(db_arc, "sync_cached_messages", move |conn| {
                crate::database::sync_cached_messages(conn, channel_id, &messages)
                    .map(|()| CommandResponse::SyncCachedMessages)
                    .map_err(|e| format!("Failed to sync cached messages: {e}"))
            })
            .await
        }
        CommandArgs::SaveCachedMessage { message } => {
            run_db(db_arc, "save_cached_message", move |conn| {
                crate::database::save_cached_message(conn, &message)
                    .map(|()| CommandResponse::SaveCachedMessage)
                    .map_err(|e| format!("Failed to save cached message: {e}"))
            })
            .await
        }
        CommandArgs::UpdateCachedMessage {
            id,
            content,
            edited,
        } => {
            run_db(db_arc, "update_cached_message", move |conn| {
                crate::database::update_cached_message(conn, id, &content, edited)
                    .map(|()| CommandResponse::UpdateCachedMessage)
                    .map_err(|e| format!("Failed to update cached message: {e}"))
            })
            .await
        }
        CommandArgs::DeleteCachedMessage { id } => {
            run_db(db_arc, "delete_cached_message", move |conn| {
                crate::database::delete_cached_message(conn, id)
                    .map(|()| CommandResponse::DeleteCachedMessage)
                    .map_err(|e| format!("Failed to delete cached message: {e}"))
            })
            .await
        }
        CommandArgs::ClearCachedMessages { channel_id } => {
            run_db(db_arc, "clear_cached_messages", move |conn| {
                crate::database::clear_cached_channel_messages(conn, channel_id)
                    .map(|()| CommandResponse::ClearCachedMessages)
                    .map_err(|e| format!("Failed to clear cached messages: {e}"))
            })
            .await
        }
        CommandArgs::GetCachedServers => {
            run_db_optional_read(
                db_arc,
                "get_cached_servers",
                || CommandResponse::GetCachedServers(Vec::new()),
                move |conn| {
                    crate::database::get_cached_servers(conn)
                        .map(CommandResponse::GetCachedServers)
                        .map_err(|e| format!("Failed to get cached servers: {e}"))
                },
            )
            .await
        }
        CommandArgs::SyncCachedServers { servers } => {
            run_db(db_arc, "sync_cached_servers", move |conn| {
                crate::database::sync_cached_servers(conn, &servers)
                    .map(|()| CommandResponse::SyncCachedServers)
                    .map_err(|e| format!("Failed to sync cached servers: {e}"))
            })
            .await
        }
        CommandArgs::GetCachedChannels { server_id } => {
            run_db_optional_read(
                db_arc,
                "get_cached_channels",
                || CommandResponse::GetCachedChannels(Vec::new()),
                move |conn| {
                    crate::database::get_cached_channels(conn, server_id)
                        .map(CommandResponse::GetCachedChannels)
                        .map_err(|e| format!("Failed to get cached channels: {e}"))
                },
            )
            .await
        }
        CommandArgs::SyncCachedChannels {
            server_id,
            channels,
        } => {
            run_db(db_arc, "sync_cached_channels", move |conn| {
                crate::database::sync_cached_channels(conn, server_id, &channels)
                    .map(|()| CommandResponse::SyncCachedChannels)
                    .map_err(|e| format!("Failed to sync cached channels: {e}"))
            })
            .await
        }
        CommandArgs::GetCachedFriends => {
            run_db_optional_read(
                db_arc,
                "get_cached_friends",
                || CommandResponse::GetCachedFriends(Vec::new()),
                move |conn| {
                    crate::database::get_cached_friends(conn)
                        .map(CommandResponse::GetCachedFriends)
                        .map_err(|e| format!("Failed to get cached friends: {e}"))
                },
            )
            .await
        }
        CommandArgs::SyncCachedFriends { friends } => {
            run_db(db_arc, "sync_cached_friends", move |conn| {
                crate::database::sync_cached_friends(conn, &friends)
                    .map(|()| CommandResponse::SyncCachedFriends)
                    .map_err(|e| format!("Failed to sync cached friends: {e}"))
            })
            .await
        }
        _ => unreachable!("non-cache command routed to handle_cache_command"),
    }
}
