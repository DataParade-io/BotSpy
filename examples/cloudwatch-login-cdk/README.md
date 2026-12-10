# BotSpy sign-in CDK example

This example deploys the Cognito sign-in and serverless OTLP relay for an
existing BotSpy CloudWatch log group. For deployment, invitations, and
CLI usage, see the [CloudWatch setup guide](../../docs/cloudwatch.md).

## Local checks

Run these commands from this example directory.

```sh
npm ci
npm test
npm run synth -- -c domainPrefix=botspy-example -c logGroupName=/botspy/BotSpyCloudWatch
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
.venv/bin/python -m unittest -v
```
