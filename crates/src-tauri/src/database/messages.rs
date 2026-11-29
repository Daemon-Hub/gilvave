//! Message caching, retrieval, updates, and synchronization with SQLite.

use super::{datetime_to_ns, format_rfc3339_utc, parse_uuid_col};
use gilvave_core::{
    dto::messages::MessageView,
    ids::{ChannelId, MessageId},
    uuid::Uuid,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use time::format_description::well_known::Rfc3339;

pub(crate) fn row_to_message_view(row: &rusqlite::Row<'_>) -> rusqlite::Result<MessageView> {
    let id_str: String = row.get(0)?;
    let ch_str: String = row.get(1)?;
    let author_str: Option<String> = row.get(2)?;
    let author_name: String = row.get(3)?;
    let content: String = row.get(4)?;
    let edited_num: i64 = row.get(5)?;
    let reply_str: Option<String> = row.get(6)?;
    let forwarded_str: Option<String> = row.get(7)?;
    let created_str: String = row.get(8)?;
    let pending_num: i64 = row.get(9)?;
    let created_ns: i64 = row.get(10)?;

    let id: MessageId = parse_uuid_col(&id_str, 0)?;
    let channel_id: ChannelId = parse_uuid_col(&ch_str, 1)?;
    let author_id = author_str
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_col(s, 2))
        .transpose()?;
    let reply_to_id = reply_str
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_col(s, 6))
        .transpose()?;
    let forwarded_from = forwarded_str.and_then(|s| serde_json::from_str(&s).ok());
    let created_at = time::OffsetDateTime::parse(&created_str, &Rfc3339).or_else(|e| {
        if created_ns != 0 {
            time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(created_ns)).map_err(|_| {
                rusqlite::Error::FromSqlConversionFailure(
                    8,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        } else {
            Err(rusqlite::Error::FromSqlConversionFailure(
                8,
                rusqlite::types::Type::Text,
                Box::new(e),
            ))
        }
    })?;

    Ok(MessageView {
        id,
        channel_id,
        author_id,
        author_name,
        content,
        edited: edited_num != 0,
        reply_to_id,
        forwarded_from,
        created_at,
        is_pending: pending_num != 0,
        is_failed: false,
    })
}

pub fn get_cached_messages(
    conn: &Connection,
    channel_id: ChannelId,
    limit: usize,
    before: Option<MessageId>,
) -> rusqlite::Result<Vec<MessageView>> {
    let ch_str = channel_id.to_string();
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);

    let mut messages = if let Some(before_id) = before {
        let anchor_ns: Option<i64> = conn
            .query_row(
                "SELECT created_at_ns FROM messages WHERE id = ?1 AND channel_id = ?2 LIMIT 1",
                params![before_id.to_string(), ch_str],
                |row| row.get(0),
            )
            .optional()?;

        let Some(before_ns) = anchor_ns else {
            return Ok(Vec::new());
        };

        let mut stmt = conn.prepare(
            "SELECT id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns
             FROM messages
             WHERE channel_id = ?1
               AND (created_at_ns < ?2 OR (created_at_ns = ?2 AND id < ?3))
             ORDER BY created_at_ns DESC, id DESC
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![ch_str, before_ns, before_id.to_string(), limit_i64],
            row_to_message_view,
        )?;
        collect_valid_messages(rows)
    } else {
        let mut stmt = conn.prepare(
            "SELECT id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns
             FROM messages
             WHERE channel_id = ?1
             ORDER BY created_at_ns DESC, id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![ch_str, limit_i64], row_to_message_view)?;
        collect_valid_messages(rows)
    };

    messages.reverse();
    Ok(messages)
}

fn collect_valid_messages<I>(rows: I) -> Vec<MessageView>
where
    I: Iterator<Item = rusqlite::Result<MessageView>>,
{
    let mut out = Vec::new();
    for res in rows {
        match res {
            Ok(msg) => out.push(msg),
            Err(err) => tracing::warn!(?err, "Skipping corrupted cached message row"),
        }
    }
    out
}

