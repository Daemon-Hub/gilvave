#![allow(clippy::unwrap_used, clippy::expect_used)]

use gilvave_core::{
    dto::{
        command::{CommandArgs, CommandResponse, CommandResult},
        messages::MessageView,
        servers::channels::{ChannelType, ChannelView},
        servers::{MemberView, Server, ServerCreateInfo, ServerSmallPart},
        users::{
            AuthTokensResponse, CreateThemeInfo, LoginRequest, RegisterRequest, SessionView,
            UpdateTokensRequest, UserView,
        },
    },
    error::{ErrorInfo, ErrorMessage},
    ids::{ChannelId, MessageId, ServerId, UserId},
    settings::DeviceInfo,
};
use time::OffsetDateTime;
use uuid::Uuid;

const TEST_UUID: &str = "550e8400-e29b-41d4-a716-446655440000";
const TEST_UUID_2: &str = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";

fn test_uuid() -> Uuid {
    Uuid::parse_str(TEST_UUID).unwrap()
}

fn test_uuid_2() -> Uuid {
    Uuid::parse_str(TEST_UUID_2).unwrap()
}

#[test]
fn test_error_info_default() {
    let err = ErrorInfo::service_unavailable("service unavailable");
    assert_eq!(err.0, 503);
    assert_eq!(err.1, "service unavailable");
}

#[test]
fn test_error_info_custom() {
    let err = ErrorInfo(404, "not found".to_string());
    assert_eq!(err.0, 404);
    assert_eq!(err.1, "not found");
}

#[test]
fn test_error_info_clone() {
    let err = ErrorInfo(500, "server error".to_string());
    let cloned = err.clone();
    assert_eq!(err, cloned);
}

#[test]
fn test_register_request_serialize() {
    let req = RegisterRequest {
        username: "testuser".to_string(),
        email: "test@example.com".to_string(),
        password: "password123".to_string(),
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(json.contains("testuser"));
    assert!(json.contains("test@example.com"));
}

#[test]
fn test_register_request_deserialize() {
    let json = r#"{"username":"testuser","email":"test@example.com","password":"password123"}"#;
    let req: RegisterRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.username, "testuser");
    assert_eq!(req.email, "test@example.com");
    assert_eq!(req.password, "password123");
}

#[test]
fn test_login_request_serialize() {
    let req = LoginRequest {
        email: "user@test.com".to_string(),
        password: "secret".to_string(),
        device_info: DeviceInfo::default().to_json(),
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(json.contains("user@test.com"));
}

#[test]
fn test_login_request_deserialize() {
    let json = r#"{"email":"user@test.com","password":"secret"}"#;
    let req: LoginRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.email, "user@test.com");
    assert_eq!(req.password, "secret");
}

#[test]
fn test_auth_tokens_response_deserialize() {
    let json = r#"{"access_token":"abc123","refresh_token":"xyz789"}"#;
    let res: AuthTokensResponse = serde_json::from_str(json).unwrap();
    assert_eq!(res.access_token, "abc123");
    assert_eq!(res.refresh_token, "xyz789");
}

#[test]
fn test_auth_tokens_response_serialize_roundtrip() {
    let res = AuthTokensResponse {
        access_token: "access123".to_string(),
        refresh_token: "refresh456".to_string(),
    };
    let json = serde_json::to_string(&res).unwrap();
    let parsed: AuthTokensResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(res.access_token, parsed.access_token);
    assert_eq!(res.refresh_token, parsed.refresh_token);
}

