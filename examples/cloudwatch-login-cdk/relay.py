"""Forward authenticated uploads to their CloudWatch stream."""

import base64
import binascii
import hashlib
import json
import os
import re
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, Request, build_opener

MAX_BYTES = 1_048_576


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def forward(stream, payload):
    import botocore.session
    from botocore.auth import SigV4Auth
    from botocore.awsrequest import AWSRequest
    from botocore.exceptions import BotoCoreError, ClientError

    region = os.environ["AWS_REGION"]
    group = os.environ["BOTSPY_LOG_GROUP"]
    endpoint = f"https://logs.{region}.{os.environ['BOTSPY_AWS_SUFFIX']}/v1/logs"
    session = botocore.session.get_session()
    logs = session.create_client("logs", region_name=region)
    try:
        logs.create_log_stream(logGroupName=group, logStreamName=stream)
    except logs.exceptions.ResourceAlreadyExistsException:
        pass
    except (BotoCoreError, ClientError):
        return 502, b""
    signed = AWSRequest(method="POST", url=endpoint, data=payload, headers={
        "Content-Type": "application/x-protobuf",
        "x-aws-log-group": group,
        "x-aws-log-stream": stream,
    })
    SigV4Auth(session.get_credentials().get_frozen_credentials(), "logs", region).add_auth(signed)
    request = Request(endpoint, data=payload, headers=dict(signed.headers), method="POST")
    try:
        with build_opener(NoRedirect()).open(request, timeout=8) as response:
            reply = response.read(65537)
            return (response.status, reply) if len(reply) <= 65536 else (502, b"")
    except HTTPError as error:
        return (error.code, b"") if error.code in (400, 413, 429) else (502, b"")
    except (URLError, TimeoutError):
        return 502, b""


def problem(status, message):
    return {
        "statusCode": status,
        "headers": {"content-type": "application/json"},
        "body": json.dumps({"message": message}),
    }


def handler(event, _context):
    claims = (event.get("requestContext", {}).get("authorizer", {})
              .get("jwt", {}).get("claims", {}))
    subject = claims.get("sub")
    if claims.get("token_use") != "access" or not isinstance(subject, str) or not subject:
        return problem(401, "An authorized BotSpy access token is required.")
    headers = {key.lower(): value for key, value in (event.get("headers") or {}).items()}
    machine = headers.get("x-botspy-machine", "")
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,62}", machine):
        return problem(400, "Use a lowercase machine label.")
    if headers.get("content-type") != "application/x-protobuf" or not event.get("isBase64Encoded"):
        return problem(415, "Send binary OTLP protobuf logs.")
    body = event.get("body") or ""
    if len(body) > ((MAX_BYTES + 2) // 3) * 4:
        return problem(413, "The OTLP request exceeds 1 MiB.")
    try:
        payload = base64.b64decode(body, validate=True)
    except (ValueError, binascii.Error):
        return problem(400, "Invalid binary OTLP body.")
    if not payload:
        return problem(400, "Missing OTLP body.")
    if len(payload) > MAX_BYTES:
        return problem(413, "The OTLP request exceeds 1 MiB.")
    owner = hashlib.sha256(subject.encode()).hexdigest()[:32]
    status, response = forward(f"app-{owner}-{machine}", payload)
    if status != 200:
        return problem(status, "CloudWatch did not accept the upload.")
    return {
        "statusCode": 200,
        "headers": {"content-type": "application/x-protobuf"},
        "isBase64Encoded": True,
        "body": base64.b64encode(response).decode("ascii"),
    }
