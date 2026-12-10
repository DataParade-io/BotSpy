//! Lossless history snapshots in standard OTLP logs.

use crate::Session;
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::common::v1::{
    any_value::Value, AnyValue, ArrayValue, InstrumentationScope, KeyValue, KeyValueList,
};
use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs};
use prost::Message as _;
use serde_json::{Number, Value as Json};
use std::error::Error;
use std::fmt;

const HISTORY_SCOPE: &str = "botspy.history";

/// A history snapshot could not be encoded or restored.
#[derive(Debug)]
pub enum HistoryError {
    Json(serde_json::Error),
    Wire(prost::DecodeError),
    InvalidSnapshot(&'static str),
}

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(err) => write!(f, "invalid history payload: {err}"),
            Self::Wire(err) => write!(f, "invalid OTLP logs request: {err}"),
            Self::InvalidSnapshot(reason) => write!(f, "invalid history snapshot: {reason}"),
        }
    }
}

impl Error for HistoryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Json(err) => Some(err),
            Self::Wire(err) => Some(err),
            Self::InvalidSnapshot(_) => None,
        }
    }
}

/// Encode one historical session snapshot as a binary OTLP logs request.
///
/// An ordered array in the log body preserves message order. The snapshot
/// has no single event timestamp. Individual message times live in the body.
pub fn encode_history(session: &Session) -> Result<Vec<u8>, HistoryError> {
    let payload = serde_json::to_value(session).map_err(HistoryError::Json)?;
    let agent = payload
        .get("agent")
        .and_then(Json::as_str)
        .ok_or(HistoryError::InvalidSnapshot("missing agent"))?;
    let attributes = vec![
        key_value(
            "gen_ai.conversation.id",
            Value::StringValue(session.id.clone()),
        ),
        key_value("gen_ai.agent.name", Value::StringValue(agent.to_owned())),
    ];

    // AnyValue has no unsigned integer variant. A JSON string body keeps
    // opaque integers and strings distinct even outside the int64 range.
    let value = match json_to_any(&payload, 0) {
        Some(value) => value,
        None => AnyValue {
            value: Some(Value::StringValue(
                serde_json::to_string(&payload).map_err(HistoryError::Json)?,
            )),
        },
    };
    Ok(ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            scope_logs: vec![ScopeLogs {
                scope: Some(InstrumentationScope {
                    name: HISTORY_SCOPE.into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                    ..Default::default()
                }),
                log_records: vec![LogRecord {
                    attributes,
                    body: Some(value),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }],
    }
    .encode_to_vec())
}

/// Restore a session from a binary OTLP request produced by [encode_history].
pub fn decode_history(bytes: &[u8]) -> Result<Session, HistoryError> {
    let request = ExportLogsServiceRequest::decode(bytes).map_err(HistoryError::Wire)?;
    let [resource] = request.resource_logs.as_slice() else {
        return Err(HistoryError::InvalidSnapshot("expected one resource"));
    };
    let [scope] = resource.scope_logs.as_slice() else {
        return Err(HistoryError::InvalidSnapshot("expected one scope"));
    };
    if scope.scope.as_ref().map(|s| s.name.as_str()) != Some(HISTORY_SCOPE) {
        return Err(HistoryError::InvalidSnapshot("unexpected scope"));
    }
    let [record] = scope.log_records.as_slice() else {
        return Err(HistoryError::InvalidSnapshot("expected one log record"));
    };
    let body = record
        .body
        .as_ref()
        .ok_or(HistoryError::InvalidSnapshot("missing log body"))?;
    if let Some(Value::StringValue(json)) = &body.value {
        serde_json::from_str(json).map_err(HistoryError::Json)
    } else {
        serde_json::from_value(any_to_json(body)?).map_err(HistoryError::Json)
    }
}

fn key_value(key: impl Into<String>, value: Value) -> KeyValue {
    KeyValue {
        key: key.into(),
        value: Some(AnyValue { value: Some(value) }),
        ..Default::default()
    }
}

fn json_to_any(json: &Json, depth: usize) -> Option<AnyValue> {
    // Keep deeply nested source objects below protobuf decoder recursion limits.
    if depth > 20 {
        return None;
    }
    let value = match json {
        Json::Null => return Some(AnyValue { value: None }),
        Json::Bool(value) => Value::BoolValue(*value),
        Json::Number(value) if value.is_f64() => Value::DoubleValue(value.as_f64()?),
        Json::Number(value) => Value::IntValue(value.as_i64()?),
        Json::String(value) => Value::StringValue(value.clone()),
        Json::Array(values) => Value::ArrayValue(ArrayValue {
            values: values
                .iter()
                .map(|value| json_to_any(value, depth + 1))
                .collect::<Option<_>>()?,
        }),
        Json::Object(values) => Value::KvlistValue(KeyValueList {
            values: values
                .iter()
                .map(|(key, value)| {
                    Some(KeyValue {
                        key: key.clone(),
                        value: Some(json_to_any(value, depth + 1)?),
                        ..Default::default()
                    })
                })
                .collect::<Option<_>>()?,
        }),
    };
    Some(AnyValue { value: Some(value) })
}

fn any_to_json(any: &AnyValue) -> Result<Json, HistoryError> {
    Ok(match &any.value {
        None => Json::Null,
        Some(Value::BoolValue(value)) => Json::Bool(*value),
        Some(Value::IntValue(value)) => Json::Number((*value).into()),
        Some(Value::DoubleValue(value)) => Json::Number(
            Number::from_f64(*value).ok_or(HistoryError::InvalidSnapshot("non-finite number"))?,
        ),
        Some(Value::StringValue(value)) => Json::String(value.clone()),
        Some(Value::ArrayValue(array)) => Json::Array(
            array
                .values
                .iter()
                .map(any_to_json)
                .collect::<Result<_, _>>()?,
        ),
        Some(Value::KvlistValue(list)) => {
            let mut object = serde_json::Map::new();
            for entry in &list.values {
                let value = match &entry.value {
                    Some(value) => any_to_json(value)?,
                    None => Json::Null,
                };
                if object.insert(entry.key.clone(), value).is_some() {
                    return Err(HistoryError::InvalidSnapshot("duplicate map key"));
                }
            }
            Json::Object(object)
        }
        Some(_) => return Err(HistoryError::InvalidSnapshot("unsupported body value")),
    })
}

pub(crate) fn decode_logs(bytes: &[u8]) -> Result<ExportLogsServiceRequest, HistoryError> {
    ExportLogsServiceRequest::decode(bytes).map_err(HistoryError::Wire)
}

pub(crate) fn string_attribute<'a>(attributes: &'a [KeyValue], key: &str) -> Option<&'a str> {
    let mut matches = attributes.iter().filter(|field| field.key == key);
    let field = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    match &field.value.as_ref()?.value {
        Some(Value::StringValue(value)) if !value.is_empty() => Some(value),
        _ => None,
    }
}
