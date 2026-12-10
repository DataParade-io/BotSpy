const { ArnFormat, CfnOutput, RemovalPolicy, Stack } = require('aws-cdk-lib');
const { CfnDashboard } = require('aws-cdk-lib/aws-cloudwatch');
const { ManagedPolicy, PolicyStatement } = require('aws-cdk-lib/aws-iam');
const { LogGroup, LogStream, RetentionDays } = require('aws-cdk-lib/aws-logs');

class CloudWatchStack extends Stack {
  constructor(scope, id, { machines = ['machine-a', 'machine-b'], ...props } = {}) {
    super(scope, id, props);
    if (!Array.isArray(machines) || machines.length === 0 ||
        machines.some((machine) => typeof machine !== 'string' ||
          !/^[a-z0-9][a-z0-9-]{0,62}$/.test(machine)) ||
        new Set(machines).size !== machines.length) {
      throw new Error('Provide unique machine labels of 1–63 lowercase letters, digits, or hyphens.');
    }

    const group = new LogGroup(this, 'History', {
      logGroupName: `/botspy/${this.stackName}`,
      retention: RetentionDays.ONE_MONTH,
      removalPolicy: RemovalPolicy.RETAIN,
    });
    for (const machine of machines) {
      new LogStream(this, `Stream-${machine}`, {
        logGroup: group,
        logStreamName: machine,
        removalPolicy: RemovalPolicy.RETAIN,
      });
      const uploadPolicy = new ManagedPolicy(this, `Upload-${machine}`, {
        statements: [new PolicyStatement({
          actions: ['logs:PutLogEvents'],
          resources: [this.formatArn({
            service: 'logs',
            resource: 'log-group',
            resourceName: `${group.logGroupName}:log-stream:${machine}`,
            arnFormat: ArnFormat.COLON_RESOURCE_NAME,
          })],
        })],
      });
      new CfnOutput(this, `UploadPolicy-${machine}`, {
        value: uploadPolicy.managedPolicyArn,
        description: `Attach to the existing SigV4 writer identity for ${machine}`,
      });
    }

    const sessionFields = [
      'fields jsonParse(@message) as otel',
      'fields coalesce(otel.attributes.`gen_ai.conversation.id`, otel.body.id) as conversation',
      'fields coalesce(otel.attributes.`gen_ai.agent.name`, otel.body.agent) as agent',
      'filter ispresent(conversation)',
    ];
    const widget = (title, x, y, width, view, lines) => ({
      type: 'log', x, y, width, height: 6,
      properties: {
        title, region: this.region, view,
        query: `SOURCE '${group.logGroupName}' | ${lines.join('\n| ')}`,
      },
    });
    const dashboard = new CfnDashboard(this, 'Dashboard', {
      dashboardName: `${this.stackName}-${this.region}`,
      dashboardBody: this.toJsonString({
        start: '-P7D',
        widgets: [
          widget('Uploaded records by machine', 0, 0, 12, 'bar', [
            'stats count(*) as records by @logStream',
            'sort records desc',
          ]),
          widget('Distinct conversations by agent', 12, 0, 12, 'bar', [
            ...sessionFields,
            'stats count_distinct(conversation) as conversations by agent',
            'sort conversations desc',
          ]),
          widget('Recent conversations', 0, 6, 24, 'table', [
            ...sessionFields,
            'display @timestamp, @logStream, agent, conversation, body',
            'sort @timestamp desc',
            'dedup @logStream, conversation',
            'limit 50',
          ]),
        ],
      }),
    });
    new CfnOutput(this, 'LogGroup', { value: group.logGroupName });
    new CfnOutput(this, 'DashboardName', { value: dashboard.ref });
    new CfnOutput(this, 'OtlpEndpoint', {
      value: `https://logs.${this.region}.${this.urlSuffix}/v1/logs`,
    });
  }
}

module.exports = { CloudWatchStack };
