const { App, BootstraplessSynthesizer } = require('aws-cdk-lib');
const { LoginStack } = require('./login-stack.js');

const app = new App();
new LoginStack(app, 'BotSpyCloudLogin', {
  synthesizer: new BootstraplessSynthesizer(),
  domainPrefix: app.node.tryGetContext('domainPrefix'),
  logGroupName: app.node.tryGetContext('logGroupName'),
  env: { account: process.env.CDK_DEFAULT_ACCOUNT, region: process.env.CDK_DEFAULT_REGION },
});
