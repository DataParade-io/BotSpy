# Upload BotSpy history to CloudWatch

BotSpy can send selected OpenTelemetry (OTLP) log exports from multiple
machines to one CloudWatch log group. Uploaders sign in to an invited BotSpy
account in a browser. Your team's AWS operator sets up the destination and
grants dashboard viewing access separately.

## Sign in and upload a session

You need a BotSpy build that includes `login` and `otlp-upload`, your
team's `botspy-cloud.json` configuration and invitation, and Python 3.10 or
newer. Sign-in requires a browser on the same machine and an available OS
credential store.

From a BotSpy checkout, install the login helper's dependencies. On macOS
or Linux, run the following commands.

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r examples/cloudwatch-login-cdk/requirements.txt
export BOTSPY_CLOUD_PYTHON="$PWD/.venv/bin/python"
```

On Windows, run the following in PowerShell.

```powershell
py -3 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r examples/cloudwatch-login-cdk/requirements.txt
$env:BOTSPY_CLOUD_PYTHON = (Resolve-Path .\.venv\Scripts\python.exe).Path
```

Save the configuration as `botspy-cloud.json` in your working directory,
then run `botspy login --config ./botspy-cloud.json` and finish signing in
in your browser. BotSpy uses the OS credential store for subsequent
uploads. If the session you want is still only in an agent's history,
[import it into your local store first](cli.md#import).

The browser flow uses the same PKCE sign-in and token renewal library as
Papyrus. [Shared CLI login library](https://github.com/DataParade-io/cli-login).

Replace `SESSION_ID` with the exact ID of a stored session and `laptop`
with a stable label for the machine. Use a new filename for each export.

```sh
botspy otlp-export ./session.pb --session SESSION_ID
botspy otlp-upload ./session.pb --machine laptop --config ./botspy-cloud.json
```

Sign-in alone sends no session history. Uploads send only the file you
choose, which can include prompts, code, tool output, and source metadata.
The upload limit is 1 MiB per request. If CloudWatch accepts only part of
a batch, BotSpy reports the number of rejected records. Check what arrived
before resending, since accepted records can be duplicated. See the
[sensitive-data inventory](sensitive-data.md#cloudwatch-uploads).

Run `botspy logout --config ./botspy-cloud.json` to remove the local
session and revoke its refresh token. CloudWatch retains uploaded records
according to the team's log-group retention settings.

## Set up a team destination

Use a BotSpy CloudWatch log group and dashboard in the same AWS account
and region as the login stack. For a new destination, deploy the
`examples/cloudwatch-cdk` stack first. The login stack adds an invite-only
Cognito user pool and a serverless upload endpoint. It writes each
authenticated user's uploads to a separate stream per machine label in
the shared log group. AWS charges depend on usage, including ingestion,
retention, and dashboard queries.

From the repository root, use Node.js 22 and an AWS CLI profile that can
deploy the stack. Replace the example profile, Cognito domain prefix, and
log-group name with your deployment values. The login stack uses no CDK
bootstrap resources.

```sh
cd examples/cloudwatch-login-cdk
npm ci
export AWS_PROFILE=your-deployment-profile
export AWS_DEFAULT_REGION=us-east-1
npx cdk diff -c domainPrefix=your-botspy-domain -c logGroupName=/botspy/BotSpyCloudWatch
npx cdk deploy -c domainPrefix=your-botspy-domain -c logGroupName=/botspy/BotSpyCloudWatch
aws cloudformation describe-stacks --stack-name BotSpyCloudLogin \
  --query "Stacks[0].Outputs[?OutputKey=='BotSpyCloudConfig'].OutputValue | [0]" \
  --output text > botspy-cloud.json
```

Create accounts in the stack's Cognito user pool and send the generated
configuration to your invited users. The config contains the connection
settings and public OAuth client ID. Teams that use a federated identity
provider can configure it separately in Cognito. For dashboard readers
without AWS console access, use CloudWatch's named-reader sharing and
scope the required Logs Insights permissions to the BotSpy log group.
[AWS dashboard sharing instructions](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/share-cloudwatch-dashboard-email-addresses.html).

Verify the deployment with a synthetic OTLP export. A POST to the upload
endpoint without a token should return HTTP 401. After signing in as an
invited test user, upload from each machine and check that both streams
appear in the shared log group. A second user using the same machine
label should get a separate stream.
