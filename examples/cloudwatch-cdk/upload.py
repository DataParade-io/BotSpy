"""Explicit upload of one BotSpy OTLP protobuf export to CloudWatch Logs."""

import argparse
import json
import re
import sys
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, Request, build_opener

import botocore.session
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.exceptions import BotoCoreError
from google.protobuf.message import DecodeError
from opentelemetry.proto.collector.logs.v1.logs_service_pb2 import (
    ExportLogsServiceRequest,
    ExportLogsServiceResponse,
)

MAX_REQUEST_BYTES = 1_048_576


def prepare_payload(data, observed_at):
    if len(data) > MAX_REQUEST_BYTES:
        raise ValueError("OTLP request exceeds 1 MiB; export a smaller batch")
    batch = ExportLogsServiceRequest.FromString(data)
    count = 0
    for resource in batch.resource_logs:
        for scope in resource.scope_logs:
            for record in scope.log_records:
                count += 1
                if not record.time_unix_nano and not record.observed_time_unix_nano:
                    record.observed_time_unix_nano = observed_at
    if not count:
        raise ValueError("OTLP request contains no log records")
    payload = batch.SerializeToString()
    if len(payload) > MAX_REQUEST_BYTES:
        raise ValueError("OTLP request exceeds 1 MiB after adding observation times")
    return payload


def build_request(data, region, suffix, group, machine, credentials):
    request = AWSRequest(
        method="POST",
        url=f"https://logs.{region}.{suffix}/v1/logs",
        data=data,
        headers={
            "Content-Type": "application/x-protobuf",
            "x-aws-log-group": group,
            "x-aws-log-stream": machine,
        },
    )
    SigV4Auth(credentials, "logs", region).add_auth(request)
    return request


def verify_response(data):
    if data.lstrip().startswith(b"{"):
        rejected = int(json.loads(data).get("partialSuccess", {}).get("rejectedLogRecords", 0))
    else:
        rejected = ExportLogsServiceResponse.FromString(data).partial_success.rejected_log_records
    if rejected:
        raise ValueError(
            f"CloudWatch rejected {rejected} log record(s); other records may have been stored"
        )


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path, help="binary OTLP ExportLogsServiceRequest")
    parser.add_argument("--region", required=True)
    parser.add_argument("--log-group", required=True)
    parser.add_argument("--machine", required=True, help="a stream configured in the CDK stack")
    parser.add_argument("--profile", help="AWS credential profile, if needed")
    args = parser.parse_args(argv)
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,62}", args.machine):
        parser.error("use a configured lowercase machine label")
    if not re.fullmatch(r"[a-z]{2}(?:-[a-z0-9]+)+-\d+", args.region):
        parser.error("provide an AWS region")
    try:
        with args.file.open("rb") as source:
            payload = prepare_payload(source.read(MAX_REQUEST_BYTES + 1), time.time_ns())
        session = botocore.session.Session(profile=args.profile)
        partition = session.get_partition_for_region(args.region)
        suffix = {"aws": "amazonaws.com", "aws-us-gov": "amazonaws.com",
                  "aws-cn": "amazonaws.com.cn"}.get(partition)
        if suffix is None:
            raise ValueError("this example does not support that AWS partition")
        credentials = session.get_credentials()
        if credentials is None:
            raise ValueError("AWS credentials were not found")
        signed = build_request(
            payload, args.region, suffix, args.log_group, args.machine,
            credentials.get_frozen_credentials(),
        )
        request = Request(signed.url, data=signed.data, headers=dict(signed.headers),
                          method=signed.method)
        with build_opener(NoRedirect()).open(request, timeout=30) as response:
            if response.status != 200:
                raise ValueError("CloudWatch did not return HTTP 200")
            verify_response(response.read())
    except HTTPError as error:
        print(f"CloudWatch upload failed (HTTP {error.code})", file=sys.stderr)
        return 1
    except (BotoCoreError, DecodeError, OSError, URLError, ValueError) as error:
        print(f"CloudWatch upload failed: {error}", file=sys.stderr)
        return 1
    print(f"Uploaded OTLP logs to {args.log_group}, stream {args.machine}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
