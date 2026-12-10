# BotSpy on CloudWatch

This AWS CDK example gives multiple machines one regional OTLP endpoint,
one shared log group, and a CloudWatch dashboard. Each machine writes to
its own stream through a policy scoped to that stream. Uploading is a
separate, explicit step after an agent session. It uses standard OTLP
logs and never participates in model requests.

The stack creates no compute services or custom dashboard backend.
CloudWatch handles storage and queries. The group retains logs for
30 days. Ingestion, retention, dashboard usage, and Logs Insights scans
can incur charges. For occasional viewing, leave auto-refresh off and
select only the time range you need. See [CloudWatch pricing][pricing].

## Test and synthesize

With Node.js 22 or later and Python 3.12 or later:

```sh
npm ci
npm test
npm run synth -- -c machines=desk,laptop
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
.venv/bin/python -m unittest -v
```

Synthesis and tests need no AWS credentials. Tests inspect both machines’
streams and policies, render the dashboard JSON, and exercise the signing,
protobuf handling, and partial rejection paths with synthetic data.

## Deploy

Choose an AWS profile and region. Check the target account before
deploying. This stack uses the current AWS identity and needs no CDK
bootstrap resources.

```sh
export AWS_PROFILE=your-deployment-profile
export AWS_DEFAULT_REGION=us-east-1
aws sts get-caller-identity
npx cdk diff -c machines=desk,laptop
npx cdk deploy -c machines=desk,laptop
```

Replace the sample machine labels with stable names you are comfortable
sharing with dashboard viewers. The stack outputs a log group, an OTLP
endpoint, a dashboard name, and a writer-policy ARN for each machine.
Attach each policy to that machine’s existing IAM role or equivalent
short-lived credential setup. The stack creates no users or access keys.
Readers need their own CloudWatch dashboard and Logs Insights permissions.
Keep the log group and streams at the retention setting appropriate for
the transcript content you choose to upload. The stack retains them if
deleted, so clean up retained resources explicitly when retiring a pilot.

## Upload an export

Use a BotSpy build that includes `otlp-export` from
[PR #55][otel-pr]. On each machine, create a fresh export file and upload
it under that machine’s stream. The example uses AWS credential profiles
or the standard credential chain and signs the OTLP request with SigV4.

```sh
botspy otlp-export ./session.pb --session SESSION_ID
.venv/bin/python upload.py ./session.pb \
  --region us-east-1 --log-group /botspy/BotSpyCloudWatch \
  --machine desk --profile your-writer-profile
```

Use the same region and log group on the other machine, and use
`--machine laptop` with its own writer identity. In CloudWatch, open the
dashboard named by the stack output and check that both streams appear.
Confirm a known conversation’s history in Logs Insights. You can also
verify ingestion directly:

```sh
aws logs filter-log-events --region us-east-1 \
  --log-group-name /botspy/BotSpyCloudWatch \
  --log-stream-names desk laptop --limit 10
```

For an end-to-end smoke test, start with a synthetic session on each
machine and compare the result with the local exports. You can generate a
small OTLP test file without installing an unreleased BotSpy build:

```sh
.venv/bin/python - desk <<'PY'
import sys
from pathlib import Path
from opentelemetry.proto.collector.logs.v1.logs_service_pb2 import ExportLogsServiceRequest

machine = sys.argv[1]
batch = ExportLogsServiceRequest()
scope = batch.resource_logs.add().scope_logs.add()
scope.scope.name = "botspy.history"
record = scope.log_records.add()
record.body.string_value = "Synthetic upload from " + machine
for key, value in (
    ("gen_ai.conversation.id", "synthetic-" + machine),
    ("gen_ai.agent.name", "codex"),
):
    record.attributes.add(key=key).value.string_value = value
with Path("sample.pb").open("xb") as output:
    output.write(batch.SerializeToString())
PY
```

Run the upload command with `sample.pb`, then repeat from the second
machine with its own label. A dashboard
timestamp is the CloudWatch log timestamp, which may reflect upload
time for a historical snapshot. The original event times stay in the
archive body. The uploader records observation time only when the log
has neither an event time nor an observation time.

The helper intentionally sends one file per invocation. Use session-sized
exports to stay within AWS’s 1 MiB protobuf request limit. CloudWatch
can reject individual records because of event age or size; the helper
reports a partial rejection as an error. Keep the original export if
you need a lossless archive, and avoid automatically retrying a partially
accepted request since some records may already exist. Consult the
[OTLP endpoint limits][limits] before backfilling a large history.

[pricing]: https://aws.amazon.com/cloudwatch/pricing/
[otel-pr]: https://github.com/DataParade-io/BotSpy/pull/55
[limits]: https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/CloudWatch-OTLPEndpoint.html#CloudWatch-OTLPEndpoint-limits
