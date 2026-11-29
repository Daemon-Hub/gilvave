#![allow(clippy::module_inception, clippy::unwrap_used, clippy::expect_used)]

use super::*;
use gilvave_core::{
    dto::{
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
        is_pending: false,
        is_failed: false,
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
        is_pending: false,
        is_failed: false,
    };

    save_cached_message(&conn, &msg1).unwrap();
    save_cached_message(&conn, &msg2).unwrap();

    let cached = get_cached_messages(&conn, channel_id, 10, None).unwrap();
    assert_eq!(cached.len(), 2);
    assert_eq!(cached[0].id, msg1.id);
    assert_eq!(cached[1].id, msg2.id);

    // Pagination with unknown before_id must explicitly return empty, not NULL mismatch
    let unknown_before =
        get_cached_messages(&conn, channel_id, 10, Some(MessageId::new())).unwrap();
    assert!(unknown_before.is_empty());

    // Pagination with valid before_id returns msg1
    let before_msg2 = get_cached_messages(&conn, channel_id, 10, Some(msg2.id)).unwrap();
    assert_eq!(before_msg2.len(), 1);
    assert_eq!(before_msg2[0].id, msg1.id);

    update_cached_message(&conn, msg1.id, "Alice updated", true).unwrap();
    let cached = get_cached_messages(&conn, channel_id, 10, None).unwrap();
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
        is_pending: false,
        is_failed: false,
    };

    sync_cached_messages(&mut conn, channel_id, &[msg3.clone(), msg2.clone()]).unwrap();

    let cached_after_sync = get_cached_messages(&conn, channel_id, 10, None).unwrap();
    assert_eq!(cached_after_sync.len(), 2);
    assert!(cached_after_sync.iter().any(|m| m.id == msg3.id));
    assert!(cached_after_sync.iter().any(|m| m.id == msg2.id));
    assert!(!cached_after_sync.iter().any(|m| m.id == msg1.id));

    delete_cached_message(&conn, msg2.id).unwrap();
    let cached_after_delete = get_cached_messages(&conn, channel_id, 10, None).unwrap();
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
