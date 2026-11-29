//! Server and channel caching, retrieval, and synchronization with SQLite.

use super::parse_uuid_col;
use gilvave_core::{
    dto::servers::{ChannelType, ChannelView, ServerSmallPart},
    ids::{ChannelId, ServerId},
    uuid::Uuid,
};
use rusqlite::{Connection, params};
use std::collections::HashSet;

pub fn get_cached_servers(conn: &Connection) -> rusqlite::Result<Vec<ServerSmallPart>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, icon_url, is_owner FROM servers ORDER BY position ASC, rowid ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let id_str: String = row.get(0)?;
        let name: String = row.get(1)?;
        let icon_url: String = row.get(2)?;
        let is_owner_num: i64 = row.get(3)?;

        Ok(ServerSmallPart {
            id: parse_uuid_col(&id_str, 0)?,
            name,
            icon_url,
            is_owner: is_owner_num != 0,
        })
    })?;

    let mut out = Vec::new();
    for res in rows {
        match res {
            Ok(s) => out.push(s),
            Err(err) => tracing::warn!(?err, "Skipping corrupted cached server row"),
        }
    }
    Ok(out)
}

pub fn sync_cached_servers(
    conn: &mut Connection,
    servers: &[ServerSmallPart],
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;

    for (pos, s) in servers.iter().enumerate() {
        let pos_i64 = i64::try_from(pos).unwrap_or(i64::MAX);
        tx.execute(
            "INSERT INTO servers (id, name, icon_url, is_owner, position) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 icon_url = excluded.icon_url,
                 is_owner = excluded.is_owner,
                 position = excluded.position;",
            params![
                s.id.to_string(),
                s.name,
                s.icon_url,
                i64::from(s.is_owner),
                pos_i64,
            ],
        )?;
    }

    let server_id_set: HashSet<ServerId> = servers.iter().map(|s| s.id).collect();

    let all_ids: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id FROM servers")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };

    for old_id_str in all_ids {
        match Uuid::parse_str(&old_id_str) {
            Ok(uuid) if !server_id_set.contains(&ServerId(uuid)) => {
                tx.execute("DELETE FROM servers WHERE id = ?1", params![old_id_str])?;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%old_id_str, ?err, "Removing cached server with invalid UUID");
                tx.execute("DELETE FROM servers WHERE id = ?1", params![old_id_str])?;
            }
        }
    }

    tx.commit()?;
    Ok(())
}

pub fn get_cached_channels(
    conn: &Connection,
    server_id: ServerId,
) -> rusqlite::Result<Vec<ChannelView>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, type, position FROM channels WHERE server_id = ?1 ORDER BY position ASC",
    )?;
    let rows = stmt.query_map(params![server_id.to_string()], |row| {
        let id_str: String = row.get(0)?;
        let name: String = row.get(1)?;
        let type_str: String = row.get(2)?;
        let position: i32 = row.get(3)?;

        let r#type = match type_str.as_bytes() {
            b"VOICE" | b"voice" => ChannelType::VOICE,
            b"DIRECT" | b"direct" => ChannelType::DIRECT,
            _ => ChannelType::TEXT,
        };

        Ok(ChannelView {
            id: parse_uuid_col(&id_str, 0)?,
            name,
            r#type,
            position,
        })
    })?;

    let mut out = Vec::new();
    for res in rows {
        match res {
            Ok(ch) => out.push(ch),
            Err(err) => tracing::warn!(?err, "Skipping corrupted cached channel row"),
        }
    }
    Ok(out)
}

pub fn sync_cached_channels(
    conn: &mut Connection,
    server_id: ServerId,
    channels: &[ChannelView],
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;

    for ch in channels {
        let type_str = match ch.r#type {
            ChannelType::TEXT => "TEXT",
            ChannelType::VOICE => "VOICE",
            ChannelType::DIRECT => "DIRECT",
        };

        tx.execute(
            "INSERT INTO channels (id, server_id, name, type, position) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 type = excluded.type,
                 position = excluded.position;",
            params![
                ch.id.to_string(),
                server_id.to_string(),
                ch.name,
                type_str,
                ch.position,
            ],
        )?;
    }

    let ch_id_set: HashSet<ChannelId> = channels.iter().map(|c| c.id).collect();

    let all_ids: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id FROM channels WHERE server_id = ?1")?;
        let rows = stmt.query_map(params![server_id.to_string()], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };

    for old_id_str in all_ids {
        match Uuid::parse_str(&old_id_str) {
            Ok(uuid) if !ch_id_set.contains(&ChannelId(uuid)) => {
                tx.execute("DELETE FROM channels WHERE id = ?1", params![old_id_str])?;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%old_id_str, ?err, "Removing cached channel with invalid UUID");
                tx.execute("DELETE FROM channels WHERE id = ?1", params![old_id_str])?;
            }
        }
    }

    tx.commit()?;
    Ok(())
}
