use botspy::{
    otel, Agent, CompactionWindow, ForkPoint, Message, Part, PartialHistory, PartialReason,
    Provenance, Session,
};
use cucumber::{given, then, when};
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use prost::Message as _;

use super::BotSpyWorld;

#[given("a synthetic Cursor history with three untimed messages in source order")]
fn untimed(world: &mut BotSpyWorld) {
    world.otel_source = Some(Session {
        id: "synthetic-untimed".into(),
        agent: Agent::Cursor,
        messages: ["m3", "m1", "m2"]
            .into_iter()
            .map(|id| Message {
                id: Some(id.into()),
                ..Message::default()
            })
            .collect(),
        ..Session::default()
    });
}

#[given("a synthetic Codex fork with compaction windows and partial history")]
fn forked(world: &mut BotSpyWorld) {
    world.otel_source = Some(Session {
        id: "synthetic-fork".into(),
        agent: Agent::Codex,
        parent_id: Some("synthetic-parent".into()),
        fork: Some(ForkPoint { ordinal: 511 }),
        compaction_windows: [
            ("window-1".into(), CompactionWindow::default()),
            (
                "window-2".into(),
                CompactionWindow {
                    previous_window: Some("window-1".into()),
                    retained_context: Some("synthetic summary".into()),
                },
            ),
        ]
        .into(),
        partial: Some(PartialHistory {
            reason: PartialReason::CloudCache,
            detail: Some("synthetic cached prefix".into()),
        }),
        messages: vec![Message {
            provenance: Some(Provenance {
                source_file: "fixture.jsonl".into(),
                line: Some(42),
                ordinal: Some(511),
                ..Provenance::default()
            }),
            ..Message::default()
        }],
        ..Session::default()
    });
}

#[given("a synthetic history with opaque values including a large unsigned integer")]
fn opaque(world: &mut BotSpyWorld) {
    world.otel_source = Some(Session {
        id: "synthetic-opaque".into(),
        messages: vec![Message {
            parts: vec![Part::Extra(serde_json::json!({
                "kind": "native_opaque",
                "values": [u64::MAX, u64::MAX.to_string(), null, true, -42, 0.5]
            }))],
            ..Message::default()
        }],
        ..Session::default()
    });
}

#[when("I round-trip the history through an OTLP logs request")]
fn encode(world: &mut BotSpyWorld) {
    world.otel_wire = otel::encode_history(world.otel_source.as_ref().unwrap()).unwrap();
}

#[then("the original history is recovered exactly")]
fn exact(world: &mut BotSpyWorld) {
    assert_eq!(
        &otel::decode_history(&world.otel_wire).unwrap(),
        world.otel_source.as_ref().unwrap()
    );
}

#[then("the log record has no fabricated event time or trace context")]
fn unknown_time(world: &mut BotSpyWorld) {
    let request = ExportLogsServiceRequest::decode(world.otel_wire.as_slice()).unwrap();
    let record = &request.resource_logs[0].scope_logs[0].log_records[0];
    assert_eq!(record.time_unix_nano, 0);
    assert_eq!(record.observed_time_unix_nano, 0);
    assert!(record.trace_id.is_empty());
    assert!(record.span_id.is_empty());
}

#[then("the log record has the standard conversation identifier")]
fn identity(world: &mut BotSpyWorld) {
    use opentelemetry_proto::tonic::common::v1::any_value::Value::StringValue;

    let request = ExportLogsServiceRequest::decode(world.otel_wire.as_slice()).unwrap();
    let record = &request.resource_logs[0].scope_logs[0].log_records[0];
    let conversation = record
        .attributes
        .iter()
        .find(|attribute| attribute.key == "gen_ai.conversation.id")
        .unwrap();
    assert_eq!(
        conversation.value.as_ref().unwrap().value,
        Some(StringValue("synthetic-fork".into()))
    );
}

#[when("I import the history into a local BotSpy store")]
fn import(world: &mut BotSpyWorld) {
    use std::sync::Arc;

    let session = world.otel_source.clone().unwrap();
    let adapter = Arc::new(botspy::FixtureAdapter::new(session.agent));
    adapter.add_session(session);
    let dir = tempfile::tempdir().unwrap();
    let store = botspy::Store::open(dir.path().join("store.db")).unwrap();
    store.ingest(&[adapter]).unwrap();
    world.otel_store = Some((dir, store));
}

#[then("the stored bytes are standard OTLP and the session view is recovered exactly")]
fn verify_store(world: &mut BotSpyWorld) {
    let (_, store) = world.otel_store.as_ref().unwrap();
    let expected = world.otel_source.as_ref().unwrap();
    let bytes = store.export_history(&expected.id).unwrap();
    assert!(ExportLogsServiceRequest::decode(bytes.as_slice()).is_ok());
    assert_eq!(otel::decode_history(&bytes).unwrap(), *expected);
    assert_eq!(store.open_session(&expected.id).unwrap(), *expected);
}

