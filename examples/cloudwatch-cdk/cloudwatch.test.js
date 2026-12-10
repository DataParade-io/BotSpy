const assert = require('node:assert/strict');
const { test } = require('node:test');
const { App } = require('aws-cdk-lib');
const { Template } = require('aws-cdk-lib/assertions');
const { CloudWatchStack } = require('./cloudwatch-stack.js');

function synth(props = {}) {
  return Template.fromStack(new CloudWatchStack(new App(), 'Pilot', {
    env: { account: '111122223333', region: 'us-east-1' },
    ...props,
  })).toJSON();
}

test('two machines share one group and each writer can only put to its own stream', () => {
  const { Resources, Outputs } = synth({ machines: ['desk', 'laptop'] });
  const byType = (type) => Object.entries(Resources).filter(([, r]) => r.Type === type);
  const [[group]] = byType('AWS::Logs::LogGroup');
  const streams = byType('AWS::Logs::LogStream');
  const policies = byType('AWS::IAM::ManagedPolicy');
  assert.equal(streams.length, 2);
  assert.equal(policies.length, 2);
  for (const [, stream] of streams) {
    assert.deepEqual(stream.Properties.LogGroupName, { Ref: group });
    const arn = `:log-stream:${stream.Properties.LogStreamName}`;
    const matches = policies.flatMap(([, policy]) => policy.Properties.PolicyDocument.Statement)
      .filter((s) => JSON.stringify(s.Resource).includes(arn));
    assert.equal(matches.length, 1);
    assert.equal(matches[0].Action, 'logs:PutLogEvents');
    assert.equal(matches[0].Effect, 'Allow');
    assert.doesNotMatch(JSON.stringify(matches[0].Resource), /\*/);
  }
  assert.match(JSON.stringify(Outputs.OtlpEndpoint), /\/v1\/logs/);
  const dashboard = byType('AWS::CloudWatch::Dashboard')[0][1].Properties.DashboardBody;
  const resolved = dashboard['Fn::Join'][1].map((part) => {
    if (typeof part === 'string') return part;
    assert.deepEqual(part, { Ref: group });
    return '/botspy/Pilot';
  }).join('');
  const widgets = JSON.parse(resolved).widgets;
  assert.equal(widgets.length, 3);
  for (const { type, properties } of widgets) {
    assert.equal(type, 'log');
    assert.match(properties.query, /^SOURCE '\/botspy\/Pilot' \| /);
  }
  assert.match(resolved, /@logStream/);
  assert.match(resolved, /gen_ai/);
});

test('finite retention and no application compute by default', () => {
  const resources = Object.values(synth().Resources);
  const group = resources.find((resource) => resource.Type === 'AWS::Logs::LogGroup');
  assert.equal(group.Properties.RetentionInDays, 30);
  assert.equal(group.DeletionPolicy, 'Retain');
  assert.deepEqual(new Set(resources.map((r) => r.Type)), new Set([
    'AWS::Logs::LogGroup', 'AWS::Logs::LogStream', 'AWS::IAM::ManagedPolicy',
    'AWS::CloudWatch::Dashboard',
  ]));
});

test('reject duplicate and unsafe stream names', () => {
  for (const machines of [[], ['desk', 'desk'], ['desk:laptop'], ['']]) {
    assert.throws(() => synth({ machines }), /machine/i);
  }
});