#[test]
fn test_update_tokens_request_serialize() {
    let req = UpdateTokensRequest {
        refresh_token: "refresh123".to_string(),
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(json.contains("refresh123"));
}

#[test]
fn test_user_view_deserialize() {
    let json = format!(
        r#"{{"id":"{}","username":"alice","email":"alice@example.com","is_active":true,"joined_at":"2026-10-20T20:26:00Z","profile":{{"avatar":"https://example.com/avatar.png","bio":"hello"}}}}"#,
        TEST_UUID
    );
    let user: UserView = serde_json::from_str(&json).unwrap();
    assert_eq!(user.id.0, test_uuid());
    assert_eq!(user.username, "alice");
    assert!(user.is_active);
    assert_eq!(user.avatar(), "https://example.com/avatar.png");
    assert_eq!(user.bio(), "hello");
}

#[test]
fn test_user_view_inactive() {
    let json = format!(
        r#"{{"id":"{}","username":"bob","email":"bob@test.com","is_active":false,"profile":{{"avatar":""}}}}"#,
        TEST_UUID
    );
    let user: UserView = serde_json::from_str(&json).unwrap();
    assert!(!user.is_active);
}

#[test]
fn test_user_view_null_joined_at() {
    let json = format!(
        r#"{{"id":"{}","username":"bob","email":"bob@test.com","is_active":false,"joined_at":null,"profile":{{"avatar":""}}}}"#,
        TEST_UUID
    );
    let user: UserView = serde_json::from_str(&json).unwrap();
    assert_eq!(user.joined_at, None);
}

#[test]
fn test_server_view_deserialize() {
    let json = format!(
        r#"{{"id":"{}","name":"My Server","icon_url":"https://example.com/icon.png","created_at":"2024-01-15T10:30:00Z"}}"#,
        TEST_UUID
    );
    let server: ServerSmallPart = serde_json::from_str(&json).unwrap();
    assert_eq!(server.id.0, test_uuid());
    assert_eq!(server.name, "My Server");
    assert!(server.icon_url.contains("icon.png"));
}

#[test]
fn test_server_create_info_serialize() {
    let info = ServerCreateInfo {
        name: "New Server".to_string(),
        is_public: true,
    };
    let json = serde_json::to_string(&info).unwrap();
    assert!(json.contains("New Server"));
    assert!(json.contains("true"));
}

#[test]
fn test_server_create_info_no_icon() {
    let info = ServerCreateInfo {
        name: "Private Server".to_string(),
        is_public: false,
    };
    let json = serde_json::to_string(&info).unwrap();
    assert!(json.contains("Private Server"));
    assert!(json.contains("false"));
}

#[test]
fn test_member_view_deserialize() {
    let json = format!(
        r#"{{"user_id":"{}","username":"bob","avatar":"https://example.com/bob.png"}}"#,
        TEST_UUID
    );
    let member: MemberView = serde_json::from_str(&json).unwrap();
    assert_eq!(member.user_id.0, test_uuid());
    assert_eq!(member.username, "bob");
}

#[test]
fn test_channel_view_deserialize_text() {
    let json = format!(
        r#"{{"id":"{}","name":"general","type":"TEXT","position":0}}"#,
        TEST_UUID
    );
    let channel: ChannelView = serde_json::from_str(&json).unwrap();
    assert_eq!(channel.id.0, test_uuid());
    assert_eq!(channel.name, "general");
    assert_eq!(channel.r#type, ChannelType::TEXT);
    assert_eq!(channel.position, 0);
}

#[test]
fn test_channel_view_deserialize_voice() {
    let json = format!(
        r#"{{"id":"{}","name":"voice","type":"VOICE","position":1}}"#,
        TEST_UUID
    );
    let channel: ChannelView = serde_json::from_str(&json).unwrap();
    assert_eq!(channel.r#type, ChannelType::VOICE);
    assert_eq!(channel.position, 1);
}

#[test]
fn test_channel_type_invalid() {
    let json = format!(
        r#"{{"id":"{}","name":"bad","type":"INVALID","position":2}}"#,
        TEST_UUID
    );
    let result = serde_json::from_str::<ChannelView>(&json);
    assert!(result.is_err());
}

#[test]
fn test_user_view_debug() {
    let json = format!(
        r#"{{"id":"{}","username":"test","email":"test@test.com","is_active":false,"profile":{{"avatar":""}}}}"#,
        TEST_UUID
    );
    let user: UserView = serde_json::from_str(&json).unwrap();
    let debug_str = format!("{:?}", user);
    assert!(debug_str.contains("test"));
}

#[test]
fn test_server_view_eq() {
    let json = format!(
        r#"{{"id":"{}","name":"Server","icon_url":"","created_at":"2024-01-01T00:00:00Z"}}"#,
        TEST_UUID
    );
    let s1: ServerSmallPart = serde_json::from_str(&json).unwrap();
    let s2: ServerSmallPart = serde_json::from_str(&json).unwrap();
    assert_eq!(s1, s2);
}

#[test]
fn test_channel_view_eq() {
    let c1 = ChannelView {
        id: ChannelId(test_uuid()),
        name: "test".to_string(),
        r#type: ChannelType::TEXT,
        position: 0,
    };
    let c2 = ChannelView {
        id: ChannelId(test_uuid()),
        name: "test".to_string(),
        r#type: ChannelType::TEXT,
        position: 0,
    };
    assert_eq!(c1, c2);
}

#[test]
fn test_channel_view_neq() {
    let c1 = ChannelView {
        id: ChannelId(test_uuid()),
        name: "general".to_string(),
        r#type: ChannelType::TEXT,
        position: 0,
    };
    let c2 = ChannelView {
        id: ChannelId(test_uuid_2()),
        name: "general".to_string(),
        r#type: ChannelType::TEXT,
        position: 0,
    };
    assert_ne!(c1, c2);
}

#[test]
fn test_server_view_different_names() {
    let s1 = ServerSmallPart {
        id: ServerId(test_uuid()),
        name: "Server A".to_string(),
        icon_url: "".to_string(),
        is_owner: false,
    };
    let s2 = ServerSmallPart {
        id: ServerId(test_uuid()),
        name: "Server B".to_string(),
        icon_url: "".to_string(),
        is_owner: false,
    };
    assert_ne!(s1, s2);
}

#[test]
fn test_error_info_serialize() {
    let err = ErrorInfo(400, "bad request".to_string());
    let json = serde_json::to_string(&err).unwrap();
    assert!(json.contains("400"));
    assert!(json.contains("bad request"));
}

#[test]
fn test_error_info_deserialize() {
    let json = r#"[422,"validation failed"]"#;
    let err: ErrorInfo = serde_json::from_str(json).unwrap();
    assert_eq!(err.0, 422);
    assert_eq!(err.1, "validation failed");
}

#[test]
fn test_register_request_empty_fields() {
    let req = RegisterRequest {
        username: "".to_string(),
        email: "".to_string(),
        password: "".to_string(),
    };
    let json = serde_json::to_string(&req).unwrap();
    let parsed: RegisterRequest = serde_json::from_str(&json).unwrap();
    assert!(parsed.username.is_empty());
    assert!(parsed.email.is_empty());
    assert!(parsed.password.is_empty());
}

#[test]
fn test_login_request_special_characters() {
    let req = LoginRequest {
        email: "user+tag@domain.com".to_string(),
        password: "p@$$w0rd!#%".to_string(),
        device_info: DeviceInfo::default().to_json(),
    };
    let json = serde_json::to_string(&req).unwrap();
    let parsed: LoginRequest = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.email, req.email);
    assert_eq!(parsed.password, req.password);
}

#[test]
fn test_auth_tokens_empty() {
    let res = AuthTokensResponse {
        access_token: "".to_string(),
        refresh_token: "".to_string(),
    };
    let json = serde_json::to_string(&res).unwrap();
    let parsed: AuthTokensResponse = serde_json::from_str(&json).unwrap();
    assert!(parsed.access_token.is_empty());
    assert!(parsed.refresh_token.is_empty());
}

#[test]
fn test_channel_view_positions() {
    let positions = vec![0, 1, 5, 100, -1];
    for pos in positions {
        let json = format!(
            r#"{{"id":"{}","name":"ch","type":"TEXT","position":{}}}"#,
            TEST_UUID, pos
        );
        let ch: ChannelView = serde_json::from_str(&json).unwrap();
        assert_eq!(ch.position, pos);
    }
}

#[test]
fn test_error_message_deserialize() {
    let json = r#"{"error":"invalid token provided"}"#;
    let err_msg: ErrorMessage = serde_json::from_str(json).unwrap();
    assert_eq!(err_msg.error, "invalid token provided");
}

#[test]
fn test_server_full_serialization() {
    let s_id = ServerId(test_uuid());
    let o_id = UserId(test_uuid_2());
    let now = OffsetDateTime::now_utc();
    let server = Server {
        id: s_id,
        name: "Full Server Test".to_string(),
        owner_id: o_id,
        description: "Test description".to_string(),
        icon_url: "https://cdn.example.com/srv.png".to_string(),
        cover: "https://cdn.example.com/cover.png".to_string(),
        is_public: false,
        members_count: 5,
        created_at: now,
    };
    let json = serde_json::to_string(&server).unwrap();
    let parsed: Server = serde_json::from_str(&json).unwrap();
    assert_eq!(server.id, parsed.id);
    assert_eq!(server.name, parsed.name);
    assert_eq!(server.owner_id, parsed.owner_id);
    assert_eq!(server.is_public, parsed.is_public);
}

#[test]
fn test_message_view_serialization() {
    let m_id = MessageId(test_uuid());
    let c_id = ChannelId(test_uuid_2());
    let u_id = UserId(test_uuid());
    let now = OffsetDateTime::now_utc();

    let msg = MessageView {
        id: m_id,
        channel_id: c_id,
        author_id: Some(u_id),
        author_name: "author1".to_string(),
        content: "Hello from test".to_string(),
        edited: false,
        reply_to_id: None,
        forwarded_from: None,
        created_at: now,
        delivery: Default::default(),
    };

    let json = serde_json::to_string(&msg).unwrap();
    let parsed: MessageView = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.id, msg.id);
    assert_eq!(parsed.channel_id, msg.channel_id);
    assert_eq!(parsed.author_name, "author1");
    assert_eq!(parsed.content, "Hello from test");
}

#[test]
fn test_message_view_reply_and_forward() {
    use gilvave_core::dto::messages::ForwardedFrom;

    let m_id = MessageId(test_uuid());
    let c_id = ChannelId(test_uuid_2());
    let reply_id = MessageId(test_uuid());
    let now = OffsetDateTime::now_utc();

    let fwd = ForwardedFrom {
        author_name: Some("original_author".to_string()),
        channel_name: Some("general".to_string()),
        server_name: Some("My Server".to_string()),
        channel_id: Some(c_id),
        message_id: Some(reply_id),
    };
    let fwd_json = serde_json::to_value(&fwd).unwrap();

    let msg = MessageView {
        id: m_id,
        channel_id: c_id,
        author_id: None,
        author_name: "forwarder".to_string(),
        content: "forwarded content".to_string(),
        edited: true,
        reply_to_id: Some(reply_id),
        forwarded_from: Some(fwd_json),
        created_at: now,
        delivery: Default::default(),
    };

    let json = serde_json::to_string(&msg).unwrap();
    let parsed: MessageView = serde_json::from_str(&json).unwrap();
    assert!(parsed.edited);
    assert_eq!(parsed.reply_to_id, Some(reply_id));
    let parsed_fwd = parsed.parse_forwarded_from().unwrap();
    assert_eq!(parsed_fwd.author_name.as_deref(), Some("original_author"));
    assert_eq!(parsed_fwd.channel_name.as_deref(), Some("general"));
}

#[test]
fn test_message_view_backward_compatibility() {
    let raw = r#"{
        "id": "018e6e58-39cb-72b1-912a-464a4d467c69",
        "channel_id": "4693b482-626a-4b08-8e62-ef5a8eb85cb9",
        "author_id": null,
        "author_name": "legacy",
        "content": "legacy msg",
        "created_at": "2026-10-26T18:00:00Z"
    }"#;
    let parsed: MessageView = serde_json::from_str(raw).unwrap();
    assert!(!parsed.edited);
    assert!(parsed.delivery.is_confirmed());
    assert_eq!(parsed.reply_to_id, None);
    assert_eq!(parsed.forwarded_from, None);
    assert_eq!(parsed.parse_forwarded_from(), None);
}

