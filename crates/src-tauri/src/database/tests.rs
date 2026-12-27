#![allow(clippy::module_inception, clippy::unwrap_used, clippy::expect_used)]

use super::*;
use gilvave_core::{
    dto::{
        command::CachedHistory,
        messages::MessageView,
        servers::{ChannelType, ChannelView, ServerSmallPart},
    },
    ids::{ChannelId, MessageId, ServerId, UserId},
};
use rusqlite::Connection;
use time::format_description::well_known::Rfc3339;

fn setup_test_db() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    load_migrations().unwrap().to_latest(&mut conn).unwrap();
    conn
}

#[test]
fn test_migrations_create_schema() {
    let conn = setup_test_db();

    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    assert!(tables.contains(&"servers".to_string()));
    assert!(tables.contains(&"channels".to_string()));
    assert!(tables.contains(&"messages".to_string()));
    assert!(tables.contains(&"auth_tokens".to_string()));
    assert!(tables.contains(&"friends".to_string()));
}

#[test]
fn test_messages_crud_and_sync() {
    let mut conn = setup_test_db();
    let channel_id = ChannelId::new();
    let base = time::OffsetDateTime::parse("2026-11-27T12:00:00Z", &Rfc3339).unwrap();

    // Test fractional-second vs exact-second timestamp ordering & sync (where ASCII 'Z' > '.')
    let msg1 = MessageView {
        id: MessageId::new(),
        channel_id,
        author_id: Some(UserId::new()),
        author_name: "Alice".into(),
        content: "Hello at .500s".into(),
        edited: false,
        reply_to_id: None,
        forwarded_from: None,
        created_at: base + time::Duration::milliseconds(500),
        delivery: Default::default(),
    };

    let msg2 = MessageView {
        id: MessageId::new(),
        channel_id,
        author_id: Some(UserId::new()),
        author_name: "Bob".into(),
        content: "Hello at .000s (whole second)".into(),
        edited: false,
        reply_to_id: None,
        forwarded_from: None,
        created_at: base + time::Duration::seconds(1),
        delivery: Default::default(),
    };

    save_cached_message(&conn, &msg1).unwrap();
    save_cached_message(&conn, &msg2).unwrap();

    let cached = get_cached_messages(&conn, channel_id, 10, CachedHistory::Latest).unwrap();
    assert_eq!(cached.len(), 2);
    assert_eq!(cached[0].id, msg1.id);
    assert_eq!(cached[1].id, msg2.id);

    // Pagination with unknown before_id must explicitly return empty, not NULL mismatch
    let unknown_before = get_cached_messages(
        &conn,
        channel_id,
        10,
        CachedHistory::Before(MessageId::new()),
    )
    .unwrap();
    assert!(unknown_before.is_empty());

    // Pagination with valid before_id returns msg1
    let before_msg2 =
        get_cached_messages(&conn, channel_id, 10, CachedHistory::Before(msg2.id)).unwrap();
    assert_eq!(before_msg2.len(), 1);
    assert_eq!(before_msg2[0].id, msg1.id);

    update_cached_message(&conn, msg1.id, "Alice updated", true).unwrap();
    let cached = get_cached_messages(&conn, channel_id, 10, CachedHistory::Latest).unwrap();
    assert_eq!(cached[0].content, "Alice updated");
    assert!(cached[0].edited);

    // Sync batch with deletion: msg1 is absent on server in [base, base + 1s]
    let msg3 = MessageView {
        id: MessageId::new(),
        channel_id,
        author_id: Some(UserId::new()),
        author_name: "Charlie".into(),
        content: "Hello from Charlie".into(),
        edited: false,
        reply_to_id: None,
        forwarded_from: None,
        created_at: base,
        delivery: Default::default(),
    };

    sync_cached_messages(&mut conn, channel_id, &[msg3.clone(), msg2.clone()]).unwrap();

    let cached_after_sync =
        get_cached_messages(&conn, channel_id, 10, CachedHistory::Latest).unwrap();
    assert_eq!(cached_after_sync.len(), 2);
    assert!(cached_after_sync.iter().any(|m| m.id == msg3.id));
    assert!(cached_after_sync.iter().any(|m| m.id == msg2.id));
    assert!(!cached_after_sync.iter().any(|m| m.id == msg1.id));

    delete_cached_message(&conn, msg2.id).unwrap();
    let cached_after_delete =
        get_cached_messages(&conn, channel_id, 10, CachedHistory::Latest).unwrap();
    assert_eq!(cached_after_delete.len(), 1);
    assert_eq!(cached_after_delete[0].id, msg3.id);
}

