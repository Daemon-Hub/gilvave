//! Local SQLite offline cache database for Desktop and Android platforms.

mod friends;
mod messages;
mod servers;
#[cfg(test)]
mod tests;
mod tokens;

pub use friends::{get_cached_friends, sync_cached_friends};
pub use messages::{
    clear_cached_channel_messages, delete_cached_message, get_cached_messages, save_cached_message,
    sync_cached_messages, update_cached_message,
};
pub use servers::{
    get_cached_channels, get_cached_servers, sync_cached_channels, sync_cached_servers,
};
pub use tokens::{get_token, set_token};

use gilvave_core::uuid::Uuid;
use include_dir::{Dir, include_dir};
use rusqlite::{Connection, params, types::Type};
use std::fs;
use tauri::{AppHandle, Manager};
use time::format_description::well_known::Rfc3339;

/// Convenience alias for errors originating from rusqlite, IO, Tauri, or migrations.
pub type BoxResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

static MIGRATIONS_DIR: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/migrations");

pub(crate) fn load_migrations() -> BoxResult<rusqlite_migration::Migrations<'static>> {
    rusqlite_migration::Migrations::from_directory(&MIGRATIONS_DIR)
        .map_err(|e| format!("Failed to load migrations: {e}").into())
}

pub(crate) fn parse_uuid_col<T: From<Uuid>>(raw: &str, col_idx: usize) -> rusqlite::Result<T> {
    Uuid::parse_str(raw)
        .map(T::from)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(col_idx, Type::Text, Box::new(e)))
}

pub(crate) fn datetime_to_ns(dt: time::OffsetDateTime) -> i64 {
    let ns = dt.unix_timestamp_nanos();
    i64::try_from(ns).unwrap_or(if ns < 0 { i64::MIN } else { i64::MAX })
}

pub(crate) fn format_rfc3339_utc(dt: time::OffsetDateTime) -> rusqlite::Result<String> {
    dt.to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn backfill_message_timestamps_ns(conn: &mut Connection) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    let pending_rows: Vec<(String, String)> = {
        let mut stmt = tx.prepare("SELECT id, created_at FROM messages WHERE created_at_ns = 0")?;
        let mapped = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        mapped.collect::<rusqlite::Result<Vec<_>>>()?
    };

    for (id_str, created_str) in pending_rows {
        if let Ok(dt) = time::OffsetDateTime::parse(&created_str, &Rfc3339) {
            tx.execute(
                "UPDATE messages SET created_at_ns = ?1 WHERE id = ?2",
                params![datetime_to_ns(dt), id_str],
            )?;
        }
    }

    tx.commit()
}

pub fn initialize_database(app_handle: &AppHandle) -> BoxResult<Connection> {
    tracing::debug!("initialize_database");
    let app_dir = app_handle
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("app_local_data_dir: {e}"))?;
    fs::create_dir_all(&app_dir).map_err(|e| format!("create_dir_all: {e}"))?;

    let sqlite_path = app_dir.join("gilvave.sqlite");
    tracing::debug!(?sqlite_path, "открываю БД");

    let mut conn = Connection::open(&sqlite_path)
        .map_err(|e| format!("open {}: {e}", sqlite_path.display()))?;

    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| format!("journal_mode=WAL: {e}"))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| format!("foreign_keys=ON: {e}"))?;

    let migrations = load_migrations()?;
    migrations
        .to_latest(&mut conn)
        .map_err(|e| format!("migrations: {e}"))?;

    backfill_message_timestamps_ns(&mut conn)
        .map_err(|e| format!("backfill_message_timestamps_ns: {e}"))?;

    Ok(conn)
}