#[test]
fn history_commands_include_the_request_and_exact_cursor() {
    use gilvave_core::dto::ws::HistoryPosition;

    let channel = ChannelId(test_uuid());
    let id = MessageId(test_uuid_2());
    let request = Uuid::from_u128(42);
    let time = OffsetDateTime::from_unix_timestamp_nanos(123_456_789).unwrap();
    for (position, op) in [
        (HistoryPosition::Latest, "CHANNEL_HISTORY_LATEST"),
        (HistoryPosition::Around(id), "CHANNEL_HISTORY_AROUND"),
        (HistoryPosition::Before(time, id), "CHANNEL_HISTORY_BEFORE"),
        (HistoryPosition::After(time, id), "CHANNEL_HISTORY_AFTER"),
    ] {
        let payload = serde_json::to_value(position.command(channel, request)).unwrap();
        assert_eq!(payload["op"], op);
        let data = &payload["d"];
        assert_eq!(data["channel_id"], TEST_UUID);
        assert_eq!(data["request_id"], request.to_string());
        assert_eq!(
            data.get("message_id").and_then(|v| v.as_str()),
            (position != HistoryPosition::Latest).then_some(TEST_UUID_2)
        );
        assert_eq!(
            data.get("timestamp").and_then(|v| v.as_str()),
            matches!(
                position,
                HistoryPosition::Before(..) | HistoryPosition::After(..)
            )
            .then_some("1970-01-01T00:00:00.123456789Z")
        );
    }
}

