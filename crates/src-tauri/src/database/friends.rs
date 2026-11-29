//! Friends caching, retrieval, and synchronization with SQLite.

use super::{format_rfc3339_utc, parse_uuid_col};
use gilvave_core::{dto::users::friends::FriendView, ids::UserId, uuid::Uuid};
use rusqlite::{Connection, params};
use std::collections::HashSet;
use time::format_description::well_known::Rfc3339;

pub fn get_cached_friends(conn: &Connection) -> rusqlite::Result<Vec<FriendView>> {
    let mut stmt = conn.prepare(
        "SELECT id, username, display_name, avatar, created_at FROM friends ORDER BY rowid ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let id_str: String = row.get(0)?;
        let username: String = row.get(1)?;
        let display_name: String = row.get(2)?;
        let avatar: String = row.get(3)?;
        let created_at_str: String = row.get(4)?;

        let id: UserId = parse_uuid_col(&id_str, 0)?;
        let created_at = time::OffsetDateTime::parse(&created_at_str, &Rfc3339).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
        })?;

        Ok(FriendView {
            id,
            username,
            display_name,
            avatar,
            created_at,
        })
    })?;

    let mut out = Vec::new();
    for res in rows {
        match res {
            Ok(f) => out.push(f),
            Err(err) => tracing::warn!(?err, "Skipping corrupted cached friend row"),
        }
    }
    Ok(out)
}

pub fn sync_cached_friends(conn: &mut Connection, friends: &[FriendView]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;

    for f in friends {
        let created_str = format_rfc3339_utc(f.created_at)?;

        tx.execute(
            "INSERT INTO friends (id, username, display_name, avatar, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                 username = excluded.username,
                 display_name = excluded.display_name,
                 avatar = excluded.avatar,
                 created_at = excluded.created_at;",
            params![
                f.id.to_string(),
                f.username,
                f.display_name,
                f.avatar,
                created_str,
            ],
        )?;
    }

    let friend_id_set: HashSet<UserId> = friends.iter().map(|f| f.id).collect();

    let existing_ids: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id FROM friends")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };

    for old_id_str in existing_ids {
        match Uuid::parse_str(&old_id_str) {
            Ok(uuid) if !friend_id_set.contains(&UserId(uuid)) => {
                tx.execute("DELETE FROM friends WHERE id = ?1", params![old_id_str])?;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%old_id_str, ?err, "Removing cached friend with invalid UUID");
                tx.execute("DELETE FROM friends WHERE id = ?1", params![old_id_str])?;
            }
        }
    }

    tx.commit()?;
    Ok(())
}
