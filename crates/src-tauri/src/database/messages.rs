//! Message caching, retrieval, updates, and synchronization with SQLite.

use super::{datetime_to_ns, format_rfc3339_utc, parse_uuid_col};
use gilvave_core::{
    dto::{
        command::CachedHistory,
        messages::{Delivery, MessageView},
    },
    ids::{ChannelId, MessageId},
    uuid::Uuid,
};
use rusqlite::{Connection, OptionalExtension, Statement, params};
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
        delivery: if pending_num != 0 {
            Delivery::AwaitingAck
        } else {
            Delivery::Confirmed
        },
    })
}

pub fn get_cached_messages(
    conn: &Connection,
    channel_id: ChannelId,
    limit: usize,
    position: CachedHistory,
) -> rusqlite::Result<Vec<MessageView>> {
    let ch_str = channel_id.to_string();
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);

    let mut messages = if let CachedHistory::Before(anchor) | CachedHistory::Around(anchor) =
        position
    {
        let anchor_id = anchor.to_string();
        let anchor_ns: Option<i64> = conn
            .prepare_cached("SELECT created_at_ns FROM messages WHERE id = ?1 AND channel_id = ?2")?
            .query_row(params![anchor_id, ch_str], |row| row.get(0))
            .optional()?;

        let Some(anchor_ns) = anchor_ns else {
            return Ok(Vec::new());
        };

        let older_limit = match position {
            CachedHistory::Around(_) => limit_i64 / 2,
            _ => limit_i64,
        };
        let mut stmt = conn.prepare_cached(
            "SELECT id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns
             FROM messages
             WHERE channel_id = ?1
               AND (created_at_ns, id) < (?2, ?3)
             ORDER BY created_at_ns DESC, id DESC
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![ch_str, anchor_ns, anchor_id, older_limit],
            row_to_message_view,
        )?;
        let mut older = valid_messages(rows).collect::<Vec<_>>();
        if matches!(position, CachedHistory::Around(_)) {
            older.reverse();
            let mut stmt = conn.prepare_cached(
                "SELECT id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns
                 FROM messages
                 WHERE channel_id = ?1 AND (created_at_ns, id) >= (?2, ?3)
                 ORDER BY created_at_ns ASC, id ASC LIMIT ?4",
            )?;
            let rows = stmt.query_map(
                params![ch_str, anchor_ns, anchor_id, limit_i64 - older_limit],
                row_to_message_view,
            )?;
            older.extend(valid_messages(rows));
            return Ok(older);
        }
        older
    } else {
        let mut stmt = conn.prepare_cached(
            "SELECT id, channel_id, author_id, author_name, content, edited, reply_to_id, forwarded_from, created_at, is_pending, created_at_ns
             FROM messages
             WHERE channel_id = ?1
             ORDER BY created_at_ns DESC, id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![ch_str, limit_i64], row_to_message_view)?;
        valid_messages(rows).collect::<Vec<_>>()
    };

    messages.reverse();
    Ok(messages)
}

fn valid_messages<I>(rows: I) -> impl Iterator<Item = MessageView>
where
    I: Iterator<Item = rusqlite::Result<MessageView>>,
{
    rows.filter_map(|res| match res {
        Ok(msg) => Some(msg),
        Err(err) => {
            tracing::warn!(?err, "Skipping corrupted cached message row");
            None
        }
    })
}

const UPSERT_MESSAGE: &str = "
    INSERT INTO messages (id, channel_id, author_id, author_name, content, edited, reply_to_id,
                          forwarded_from, created_at, is_pending, created_at_ns)
    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
    ON CONFLICT(id) DO UPDATE SET
        author_id = excluded.author_id,
        author_name = excluded.author_name,
        content = excluded.content,
        edited = excluded.edited,
        reply_to_id = excluded.reply_to_id,
        forwarded_from = excluded.forwarded_from,
        created_at = excluded.created_at,
        is_pending = excluded.is_pending,
        created_at_ns = excluded.created_at_ns";

fn upsert_message(
    stmt: &mut Statement<'_>,
    channel: &str,
    message: &MessageView,
) -> rusqlite::Result<()> {
    let mut id_buf = Uuid::encode_buffer();
    let mut author_buf = Uuid::encode_buffer();
    let mut reply_buf = Uuid::encode_buffer();
    let author = message
        .author_id
        .map(|id| id.0.as_hyphenated().encode_lower(&mut author_buf));
    let reply = message
        .reply_to_id
        .map(|id| id.0.as_hyphenated().encode_lower(&mut reply_buf));
    let forwarded = message
        .forwarded_from
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    stmt.execute(params![
        &*message.id.0.as_hyphenated().encode_lower(&mut id_buf),
        channel,
        author.as_deref(),
        message.author_name,
        message.content,
        message.edited,
        reply.as_deref(),
        forwarded,
        format_rfc3339_utc(message.created_at)?,
        message.delivery.is_pending(),
        datetime_to_ns(message.created_at),
    ])?;
    Ok(())
}

pub fn save_cached_message(conn: &Connection, message: &MessageView) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare_cached(UPSERT_MESSAGE)?;
    upsert_message(&mut stmt, &message.channel_id.to_string(), message)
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
    let Some(first) = messages.first() else {
        return Ok(());
    };
    let mut lower = (datetime_to_ns(first.created_at), first.id.0);
    let mut upper = lower;
    let mut page_ids = HashSet::with_capacity(messages.len());
    for message in messages {
        if message.channel_id != channel_id {
            return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "history page mixes channels",
                ),
            )));
        }
        let key = (datetime_to_ns(message.created_at), message.id.0);
        lower = lower.min(key);
        upper = upper.max(key);
        page_ids.insert(message.id.0);
    }

    let channel = channel_id.to_string();
    let tx = conn.transaction()?;
    // A page can split a run of messages with the same timestamp.
    let mut stale_ids = Vec::new();
    {
        let mut stmt = tx.prepare_cached(
            "SELECT id FROM messages WHERE channel_id = ?1 AND is_pending = 0
             AND (created_at_ns, id) BETWEEN (?2, ?3) AND (?4, ?5)",
        )?;
        let mut rows = stmt.query(params![
            channel,
            lower.0,
            lower.1.to_string(),
            upper.0,
            upper.1.to_string()
        ])?;
        while let Some(row) = rows.next()? {
            let id = row.get_ref(0)?.as_str().map_err(|err| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(err),
                )
            })?;
            if !Uuid::parse_str(id).is_ok_and(|uuid| page_ids.contains(&uuid)) {
                stale_ids.push(id.to_owned());
            }
        }
    }
    if !stale_ids.is_empty() {
        let mut delete = tx.prepare_cached("DELETE FROM messages WHERE id = ?1")?;
        for id in stale_ids {
            delete.execute([id])?;
        }
    }
    {
        let mut stmt = tx.prepare_cached(UPSERT_MESSAGE)?;
        for message in messages {
            upsert_message(&mut stmt, &channel, message)?;
        }
    }
    tx.commit()
}