#[test]
fn test_servers_and_channels_caching() {
    let mut conn = setup_test_db();
    let server_id = ServerId::new();

    let servers = vec![ServerSmallPart {
        id: server_id,
        name: "Main Server".into(),
        icon_url: "https://icon.png".into(),
        is_owner: true,
    }];

    sync_cached_servers(&mut conn, &servers).unwrap();
    let cached_servers = get_cached_servers(&conn).unwrap();
    assert_eq!(cached_servers.len(), 1);
    assert_eq!(cached_servers[0].name, "Main Server");
    assert!(cached_servers[0].is_owner);

    let channels = vec![
        ChannelView {
            id: ChannelId::new(),
            name: "general".into(),
            r#type: ChannelType::TEXT,
            position: 0,
        },
        ChannelView {
            id: ChannelId::new(),
            name: "voice-lounge".into(),
            r#type: ChannelType::VOICE,
            position: 1,
        },
    ];

    sync_cached_channels(&mut conn, server_id, &channels).unwrap();
    let cached_channels = get_cached_channels(&conn, server_id).unwrap();
    assert_eq!(cached_channels.len(), 2);
    assert_eq!(cached_channels[0].name, "general");
    assert_eq!(cached_channels[0].r#type, ChannelType::TEXT);
    assert_eq!(cached_channels[1].name, "voice-lounge");
    assert_eq!(cached_channels[1].r#type, ChannelType::VOICE);
}

#[test]
fn test_auth_tokens_caching() {
    let conn = setup_test_db();

    assert_eq!(get_token(&conn, "access_token").unwrap(), None);

    set_token(&conn, "access_token", "sample_access_jwt").unwrap();
    assert_eq!(
        get_token(&conn, "access_token").unwrap(),
        Some("sample_access_jwt".to_string())
    );

    set_token(&conn, "refresh_token", "sample_refresh_jwt").unwrap();
    assert_eq!(
        get_token(&conn, "refresh_token").unwrap(),
        Some("sample_refresh_jwt".to_string())
    );

    set_token(&conn, "access_token", "updated_jwt").unwrap();
    assert_eq!(
        get_token(&conn, "access_token").unwrap(),
        Some("updated_jwt".to_string())
    );

    set_token(&conn, "access_token", "").unwrap();
    assert_eq!(get_token(&conn, "access_token").unwrap(), None);
    assert_eq!(
        get_token(&conn, "refresh_token").unwrap(),
        Some("sample_refresh_jwt".to_string())
    );
}

fn cached_message(channel_id: ChannelId, id: u128) -> MessageView {
    MessageView {
        id: MessageId(gilvave_core::uuid::Uuid::from_u128(id)),
        channel_id,
        author_id: Some(UserId::new()),
        author_name: "Alice".into(),
        content: format!("message {id}"),
        edited: false,
        reply_to_id: None,
        forwarded_from: None,
        created_at: time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(1),
        delivery: Default::default(),
    }
}

#[test]
fn cache_upserts_refresh_author_and_both_timestamp_columns() -> rusqlite::Result<()> {
    let mut conn = setup_test_db();
    let channel = ChannelId::new();
    let mut msg = cached_message(channel, 1);
    save_cached_message(&conn, &msg)?;
    msg.created_at += time::Duration::microseconds(7);
    msg.author_name = "Alicia".into();
    msg.author_id = None;
    save_cached_message(&conn, &msg)?;
    assert_eq!(
        get_cached_messages(&conn, channel, 1, CachedHistory::Latest)?,
        [msg.clone()]
    );
    msg.created_at += time::Duration::seconds(1);
    msg.author_name = "Alice".into();
    sync_cached_messages(&mut conn, channel, std::slice::from_ref(&msg))?;
    assert_eq!(
        get_cached_messages(&conn, channel, 1, CachedHistory::Latest)?,
        [msg]
    );
    Ok(())
}

#[test]
fn cache_reconciles_only_the_returned_page_even_at_equal_timestamps() -> rusqlite::Result<()> {
    let mut conn = setup_test_db();
    let channel = ChannelId::new();
    let mut messages: Vec<_> = (1..=6).map(|id| cached_message(channel, id)).collect();
    messages[2].delivery = gilvave_core::dto::messages::Delivery::AwaitingAck;
    for msg in &messages {
        save_cached_message(&conn, msg)?;
    }
    sync_cached_messages(
        &mut conn,
        channel,
        &[messages[4].clone(), messages[1].clone()],
    )?;
    let page = get_cached_messages(&conn, channel, 10, CachedHistory::Latest)?;
    let ids: Vec<_> = page.iter().map(|m| m.id.0.as_u128()).collect();
    assert_eq!(ids, [1, 2, 3, 5, 6]);
    let earlier = get_cached_messages(&conn, channel, 2, CachedHistory::Before(messages[4].id))?;
    assert_eq!(earlier, messages[1..3]);
    Ok(())
}

#[test]
fn cache_rejects_mixed_channels_without_changing_any_rows() -> rusqlite::Result<()> {
    let mut conn = setup_test_db();
    let channel = ChannelId::new();
    let other = ChannelId::new();
    let existing = cached_message(channel, 2);
    save_cached_message(&conn, &existing)?;
    let mixed = [cached_message(channel, 1), cached_message(other, 3)];
    assert!(sync_cached_messages(&mut conn, channel, &mixed).is_err());
    assert_eq!(
        get_cached_messages(&conn, channel, 10, CachedHistory::Latest)?,
        [existing]
    );
    assert!(get_cached_messages(&conn, other, 10, CachedHistory::Latest)?.is_empty());
    Ok(())
}

#[test]
fn cache_sync_rolls_back_deletions_on_write_error() -> rusqlite::Result<()> {
    let mut conn = setup_test_db();
    let channel = ChannelId::new();
    let existing = cached_message(channel, 2);
    save_cached_message(&conn, &existing)?;
    conn.execute_batch(
        "CREATE TRIGGER fail_last BEFORE INSERT ON messages WHEN NEW.content = 'message 3'
         BEGIN SELECT RAISE(ABORT, 'simulated interrupted sync'); END;",
    )?;
    let page = [cached_message(channel, 1), cached_message(channel, 3)];
    assert!(sync_cached_messages(&mut conn, channel, &page).is_err());
    assert_eq!(
        get_cached_messages(&conn, channel, 10, CachedHistory::Latest)?,
        [existing]
    );
    Ok(())
}

#[test]
fn offline_window_includes_the_anchor_and_keeps_equal_timestamps_ordered() -> rusqlite::Result<()> {
    let mut conn = setup_test_db();
    let channel = ChannelId::new();
    let rows: Vec<_> = (1..=160).map(|id| cached_message(channel, id)).collect();
    sync_cached_messages(&mut conn, channel, &rows)?;
    let around = CachedHistory::Around(rows[20].id);
    assert_eq!(
        get_cached_messages(&conn, channel, 9, around)?,
        rows[16..25]
    );
    assert_eq!(
        get_cached_messages(&conn, channel, 1, around)?,
        rows[20..21]
    );
    assert_eq!(get_cached_messages(&conn, channel, 80, around)?, rows[..60]);
    assert!(get_cached_messages(&conn, channel, 0, around)?.is_empty());
    assert!(get_cached_messages(&conn, ChannelId::new(), 9, around)?.is_empty());
    delete_cached_message(&conn, rows[20].id)?;
    assert!(get_cached_messages(&conn, channel, 9, around)?.is_empty());
    Ok(())
}
