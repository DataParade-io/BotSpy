//! Native OTLP logs and reconciliation with imported history.

use super::{sqlite_error, Store, StoreError};
use crate::{otel, Agent, KnownPart, Part};
use opentelemetry_proto::tonic::logs::v1::LogRecord;
use rusqlite::{params, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Counts for one imported request. Matching records stay available for export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeLogReport {
    pub added: bool,
    pub records: usize,
    pub matched_tool_results: usize,
}

impl Store {
    /// Import a binary OTLP ExportLogsServiceRequest without rewriting it.
    ///
    /// Byte-identical retries are idempotent. Distinct requests are preserved
    /// even when they may refer to the same activity.
    pub fn import_otlp_logs(&self, bytes: &[u8]) -> Result<NativeLogReport, StoreError> {
        let request = otel::decode_logs(bytes).map_err(|source| StoreError::History { source })?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(sqlite_error("begin OTLP import"))?;
        let mut records = 0;
        let mut matched_tool_results = 0;
        let mut sessions = BTreeMap::new();
        for resource in request.resource_logs {
            let service = resource
                .resource
                .as_ref()
                .and_then(|resource| otel::string_attribute(&resource.attributes, "service.name"));
            let claude = matches!(service, Some("claude-code" | "claude-code-desktop"));
            for scope in resource.scope_logs {
                for record in scope.log_records {
                    records += 1;
                    if claude && matches_claude_tool_result(self, &record, &mut sessions)? {
                        matched_tool_results += 1;
                    }
                }
            }
        }
        if records == 0 {
            return Err(StoreError::History {
                source: otel::HistoryError::InvalidSnapshot("OTLP request has no log records"),
            });
        }
        let digest = Sha256::digest(bytes);
        let added = tx
            .execute(
                "INSERT INTO native_otlp_logs (digest, payload) VALUES (?1, ?2)
                 ON CONFLICT(digest) DO NOTHING",
                params![&digest[..], bytes],
            )
            .map_err(sqlite_error("store native OTLP logs"))?
            > 0;
        tx.commit().map_err(sqlite_error("commit OTLP import"))?;
        Ok(NativeLogReport {
            added,
            records,
            matched_tool_results,
        })
    }

    /// Export native and reconstructed logs as one binary OTLP request.
    pub fn export_otlp_logs(&self) -> Result<Vec<u8>, StoreError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT history_otlp AS payload FROM sessions
                 UNION ALL SELECT payload FROM native_otlp_logs",
            )
            .map_err(sqlite_error("prepare OTLP export"))?;
        let rows = statement
            .query_map([], |row| row.get::<_, Vec<u8>>(0))
            .map_err(sqlite_error("read OTLP export"))?;
        let mut output = Vec::new();
        for row in rows {
            // Concatenating protobuf messages merges their fields. For the
            // repeated resource_logs field this keeps all original groups,
            // including native fields unknown to the current protobuf crate.
            output.extend(row.map_err(sqlite_error("read OTLP request"))?);
        }
        Ok(output)
    }
}

fn matches_claude_tool_result(
    store: &Store,
    record: &LogRecord,
    sessions: &mut BTreeMap<String, Option<crate::Session>>,
) -> Result<bool, StoreError> {
    let legacy = otel::string_attribute(&record.attributes, "event.name");
    if record.event_name != "claude_code.tool_result"
        && !(record.event_name.is_empty() && legacy == Some("tool_result"))
    {
        return Ok(false);
    }
    let Some(session_id) = otel::string_attribute(&record.attributes, "session.id") else {
        return Ok(false);
    };
    let Some(tool_id) = otel::string_attribute(&record.attributes, "tool_use_id") else {
        return Ok(false);
    };
    let session = match sessions.entry(session_id.to_owned()) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => {
            let session = match store.open_session(session_id) {
                Ok(session) => Some(session),
                Err(StoreError::UnknownSession { .. }) => None,
                Err(err) => return Err(err),
            };
            entry.insert(session)
        }
    };
    Ok(session.as_ref().is_some_and(|session| {
        session.agent == Agent::ClaudeCode
            && session
                .messages
                .iter()
                .flat_map(|message| &message.parts)
                .any(|part| {
                    matches!(
                        part,
                        Part::Known(KnownPart::ToolResult { call_id, .. }) if call_id == tool_id
                    )
                })
    }))
}