#[test]
fn history_responses_identify_empty_pages_and_failures() {
    use gilvave_core::dto::ws::ServerRecieve;
    let base = serde_json::json!({"channel_id": TEST_UUID, "request_id": TEST_UUID_2});
    let failure = serde_json::json!({"op": "CHANNEL_HISTORY_FAILED", "d": base});
    assert!(matches!(serde_json::from_value(failure).unwrap(),
        ServerRecieve::ChannelHistoryFailed { channel_id, request_id }
            if channel_id == ChannelId(test_uuid()) && request_id == test_uuid_2()));
    for newer in [None, Some(true)] {
        let mut data = base.clone();
        data["messages"] = serde_json::json!([]);
        data["has_more"] = serde_json::json!(false);
        if let Some(value) = newer {
            data["has_newer"] = serde_json::json!(value);
        }
        let page = serde_json::json!({"op": "CHANNEL_HISTORY_PAGE", "d": data});
        assert!(matches!(serde_json::from_value(page).unwrap(),
            ServerRecieve::ChannelHistoryPage { channel_id, request_id, messages, has_more: false, has_newer }
                if channel_id == ChannelId(test_uuid()) && request_id == test_uuid_2()
                   && messages.is_empty() && has_newer == newer.unwrap_or(false)));
    }
}

