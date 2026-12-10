const { App, BootstraplessSynthesizer } = require('aws-cdk-lib');
const { CloudWatchStack } = require('./cloudwatch-stack.js');

const app = new App();
const configuredMachines = app.node.tryGetContext('machines');
new CloudWatchStack(app, 'BotSpyCloudWatch', {
  synthesizer: new BootstraplessSynthesizer(),
  machines: typeof configuredMachines === 'string'
    ? configuredMachines.split(',').map((machine) => machine.trim())
    : configuredMachines,
  env: {
    account: process.env.CDK_DEFAULT_ACCOUNT,
    region: process.env.CDK_DEFAULT_REGION,
  },
});
