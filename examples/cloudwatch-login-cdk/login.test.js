const assert = require('node:assert/strict');
const { test } = require('node:test');
const { App } = require('aws-cdk-lib');
const { Template } = require('aws-cdk-lib/assertions');
const { LoginStack } = require('./login-stack.js');

const template = Template.fromStack(new LoginStack(new App(), 'Pilot', {
  domainPrefix: 'synthetic-example', logGroupName: '/botspy/Pilot',
  env: { account: '111122223333', region: 'us-east-1' },
}));

test('the only upload route requires a scoped Cognito access token', () => {
  template.resourceCountIs('AWS::ApiGatewayV2::Route', 1);
  template.hasResourceProperties('AWS::ApiGatewayV2::Route', {
    RouteKey: 'POST /v1/logs', AuthorizationType: 'JWT', AuthorizationScopes: ['openid'],
    AuthorizerId: { Ref: 'AccessTokens' },
  });
  template.hasResourceProperties('AWS::ApiGatewayV2::Authorizer', {
    Name: 'BotSpyAccessTokens',
    AuthorizerType: 'JWT', IdentitySource: ['$request.header.Authorization'],
    JwtConfiguration: { Audience: [{ Ref: 'CliClient' }] },
  });
});

test('the invite-only pool uses a public code client', () => {
  template.hasResourceProperties('AWS::Cognito::UserPool', {
    AdminCreateUserConfig: { AllowAdminCreateUserOnly: true },
  });
  template.hasResourceProperties('AWS::Cognito::UserPoolClient', {
    GenerateSecret: false, AllowedOAuthFlows: ['code'], EnableTokenRevocation: true,
    CallbackURLs: ['http://127.0.0.1:8765/botspy/callback'],
  });
});

test('the relay can write only its stream namespace in the selected group', () => {
  const resources = Object.values(template.toJSON().Resources);
  const policy = resources.find((resource) => resource.Type === 'AWS::IAM::Policy');
  const statements = policy.Properties.PolicyDocument.Statement;
  assert.equal(statements.length, 2);
  const upload = statements.find((statement) => JSON.stringify(statement.Resource).includes('app-*'));
  assert.deepEqual(upload.Action, ['logs:CreateLogStream', 'logs:PutLogEvents']);
  assert.match(JSON.stringify(upload.Resource), /log-group:\/botspy\/Pilot:log-stream:app-\*/);
  assert.ok(statements.every((statement) => statement.Resource !== '*'));
  const role = resources.find((resource) => resource.Type === 'AWS::IAM::Role');
  assert.equal(role.Properties.ManagedPolicyArns, undefined);
  assert.equal(resources.some((resource) => resource.Type === 'AWS::IAM::AccessKey'), false);
});
