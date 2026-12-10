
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


CREATE TABLE message_vec_rows (
    vec_rowid INTEGER PRIMARY KEY,
    session_id TEXT NOT NULL,
    message_ordinal INTEGER NOT NULL,
    part_ordinal INTEGER NOT NULL
);
CREATE INDEX idx_message_vec_rows_session ON message_vec_rows(session_id);

CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO meta VALUES ('schema_version', '2');
