//! Versioned schema migrations for the local store.
//!
//! The DDL is embedded: a store file carries its schema version in the
//! `meta` table and migrates itself when it is opened. v1 lays down the
//! normalized relational shape — sessions, messages, and parts with
//! projected filter columns plus lossless serde JSON columns.

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::{Message, Session};

use super::StoreError;

/// The schema version this build of the store reads and writes.
pub(crate) const SCHEMA_VERSION: i64 = 3;

/// The v1 DDL: normalized rows plus projected filter columns. Message and
/// part rows hang off their session and cascade away with it; the serde
/// JSON columns keep the records lossless.
const DDL_V1: &str = r#"
CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    project_id TEXT NOT NULL,
    started_at TEXT NOT NULL,
    last_activity_at TEXT NOT NULL,
    message_count INTEGER NOT NULL,
    content_hash TEXT NOT NULL,
    session_json TEXT NOT NULL
);
CREATE TABLE messages (
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    role TEXT NOT NULL,
    timestamp TEXT,
    turn_id TEXT,
    message_json TEXT NOT NULL,
    PRIMARY KEY (session_id, ordinal)
);
CREATE TABLE parts (
    session_id TEXT NOT NULL,
    message_ordinal INTEGER NOT NULL,
    part_ordinal INTEGER NOT NULL,
    kind TEXT NOT NULL,
    text TEXT,
    PRIMARY KEY (session_id, message_ordinal, part_ordinal),
    FOREIGN KEY (session_id, message_ordinal)
        REFERENCES messages(session_id, ordinal) ON DELETE CASCADE
);
CREATE INDEX idx_sessions_last_activity ON sessions(last_activity_at);
CREATE INDEX idx_sessions_agent ON sessions(agent);
CREATE INDEX idx_sessions_project ON sessions(project_id);
CREATE INDEX idx_parts_kind ON parts(kind);
CREATE VIRTUAL TABLE message_fts USING fts5(
    text,
    session_id UNINDEXED,
    message_ordinal UNINDEXED,
    part_ordinal UNINDEXED
);
"#;

/// The v2 DDL: the rowid mapping for the vector index. The vec0 table
/// itself is created lazily on the first embed (the embedder's dimension
/// fixes the table's, and a store that never embeds never needs it).
const DDL_V2: &str = r#"
CREATE TABLE message_vec_rows (
    vec_rowid INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    message_ordinal INTEGER NOT NULL,
    part_ordinal INTEGER NOT NULL
);
CREATE INDEX idx_message_vec_rows_session ON message_vec_rows(session_id);
"#;

/// Create the `meta` table (key/value settings) when it does not exist.
fn ensure_meta(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )
}

/// The stored schema version, or `None` when the store has no schema yet.
fn stored_version(conn: &Connection) -> Result<Option<i64>, StoreError> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = 'schema_version'",
        [],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(|err| StoreError::Sqlite {
        context: "read schema version".into(),
        source: err,
    })?
    .map(|text| {
        text.parse::<i64>().map_err(|_| StoreError::Sqlite {
            context: format!("schema version {text:?} is not a number"),
            source: rusqlite::Error::InvalidQuery,
        })
    })
    .transpose()
}

