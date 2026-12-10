Feature: Preserve agent history in standard OpenTelemetry logs
  BotSpy uses the standard OTLP wire format and a structured LogRecord body.
  A history record preserves source order and does not invent execution times.

  Scenario: Preserve an untimed transcript
    Given a synthetic Cursor history with three untimed messages in source order
    When I round-trip the history through an OTLP logs request
    Then the original history is recovered exactly
    And the log record has no fabricated event time or trace context

  Scenario: Preserve conversation lineage and partial history
    Given a synthetic Codex fork with compaction windows and partial history
    When I round-trip the history through an OTLP logs request
    Then the original history is recovered exactly
    And the log record has the standard conversation identifier

  Scenario: Preserve opaque values without changing their JSON type
    Given a synthetic history with opaque values including a large unsigned integer
    When I round-trip the history through an OTLP logs request
    Then the original history is recovered exactly

  Scenario: Rebuild an archived session view from the canonical SQLite record
    Given a synthetic Codex fork with compaction windows and partial history
    When I import the history into a local BotSpy store
    Then the stored bytes are standard OTLP and the session view is recovered exactly

  Scenario: Migrate a legacy database without reading the source transcript
    Given a version 2 store with an archived session and search index
    When I open it with the OTel-backed store
    Then the archived history is available as OTLP and remains searchable

  Scenario: Preserve native OTLP logs alongside reconstructed history
    Given a synthetic Claude Code history and a native OTLP request with matching and unmatched tool results
    When I import the native request twice and export logs from the local store
    Then the native trace context and unmatched operation survive
    And the matching tool result is identified as one execution
