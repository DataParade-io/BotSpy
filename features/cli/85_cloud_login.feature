Feature: Use BotSpy cloud uploads without an AWS account
  BotSpy reuses the same browser login and secure token storage as Papyrus.
  The authenticated upload runs after an agent session and uses standard OTLP logs.

  Scenario: Find the browser login command
    When I run "botspy login --help"
    Then the exit code is 0
    And stdout contains "--config"

  Scenario: Find the explicit cloud upload command
    When I run "botspy otlp-upload --help"
    Then the exit code is 0
    And stdout contains "--machine"

  Scenario: End a local cloud session
    When I run "botspy logout --help"
    Then the exit code is 0
    And stdout contains "--config"