#[test]
fn send_results_correlate_the_temporary_id_with_server_time() {
    use gilvave_core::dto::ws::ServerRecieve;
    let id = Uuid::from_u128(7);
    let mut data = serde_json::json!({"channel_id": TEST_UUID, "client_id": TEST_UUID_2});
    let rejected = serde_json::json!({"op": "MESSAGE_REJECTED", "d": data});
    assert!(matches!(serde_json::from_value(rejected).unwrap(),
        ServerRecieve::MessageRejected { channel_id, client_id }
            if channel_id == ChannelId(test_uuid()) && client_id == MessageId(test_uuid_2())));
    data["message_id"] = serde_json::json!(id);
    data["created_at"] = serde_json::json!("1970-01-01T00:00:00.123456Z");
    let accepted = serde_json::json!({"op": "MESSAGE_ACCEPTED", "d": data});
    assert!(matches!(serde_json::from_value(accepted).unwrap(),
        ServerRecieve::MessageAccepted { channel_id, client_id, message_id, created_at }
            if channel_id == ChannelId(test_uuid()) && client_id == MessageId(test_uuid_2())
                && message_id == MessageId(id) && created_at.unix_timestamp_nanos() == 123_456_000));
}

#[test]
fn test_ws_message_update_and_delete() {
    use gilvave_core::dto::ws::{ServerRecieve, ServerSend};

    let m_id = MessageId(test_uuid());
    let c_id = ChannelId(test_uuid_2());

    let send_update = ServerSend::MessageUpdate {
        channel_id: c_id,
        message_id: m_id,
        content: "updated text".to_string(),
    };
    let json_up = serde_json::to_string(&send_update).unwrap();
    assert!(json_up.contains("MESSAGE_UPDATE"));

    let send_del = ServerSend::MessageDelete {
        channel_id: c_id,
        message_id: m_id,
    };
    let json_del = serde_json::to_string(&send_del).unwrap();
    assert!(json_del.contains("MESSAGE_DELETE"));

    let recv_del = ServerRecieve::MessageDelete {
        channel_id: c_id,
        message_id: m_id,
    };
    let json_recv_del = serde_json::to_string(&recv_del).unwrap();
    let parsed_recv: ServerRecieve = serde_json::from_str(&json_recv_del).unwrap();
    match parsed_recv {
        ServerRecieve::MessageDelete {
            channel_id,
            message_id,
        } => {
            assert_eq!(channel_id, c_id);
            assert_eq!(message_id, m_id);
        }
        _ => panic!("Expected MessageDelete"),
    }
}