#[given("a version 2 store with an archived session and search index")]
fn legacy(world: &mut BotSpyWorld) {
    let dir = tempfile::tempdir().unwrap();
    let db = rusqlite::Connection::open(dir.path().join("store.db")).unwrap();
    db.execute_batch(include_str!("../fixtures/legacy-store-v2.sql"))
        .unwrap();
    let mut header = Session {
        id: "synthetic-legacy".into(),
        agent: Agent::Codex,
        ..Session::default()
    };
    let message = Message {
        parts: vec![Part::Known(botspy::KnownPart::Text {
            text: "syntheticmigrationterm".into(),
            extra: None,
        })],
        provenance: Some(Provenance {
            source_file: "missing-fixture.jsonl".into(),
            line: Some(7),
            ..Provenance::default()
        }),
        ..Message::default()
    };
    db.execute(
        "INSERT INTO sessions VALUES (?1, 'codex', '', '', '', 1, 'synthetic', ?2)",
        rusqlite::params![header.id, serde_json::to_string(&header).unwrap()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO messages VALUES (?1, 0, 'user', NULL, NULL, ?2)",
        rusqlite::params![header.id, serde_json::to_string(&message).unwrap()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO parts VALUES (?1, 0, 0, 'text', 'syntheticmigrationterm')",
        [&header.id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO message_fts VALUES ('syntheticmigrationterm', ?1, 0, 0)",
        [&header.id],
    )
    .unwrap();
    header.messages.push(message);
    world.otel_source = Some(header);
    world.otel_legacy_dir = Some(dir);
}

#[when("I open it with the OTel-backed store")]
fn open_legacy(world: &mut BotSpyWorld) {
    let dir = world.otel_legacy_dir.take().unwrap();
    let store = botspy::Store::open(dir.path().join("store.db")).unwrap();
    world.otel_store = Some((dir, store));
}

#[then("the archived history is available as OTLP and remains searchable")]
fn migrated(world: &mut BotSpyWorld) {
    verify_store(world);
    let (_, store) = world.otel_store.as_ref().unwrap();
    assert_eq!(store.query().search("syntheticmigrationterm").len(), 1);
    let (dir, store) = world.otel_store.as_ref().unwrap();
    let db = rusqlite::Connection::open(dir.path().join("store.db")).unwrap();
    db.execute("DELETE FROM message_fts", []).unwrap();
    assert!(store.query().search("syntheticmigrationterm").is_empty());
    store.rebuild_history_indexes().unwrap();
    assert_eq!(store.query().search("syntheticmigrationterm").len(), 1);
}

#[given("a synthetic Claude Code history and a native OTLP request with matching and unmatched tool results")]
fn native(world: &mut BotSpyWorld) {
    use opentelemetry_proto::tonic::{
        common::v1::{any_value::Value, AnyValue, InstrumentationScope, KeyValue},
        logs::v1::{LogRecord, ResourceLogs, ScopeLogs},
        resource::v1::Resource,
    };

    world.otel_source = Some(Session {
        id: "synthetic-native".into(),
        agent: Agent::ClaudeCode,
        messages: vec![Message {
            parts: vec![Part::Known(botspy::KnownPart::ToolResult {
                call_id: "synthetic-match".into(),
                text: Some("result".into()),
                status: None,
                extra: None,
            })],
            ..Message::default()
        }],
        ..Session::default()
    });
    import(world);
    let kv = |key: &str, value: &str| KeyValue {
        key: key.into(),
        value: Some(AnyValue {
            value: Some(Value::StringValue(value.into())),
        }),
        ..KeyValue::default()
    };
    world.otel_wire = ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            resource: Some(Resource {
                attributes: vec![kv("service.name", "claude-code")],
                ..Resource::default()
            }),
            scope_logs: vec![ScopeLogs {
                scope: Some(InstrumentationScope {
                    name: "com.anthropic.claude_code".into(),
                    ..InstrumentationScope::default()
                }),
                log_records: ["synthetic-match", "synthetic-unmatched"]
                    .into_iter()
                    .map(|id| LogRecord {
                        trace_id: vec![1; 16],
                        span_id: vec![2; 8],
                        event_name: "claude_code.tool_result".into(),
                        attributes: vec![
                            kv("session.id", "synthetic-native"),
                            kv("tool_use_id", id),
                        ],
                        ..LogRecord::default()
                    })
                    .collect(),
                ..ScopeLogs::default()
            }],
            ..ResourceLogs::default()
        }],
    }
    .encode_to_vec();
}

#[when("I import the native request twice and export logs from the local store")]
fn import_native(world: &mut BotSpyWorld) {
    let (_, store) = world.otel_store.as_ref().unwrap();
    let report = store.import_otlp_logs(&world.otel_wire).unwrap();
    assert!(report.added);
    assert!(!store.import_otlp_logs(&world.otel_wire).unwrap().added);
    world.otel_native_matches = report.matched_tool_results;
}

#[then("the native trace context and unmatched operation survive")]
fn verify_native(world: &mut BotSpyWorld) {
    let (_, store) = world.otel_store.as_ref().unwrap();
    let exported = store.export_otlp_logs().unwrap();
    let combined = ExportLogsServiceRequest::decode(exported.as_slice()).unwrap();
    let original = ExportLogsServiceRequest::decode(world.otel_wire.as_slice()).unwrap();
    assert_eq!(combined.resource_logs.len(), 2);
    assert!(combined.resource_logs.contains(&original.resource_logs[0]));
    assert!(exported.ends_with(&world.otel_wire));
}

#[then("the matching tool result is identified as one execution")]
fn match_native(world: &mut BotSpyWorld) {
    assert_eq!(world.otel_native_matches, 1);
}