/// Bring the store's schema up to [`SCHEMA_VERSION`].
pub(crate) fn run(conn: &Connection) -> Result<(), StoreError> {
    ensure_meta(conn).map_err(|err| StoreError::Sqlite {
        context: "create meta table".into(),
        source: err,
    })?;
    if stored_version(conn)? == Some(SCHEMA_VERSION) {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(super::sqlite_error("begin store migration"))?;
    match stored_version(&tx)? {
        None => {
            tx.execute_batch(DDL_V1)
                .map_err(super::sqlite_error("apply schema v1"))?;
            tx.execute_batch(DDL_V2)
                .map_err(super::sqlite_error("apply schema v2"))?;
            migrate_v3(&tx)?;
        }
        Some(1) => {
            tx.execute_batch(DDL_V2)
                .map_err(super::sqlite_error("apply schema v2"))?;
            migrate_v3(&tx)?;
        }
        Some(2) => migrate_v3(&tx)?,
        Some(version) if version == SCHEMA_VERSION => {}
        Some(found) => {
            return Err(StoreError::SchemaVersion {
                found,
                expected: SCHEMA_VERSION,
            });
        }
    }
    set_version(&tx, SCHEMA_VERSION)?;
    tx.commit()
        .map_err(super::sqlite_error("commit store migration"))
}

fn migrate_v3(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "ALTER TABLE sessions ADD COLUMN history_otlp BLOB NOT NULL DEFAULT X'';
         CREATE TABLE native_otlp_logs (digest BLOB PRIMARY KEY, payload BLOB NOT NULL);",
    )
    .map_err(super::sqlite_error("add canonical OTLP storage"))?;
    let mut next = conn
        .prepare(
            "SELECT id, session_json FROM sessions WHERE id >= COALESCE(?1, '') AND id IS NOT ?1
                  ORDER BY id LIMIT 1",
        )
        .map_err(super::sqlite_error("read legacy sessions"))?;
    let mut messages = conn
        .prepare("SELECT message_json FROM messages WHERE session_id = ?1 ORDER BY ordinal")
        .map_err(super::sqlite_error("read legacy messages"))?;
    let mut previous: Option<String> = None;
    loop {
        let row: Option<(String, String)> = next
            .query_row(params![previous], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
            .map_err(super::sqlite_error("read legacy session"))?;
        let Some((id, json)) = row else { break };
        let mut session: Session = serde_json::from_str(&json).map_err(legacy_json_error)?;
        for message in messages
            .query_map(params![id], |row| row.get::<_, String>(0))
            .map_err(super::sqlite_error("read legacy messages"))?
        {
            let message = message.map_err(super::sqlite_error("read legacy message"))?;
            session
                .messages
                .push(serde_json::from_str::<Message>(&message).map_err(legacy_json_error)?);
        }
        let otlp = crate::otel::encode_history(&session)
            .map_err(|source| StoreError::History { source })?;
        conn.execute(
            "UPDATE sessions SET history_otlp = ?1 WHERE id = ?2",
            params![otlp, id],
        )
        .map_err(super::sqlite_error("write migrated history"))?;
        previous = Some(id);
    }
    drop(next);
    drop(messages);
    conn.execute_batch("ALTER TABLE sessions DROP COLUMN session_json;")
        .map_err(super::sqlite_error("remove legacy session storage"))
}

fn legacy_json_error(source: serde_json::Error) -> StoreError {
    StoreError::History {
        source: crate::otel::HistoryError::Json(source),
    }
}

fn set_version(conn: &Connection, version: i64) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![version.to_string()],
    )
    .map_err(|err| StoreError::Sqlite {
        context: "record schema version".into(),
        source: err,
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_store_gets_current_schema() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn).unwrap();
        assert_eq!(stored_version(&conn).unwrap(), Some(SCHEMA_VERSION));
    }

    #[test]
    fn failed_migration_leaves_the_legacy_database_openable() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(DDL_V1).unwrap();
        conn.execute_batch(DDL_V2).unwrap();
        ensure_meta(&conn).unwrap();
        set_version(&conn, 2).unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES ('synthetic', 'codex', '', '', '', 0, '', 'bad json')",
            [],
        )
        .unwrap();

        assert!(run(&conn).is_err());
        assert_eq!(stored_version(&conn).unwrap(), Some(2));
        conn.execute(
            "UPDATE sessions SET session_json = ?1",
            [serde_json::to_string(&Session {
                id: "synthetic".into(),
                ..Session::default()
            })
            .unwrap()],
        )
        .unwrap();
        run(&conn).unwrap();
        assert_eq!(stored_version(&conn).unwrap(), Some(SCHEMA_VERSION));
        let bytes: Vec<u8> = conn
            .query_row("SELECT history_otlp FROM sessions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(crate::otel::decode_history(&bytes).unwrap().id, "synthetic");
    }

    #[test]
    fn rerunning_migration_is_a_no_op() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn).unwrap();
        run(&conn).unwrap();
        assert_eq!(stored_version(&conn).unwrap(), Some(SCHEMA_VERSION));
    }
}