#[test]
fn test_http_command_args_to_json() {
    let cmd = CommandArgs::SetAccessToken {
        token: "token_val".to_string(),
    };
    let json_val = cmd.to_json();
    assert!(json_val.get("command").is_some());

    let parsed: CommandArgs = serde_json::from_value(json_val["command"].clone()).unwrap();
    match parsed {
        CommandArgs::SetAccessToken { token } => assert_eq!(token, "token_val"),
        _ => panic!("Expected SetAccessToken"),
    }
}

#[test]
fn test_command_result_states() {
    let ok = CommandResult::Ok(CommandResponse::GetAccessToken("token".to_string()));
    assert!(ok.is_ok());

    let err = CommandResult::Error(ErrorInfo(401, "unauthorized".to_string()));
    assert!(!err.is_ok());
}

#[test]
fn test_session_view_serialization() {
    let now = OffsetDateTime::now_utc();
    let session = SessionView {
        id: "sess_123".to_string(),
        device_info: DeviceInfo {
            platform: Some("Windows".to_string()),
            os_version: Some("11".to_string()),
            client: "desktop".to_string(),
            client_version: "0.1.0".to_string(),
            device_name: Some("DESKTOP-ABC".to_string()),
            browser: None,
            browser_version: None,
        },
        ip_address: Some("192.168.1.10".to_string()),
        location: Some("Moscow, Russia".to_string()),
        last_used_at: now,
        created_at: now,
        is_current: true,
    };

    let json = serde_json::to_string(&session).unwrap();
    assert!(json.contains("last_used_at"));
    let parsed: SessionView = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.id, "sess_123");
    assert_eq!(parsed.device_info.client, "desktop");
    assert_eq!(
        parsed.device_info.device_name.as_deref(),
        Some("DESKTOP-ABC")
    );
    assert_eq!(parsed.display_name(), "DESKTOP-ABC (Windows)");
    assert_eq!(parsed.client_kind(), "desktop");
    assert!(parsed.is_current);

    let legacy_parsed: SessionView = serde_json::from_str(&json).unwrap();
    assert_eq!(legacy_parsed.id, "sess_123");
}

#[test]
fn test_device_info_numeric_os_version() {
    let json =
        r#"{"client":"desktop","platform":"Windows","os_version":11,"client_version":"0.1.0"}"#;
    let parsed: DeviceInfo = serde_json::from_str(json).unwrap();
    assert_eq!(parsed.os_version.as_deref(), Some("11"));

    let json_float =
        r#"{"client":"desktop","platform":"Windows","os_version":11.5,"client_version":"0.1.0"}"#;
    let parsed_float: DeviceInfo = serde_json::from_str(json_float).unwrap();
    assert_eq!(parsed_float.os_version.as_deref(), Some("11.5"));

    let json_str =
        r#"{"client":"desktop","platform":"Windows","os_version":"11","client_version":"0.1.0"}"#;
    let parsed_str: DeviceInfo = serde_json::from_str(json_str).unwrap();
    assert_eq!(parsed_str.os_version.as_deref(), Some("11"));

    let json_null =
        r#"{"client":"desktop","platform":"Windows","os_version":null,"client_version":"0.1.0"}"#;
    let parsed_null: DeviceInfo = serde_json::from_str(json_null).unwrap();
    assert_eq!(parsed_null.os_version, None);

    // Test exact backend response: Vec<(SessionView, bool)>
    let server_payload = r#"[
        [
            {
                "id": "550e8400-e29b-41d4-a716-446655440000",
                "device_info": {
                    "client": "desktop",
                    "platform": "Windows",
                    "os_version": 11,
                    "client_version": "0.1.0"
                },
                "ip_address": "127.0.0.1",
                "location": null,
                "last_used_at": "2026-10-19T20:00:00Z",
                "created_at": "2026-10-19T19:00:00Z"
            },
            true
        ]
    ]"#;

    let sessions_tuple: Vec<(SessionView, bool)> = serde_json::from_str(server_payload).unwrap();
    assert_eq!(sessions_tuple.len(), 1);
    let (mut session, is_curr) = sessions_tuple.into_iter().next().unwrap();
    session.is_current = is_curr;
    assert_eq!(session.id, "550e8400-e29b-41d4-a716-446655440000");
    assert!(session.is_current);
    assert_eq!(session.device_info.os_version.as_deref(), Some("11"));
}

