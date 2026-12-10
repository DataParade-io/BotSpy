const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { ArnFormat, CfnOutput, Duration, RemovalPolicy, Stack } = require('aws-cdk-lib');
const { CfnApi, CfnAuthorizer, CfnIntegration, CfnRoute, CfnStage } =
  require('aws-cdk-lib/aws-apigatewayv2');
const { CfnUserPool, CfnUserPoolClient, CfnUserPoolDomain } = require('aws-cdk-lib/aws-cognito');
const { PolicyStatement, Role, ServicePrincipal } = require('aws-cdk-lib/aws-iam');
const { Code, Function: LambdaFunction, Runtime } = require('aws-cdk-lib/aws-lambda');
const { LogGroup, RetentionDays } = require('aws-cdk-lib/aws-logs');

const callback = 'http://127.0.0.1:8765/botspy/callback';
const path = '/v1/logs';

class LoginStack extends Stack {
  constructor(scope, id, { domainPrefix, logGroupName, ...props } = {}) {
    super(scope, id, props);
    if (!domainPrefix || !/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(domainPrefix)) {
      throw new Error('Set domainPrefix to an available Cognito domain label.');
    }
    if (!logGroupName || !/^\/botspy\/[A-Za-z0-9_-]{1,100}$/.test(logGroupName)) {
      throw new Error('Set logGroupName to the existing /botspy/… log group.');
    }
    const pool = new CfnUserPool(this, 'Users', {
      userPoolName: this.stackName,
      adminCreateUserConfig: { allowAdminCreateUserOnly: true },
      usernameAttributes: ['email'],
      autoVerifiedAttributes: ['email'],
    });
    pool.applyRemovalPolicy(RemovalPolicy.RETAIN_ON_UPDATE_OR_DELETE);
    const appClient = new CfnUserPoolClient(this, 'CliClient', {
      userPoolId: pool.ref,
      generateSecret: false,
      allowedOAuthFlowsUserPoolClient: true,
      allowedOAuthFlows: ['code'],
      allowedOAuthScopes: ['openid', 'email', 'profile'],
      supportedIdentityProviders: ['COGNITO'],
      callbackUrLs: [callback],
      enableTokenRevocation: true,
      preventUserExistenceErrors: 'ENABLED',
    });
    new CfnUserPoolDomain(this, 'LoginDomain', { userPoolId: pool.ref, domain: domainPrefix });
    const issuer = `https://cognito-idp.${this.region}.${this.urlSuffix}/${pool.ref}`;

    const api = new CfnApi(this, 'UploadApi', { name: this.stackName, protocolType: 'HTTP' });
    const authorizer = new CfnAuthorizer(this, 'AccessTokens', {
      apiId: api.ref,
      name: 'BotSpyAccessTokens',
      authorizerType: 'JWT',
      identitySource: ['$request.header.Authorization'],
      jwtConfiguration: { issuer, audience: [appClient.ref] },
    });
    const diagnostics = new LogGroup(this, 'RelayDiagnostics', {
      retention: RetentionDays.ONE_WEEK,
      removalPolicy: RemovalPolicy.RETAIN_ON_UPDATE_OR_DELETE,
    });
    const role = new Role(this, 'RelayRole', {
      assumedBy: new ServicePrincipal('lambda.amazonaws.com'),
    });
    diagnostics.grantWrite(role);
    const relay = new LambdaFunction(this, 'Relay', {
      runtime: Runtime.PYTHON_3_12,
      handler: 'index.handler',
      code: Code.fromInline(readFileSync(join(__dirname, 'relay.py'), 'utf8')),
      timeout: Duration.seconds(15),
      logGroup: diagnostics,
      role,
      environment: { BOTSPY_LOG_GROUP: logGroupName, BOTSPY_AWS_SUFFIX: this.urlSuffix },
    });
    relay.addToRolePolicy(new PolicyStatement({
      actions: ['logs:CreateLogStream', 'logs:PutLogEvents'],
      resources: [this.formatArn({
        service: 'logs', resource: 'log-group', arnFormat: ArnFormat.COLON_RESOURCE_NAME,
        resourceName: `${logGroupName}:log-stream:app-*`,
      })],
    }));
    const integration = new CfnIntegration(this, 'RelayIntegration', {
      apiId: api.ref, integrationType: 'AWS_PROXY', integrationUri: relay.functionArn,
      payloadFormatVersion: '2.0',
    });
    const route = new CfnRoute(this, 'Upload', {
      apiId: api.ref, routeKey: `POST ${path}`, authorizationType: 'JWT',
      authorizerId: authorizer.ref, authorizationScopes: ['openid'],
      target: `integrations/${integration.ref}`,
    });
    const stage = new CfnStage(this, 'DefaultStage', {
      apiId: api.ref, stageName: '$default', autoDeploy: true,
      defaultRouteSettings: { throttlingRateLimit: 10, throttlingBurstLimit: 20 },
    });
    stage.addResourceDependency(route);
    relay.addPermission('UploadApiInvoke', {
      principal: new ServicePrincipal('apigateway.amazonaws.com'),
      sourceArn: this.formatArn({
        service: 'execute-api', resource: api.ref,
        resourceName: '*/POST/v1/logs', arnFormat: ArnFormat.SLASH_RESOURCE_NAME,
      }),
    });
    new CfnOutput(this, 'UserPoolId', { value: pool.ref });
    new CfnOutput(this, 'BotSpyCloudConfig', {
      value: this.toJsonString({
        issuer, client_id: appClient.ref, callback_uri: callback,
        oauth_domain: `https://${domainPrefix}.auth.${this.region}.amazoncognito.com`,
        upload_endpoint: `${api.attrApiEndpoint}${path}`,
      }),
    });
  }
}

module.exports = { LoginStack };
