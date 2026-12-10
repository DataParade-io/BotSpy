# BotSpy sign-in for CloudWatch uploads

People sign in through a browser with `botspy login`, then explicitly
upload a binary OTLP log export. This uses the same
[cli-login library](https://github.com/DataParade-io/cli-login) as Papyrus
for PKCE, token renewal, secure storage, and revocation. Browsers talk to
the deployment's invite-only Cognito user pool. End users need no AWS
CLI, IAM credentials, or CloudWatch write access.

The AWS operator deploys an HTTP API and Lambda relay. API Gateway
authenticates the access token. The relay maps its verified subject and
the provided machine label to a CloudWatch stream and writes using its
own scoped AWS permissions. A stream name supplied by a customer is
never used as the destination. The existing CloudWatch dashboard can
query the group without any changes. This is one team deployment per
stack and log group. Uploaders do not gain CloudWatch read permissions.

## Local checks

```sh
npm ci
npm test
npm run synth -- -c domainPrefix=botspy-example -c logGroupName=/botspy/BotSpyCloudWatch
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
.venv/bin/python -m unittest -v
```

## AWS operator setup

Use an existing BotSpy CloudWatch log group in the deployment account and
region. For a new account, deploy the CloudWatch CDK example first.
Choose a unique Cognito domain prefix and review the resources before
deploying. This stack has no CDK bootstrap requirement.

```sh
export AWS_PROFILE=your-deployment-profile
export AWS_DEFAULT_REGION=us-east-1
npx cdk diff -c domainPrefix=your-botspy-domain -c logGroupName=/botspy/BotSpyCloudWatch
npx cdk deploy -c domainPrefix=your-botspy-domain -c logGroupName=/botspy/BotSpyCloudWatch
aws cloudformation describe-stacks --stack-name BotSpyCloudLogin \
  --query "Stacks[0].Outputs[?OutputKey=='BotSpyCloudConfig'].OutputValue | [0]" \
  --output text > botspy-cloud.json
```

Distribute only the public JSON config to people you invite. Create
accounts in the stack's Cognito pool through your normal invitation
process. The sample uses Cognito managed browser sign-in. An operator
can configure a federated identity provider separately when the team
needs it. Grant dashboard access separately from upload permissions.
For approved readers without AWS console access, CloudWatch supports
[sharing a dashboard with named readers](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/share-cloudwatch-dashboard-email-addresses.html).
Scope the resulting Logs Insights permissions to the BotSpy log group.
That sharing process uses separate viewer authentication.

## Sign in and upload

On the user's machine, install the dependencies into a virtual
environment and make its interpreter available to BotSpy. Use a build
with the `login`, `logout`, and `otlp-upload` commands.

```sh
export BOTSPY_CLOUD_PYTHON="$PWD/.venv/bin/python"
botspy login --config ./botspy-cloud.json
botspy otlp-export ./session.pb --session SESSION_ID
botspy otlp-upload ./session.pb --machine laptop --config ./botspy-cloud.json
botspy logout --config ./botspy-cloud.json
```

On Windows set `BOTSPY_CLOUD_PYTHON` to the virtual environment's
`Scripts/python.exe`. If no secure credential store is available,
sign-in fails with the shared library's recovery guidance. The current
command needs a browser on the same machine as the CLI.

To verify the deployment, use only synthetic sessions at first. A POST
without a token should return HTTP 401. After browser sign-in, send an
OTLP test archive and verify the dashboard lists it under an
`app-…-laptop` stream. A second invited user with the same machine label
gets a separate stream. A successful upload does not change the local
export file. Requests are limited to one 1 MiB protobuf batch, and
CloudWatch partial rejection is reported without retrying the whole
batch. The app and CloudWatch charges depend on usage; there is no
always-on upload service to operate.