pub fn save_cached_message(conn: &Connection, message: &MessageView) -> rusqlite::Result<()> {
    let author_str = message.author_id.map(|a| a.to_string());
    let reply_str = message.reply_to_id.map(|r| r.to_string());
    let forwarded_str = message
        .forwarded_from
        .as_ref()
        .and_then(|v| serde_json::to_string(v).ok());
    let created_str = format_rfc3339_utc(message.created_at)?;
    let created_ns = datetime_to_ns(message.created_at);

    conn.execute(
        "INSERT INTO messages (id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
             content = excluded.content,
             edited = excluded.edited,
             reply_to_id = excluded.reply_to_id,
             forwarded_from = excluded.forwarded_from,
             is_pending = excluded.is_pending,
             created_at_ns = excluded.created_at_ns;",
        params![
            message.id.to_string(),
            message.channel_id.to_string(),
            author_str,
            message.author_name,
            message.content,
            i64::from(message.edited),
            reply_str,
            forwarded_str,
            created_str,
            i64::from(message.is_pending),
            created_ns,
        ],
    )?;

    Ok(())
}

pub fn update_cached_message(
    conn: &Connection,
    id: MessageId,
    content: &str,
    edited: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE messages SET content = ?2, edited = ?3 WHERE id = ?1",
        params![id.to_string(), content, i64::from(edited)],
    )?;
    Ok(())
}

pub fn delete_cached_message(conn: &Connection, id: MessageId) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM messages WHERE id = ?1",
        params![id.to_string()],
    )?;
    Ok(())
}

pub fn clear_cached_channel_messages(
    conn: &Connection,
    channel_id: ChannelId,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM messages WHERE channel_id = ?1",
        params![channel_id.to_string()],
    )?;
    Ok(())
}

pub fn sync_cached_messages(
    conn: &mut Connection,
    channel_id: ChannelId,
    messages: &[MessageView],
) -> rusqlite::Result<()> {
    if messages.is_empty() {
        return Ok(());
    }

    let mut min_ns = i64::MAX;
    let mut max_ns = i64::MIN;
    let mut prepared_records = Vec::with_capacity(messages.len());
    let mut server_id_set = HashSet::with_capacity(messages.len());

    for msg in messages {
        let ns = datetime_to_ns(msg.created_at);
        min_ns = min_ns.min(ns);
        max_ns = max_ns.max(ns);

        let author_str = msg.author_id.map(|a| a.to_string());
        let reply_str = msg.reply_to_id.map(|r| r.to_string());
        let forwarded_str = msg
            .forwarded_from
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok());
        let created_str = format_rfc3339_utc(msg.created_at)?;

        server_id_set.insert(msg.id);
        prepared_records.push((
            msg.id.to_string(),
            msg.channel_id.to_string(),
            author_str,
            &msg.author_name,
            &msg.content,
            i64::from(msg.edited),
            reply_str,
            forwarded_str,
            created_str,
            i64::from(msg.is_pending),
            ns,
        ));
    }

    let tx = conn.transaction()?;

    for rec in prepared_records {
        tx.execute(
            "INSERT INTO messages (id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                 content = excluded.content,
                 edited = excluded.edited,
                 reply_to_id = excluded.reply_to_id,
                 forwarded_from = excluded.forwarded_from,
                 is_pending = excluded.is_pending,
                 created_at_ns = excluded.created_at_ns;",
            params![
                rec.0, rec.1, rec.2, rec.3, rec.4, rec.5, rec.6, rec.7, rec.8, rec.9, rec.10,
            ],
        )?;
    }

    let existing_ids: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT id FROM messages WHERE channel_id = ?1 AND created_at_ns >= ?2 AND created_at_ns <= ?3 AND is_pending = 0",
        )?;
        let rows = stmt.query_map(params![channel_id.to_string(), min_ns, max_ns], |r| {
            r.get(0)
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };

    for old_id_str in existing_ids {
        match Uuid::parse_str(&old_id_str) {
            Ok(uuid) if !server_id_set.contains(&MessageId(uuid)) => {
                tx.execute("DELETE FROM messages WHERE id = ?1", params![old_id_str])?;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(%old_id_str, ?err, "Removing cached message with invalid UUID");
                tx.execute("DELETE FROM messages WHERE id = ?1", params![old_id_str])?;
            }
        }
    }

    tx.commit()?;
    Ok(())
}