#[test]
fn test_create_theme_info_serde() {
    let info = CreateThemeInfo {
        name: "Neon Cyber".to_string(),
        description: "Vibrant synthwave theme".to_string(),
        config: serde_json::json!({
            "palette": { "primary": "#ff007f" }
        }),
    };
    let json_str = serde_json::to_string(&info).unwrap();
    let deserialized: CreateThemeInfo = serde_json::from_str(&json_str).unwrap();
    assert_eq!(deserialized.name, "Neon Cyber");
    assert_eq!(deserialized.description, "Vibrant synthwave theme");
    assert_eq!(deserialized.config["palette"]["primary"], "#ff007f");
}

#[test]
fn test_friends_dto_serde() {
    use gilvave_core::dto::users::friends::*;

    let friend = FriendView {
        id: UserId::new(),
        username: "testuser".to_string(),
        display_name: "Test User".to_string(),
        avatar: "https://example.com/avatar.png".to_string(),
        created_at: OffsetDateTime::now_utc(),
    };
    let json_str = serde_json::to_string(&friend).unwrap();
    let deserialized: FriendView = serde_json::from_str(&json_str).unwrap();
    assert_eq!(deserialized.username, "testuser");
    assert_eq!(deserialized.display_name, "Test User");

    let req = SendFriendRequest {
        user_id: None,
        username: Some("alice".to_string()),
    };
    let json_req = serde_json::to_string(&req).unwrap();
    assert!(json_req.contains("alice"));
    assert!(!json_req.contains("user_id"));

    let res = SendFriendResponse {
        status: FriendRequestResult::Sent,
        message: "Запрос отправлен".to_string(),
    };
    let json_res = serde_json::to_string(&res).unwrap();
    assert!(json_res.contains("\"status\":\"sent\""));
}

#[test]
fn test_voice_ice_servers_roundtrip() {
    use gilvave_core::dto::{voice::IceServerConfig, ws::ServerRecieve};

    let payload = r#"{
        "op": "VOICE_ICE_SERVERS",
        "d": {
            "ice_servers": [
                { "urls": ["stun:127.0.0.1:3478"] },
                {
                    "urls": ["turn:127.0.0.1:3478?transport=udp", "turns:127.0.0.1:5349?transport=tcp"],
                    "username": "gilvave",
                    "credential": "secret"
                }
            ]
        }
    }"#;

    let parsed: ServerRecieve = serde_json::from_str(payload).unwrap();
    match parsed {
        ServerRecieve::VoiceIceServers { ice_servers } => {
            assert_eq!(ice_servers.len(), 2);
            assert_eq!(
                ice_servers[0],
                IceServerConfig {
                    urls: vec!["stun:127.0.0.1:3478".to_string()],
                    username: None,
                    credential: None,
                }
            );
            assert_eq!(ice_servers[1].username.as_deref(), Some("gilvave"));
            assert_eq!(ice_servers[1].credential.as_deref(), Some("secret"));
        }
        other => panic!("unexpected variant: {other:?}"),
    }
}

