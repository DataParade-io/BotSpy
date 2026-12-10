# OpenTelemetry history mapping

BotSpy stores authoritative history records as standard OTLP logs.
The preservation baseline is the current public Session and Message models,
including data they retain without understanding. The historical snapshot
is a LogRecord body. Its message array preserves order independent of log
batch order and timestamps. The body uses AnyValue maps and arrays with the
existing field names. These payload properties describe the archived history
and have BotSpy semantics. There are no new OTLP fields or wire types.

References:

- [OTel logs data model](https://opentelemetry.io/docs/specs/otel/logs/data-model/)
- [OTLP AnyValue mapping](https://opentelemetry.io/docs/specs/otel/common/attribute-type-mapping/)
- [Pinned GenAI semantic conventions](https://github.com/open-telemetry/semantic-conventions-genai/tree/e008af4f263f83aff3d15526f74f42ae5484991c)
- [General log attributes](https://opentelemetry.io/docs/specs/semconv/registry/attributes/log/)
- [Collector filelog attributes](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/receiver/filelogreceiver#configuration)

| Source facts | Historical snapshot | Standard operation-level representation when supported by the evidence |
|---|---|---|
| Conversation ID and agent | Body preserves the original IDs and agent kind. The log carries the existing conversation ID and agent name attributes. | GenAI conversation ID, agent name and agent version |
| Project, start and last activity, session metadata, file modification | Body preserves the source fields, including for a session with zero messages. | VCS attributes, process working directory, service or agent version, and file.modified apply where their definitions match. |
| Session graph, fork point, peers, battle, partial-history reason | Body preserves the exact identifiers, ordinal and state. | A span parent or link describes an execution relationship when supported. It does not specify inherited history or import completeness. |
| Compaction boundaries, prior windows, retained context, residual tokens | Body preserves the ordered boundaries and window map. | Use the GenAI compaction part for actual model content and the compacted indicator for an operation that used compacted context. |
| Message IDs, roles, origin, author, recipient and parts | Body keeps each message and ordered parts, including the original role refinement and every known and opaque payload. | Use GenAI message shapes for actual model inputs or outputs. A UI transcript is not evidence for an entire inference payload or a list of alternative model responses. |
| Message times and provenance | Body keeps the exact time when present and preserves file, line, database row, native ID, type, parent and ordinal. | Use the log timestamp for an individual event when supported. Log file path and Collector record number apply to matching file records. A database row ID is not a file record number. |
| Turn ID, parent, positions, state, errors and timing | Body keeps turn and step values, including partial timing and exact abort reasons. | Use span timing and error conventions for observed operations. Inference time to first chunk is distinct from turn-level time to first token. |
| Usage, requested or returned model, cost and limits | Body keeps usage at its original scope, reported costs and per-model breakdown, quota state and other totals. | GenAI model and input, output, cache and reasoning token fields apply once scope and count definitions match. A session total is not an inference sample. |
| Tool and attachment details | Body retains status, raw and parsed arguments, result associations, inline data, paths and opaque blob references. | Match actual operation fields or GenAI content parts where applicable. A local blob reference is not a provider file ID. |

Signed integers, floating point values, strings, booleans, arrays, maps and
null map to their corresponding AnyValue forms. For a payload with an integer
above the signed 64-bit limit, a standard string body carries the JSON
snapshot. Encoding only the integer as a decimal string would lose the
distinction between that integer and an opaque string of the same value.
Deeply nested bodies also use this representation to stay within
protobuf decoder nesting limits.

The executable history scenarios cover exact reconstruction, missing times
and numeric fidelity. A native OTLP consumer can decode these logs without
a BotSpy protocol extension. Recovering BotSpy-specific archive facts from
the payload still requires knowing their meaning.

## Native logs

Native binary OTLP log requests enter the same SQLite database and are
exported with the archived histories. The original request bytes remain
available and byte-identical retries are idempotent. The initial overlap
check uses the documented Claude Code service name, session ID and tool
call ID. Both observations remain available so a downstream consumer can
inspect their provenance. The lookup applies to stored transcripts at
the time of import and reports matches without merging token accounting.
[Claude Code event correlation](https://code.claude.com/docs/en/monitoring-usage#event-correlation-attributes)