#[test]
fn test_native_screen_capture_dto_roundtrip() {
    use gilvave_core::dto::{
        command::{CommandArgs, CommandResponse},
        voice::{MediaBackendCapability, NativeScreenStreamInfo},
    };

    let cap_json = serde_json::to_string(&MediaBackendCapability::NativeScreenCapture).unwrap();
    let cap: MediaBackendCapability = serde_json::from_str(&cap_json).unwrap();
    assert_eq!(cap, MediaBackendCapability::NativeScreenCapture);

    let info = NativeScreenStreamInfo {
        ws_port: 43210,
        auth_token: "deadbeef".to_string(),
        width: 1920,
        height: 1080,
        fps: 60,
        has_audio: true,
    };
    let resp = CommandResponse::VoiceNativeScreenStarted(info.clone());
    let resp_json = serde_json::to_string(&resp).unwrap();
    let decoded: CommandResponse = serde_json::from_str(&resp_json).unwrap();
    match decoded {
        CommandResponse::VoiceNativeScreenStarted(parsed) => assert_eq!(parsed, info),
        other => panic!("unexpected response: {other:?}"),
    }

    let audio_cmd = CommandArgs::VoiceSetScreenAudio { enabled: true };
    let cmd_json = audio_cmd.to_json();
    let parsed_cmd: CommandArgs = serde_json::from_value(cmd_json["command"].clone()).unwrap();
    assert!(matches!(
        parsed_cmd,
        CommandArgs::VoiceSetScreenAudio { enabled: true }
    ));
}

#[test]
fn test_camera_device_capabilities_and_clamping() {
    use gilvave_core::dto::voice::{
        CameraDeviceInfo, CameraFacing, VideoFpsPreset, VideoResolutionPreset, VideoStreamQuality,
    };

    let webcam_720 = CameraDeviceInfo {
        id: "cam-0".to_string(),
        label: "HD Webcam".to_string(),
        facing: CameraFacing::Unknown,
        max_width: Some(1280),
        max_height: Some(720),
        max_fps: Some(30),
    };
    assert!(webcam_720.supports_resolution(VideoResolutionPreset::P480));
    assert!(webcam_720.supports_resolution(VideoResolutionPreset::P720));
    assert!(!webcam_720.supports_resolution(VideoResolutionPreset::P1080));
    assert!(!webcam_720.supports_resolution(VideoResolutionPreset::P1440));
    assert!(!webcam_720.supports_fps(VideoResolutionPreset::P720, VideoFpsPreset::Fps60));
    assert_eq!(
        webcam_720.clamp_quality(VideoStreamQuality {
            resolution: VideoResolutionPreset::P1080,
            fps: VideoFpsPreset::Fps60,
            max_bitrate_bps: 4_500_000,
        }),
        VideoStreamQuality {
            resolution: VideoResolutionPreset::P720,
            fps: VideoFpsPreset::Fps30,
            max_bitrate_bps: 1_800_000,
        }
    );

    // Portrait mobile sensor 1080x1920 @ 59.94 FPS (reported as 59)
    let phone_front = CameraDeviceInfo {
        id: "1".to_string(),
        label: "Фронтальная".to_string(),
        facing: CameraFacing::Front,
        max_width: Some(1080),
        max_height: Some(1920),
        max_fps: Some(59),
    };
    assert!(phone_front.supports_resolution(VideoResolutionPreset::P1080));
    assert!(!phone_front.supports_resolution(VideoResolutionPreset::P1440));
    assert!(phone_front.supports_fps(VideoResolutionPreset::P1080, VideoFpsPreset::Fps60));
    assert!(!phone_front.supports_fps(VideoResolutionPreset::P480, VideoFpsPreset::Fps60));

    // Rear 4K sensor supports 1440p and 60 FPS
    let phone_back = CameraDeviceInfo {
        id: "0".to_string(),
        label: "Основная".to_string(),
        facing: CameraFacing::Back,
        max_width: Some(3840),
        max_height: Some(2160),
        max_fps: Some(60),
    };
    assert!(phone_back.supports_resolution(VideoResolutionPreset::P1440));
    assert_eq!(
        phone_back.available_camera_resolutions(),
        vec![
            VideoResolutionPreset::P480,
            VideoResolutionPreset::P720,
            VideoResolutionPreset::P1080,
            VideoResolutionPreset::P1440,
        ]
    );

    // Unknown hardware limits fall back to safe P480..P1080 without unlocking 1440p
    let unknown_cam = CameraDeviceInfo {
        id: "web-1".to_string(),
        label: "Camera".to_string(),
        facing: CameraFacing::Unknown,
        max_width: None,
        max_height: None,
        max_fps: None,
    };
    assert!(unknown_cam.supports_resolution(VideoResolutionPreset::P1080));
    assert!(!unknown_cam.supports_resolution(VideoResolutionPreset::P1440));
}
