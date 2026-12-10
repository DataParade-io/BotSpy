"""Shared BotSpy browser login and authenticated OTLP upload."""

import argparse
import hashlib
import json
import re
import sys
import time
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import HTTPRedirectHandler, Request, build_opener

try:
    from cli_login.errors import AuthError
    from cli_login.session import Session
    from cli_login.target import Target, is_loopback_callback
    from google.protobuf.message import DecodeError
    from opentelemetry.proto.collector.logs.v1.logs_service_pb2 import (
        ExportLogsServiceRequest,
        ExportLogsServiceResponse,
    )
except ModuleNotFoundError:
    if __name__ == "__main__":
        sys.exit("Install the BotSpy cloud login dependencies in your Python environment, "
                 "then set BOTSPY_CLOUD_PYTHON to its interpreter.")
    raise

MAX_REQUEST_BYTES = 1_048_576


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def read_target(path):
    config = json.loads(path.read_text(encoding="utf-8"))
    issuer, client, domain, endpoint, callback = (
        config[key] for key in (
            "issuer", "client_id", "oauth_domain", "upload_endpoint", "callback_uri",
        )
    )
    if not all(isinstance(value, str) for value in (issuer, client, domain, endpoint, callback)):
        raise ValueError("Sign-in configuration must contain string values.")
    if not is_loopback_callback(callback):
        raise ValueError("Sign-in requires a registered loopback callback.")
    domain = domain.rstrip("/")
    key = hashlib.sha256(json.dumps([issuer, client, endpoint, domain]).encode()).hexdigest()
    return Target(
        issuer=issuer, client_id=client, oauth_domain=domain,
        token_endpoint=domain + "/oauth2/token", api_endpoint=endpoint,
        key=key, namespace="botspy-cloud-oauth", callback_uri=callback,
    )


def prepare_payload(path, observed_at):
    with path.open("rb") as source:
        data = source.read(MAX_REQUEST_BYTES + 1)
    if len(data) > MAX_REQUEST_BYTES:
        raise ValueError("OTLP request exceeds 1 MiB. Export a smaller batch.")
    batch = ExportLogsServiceRequest.FromString(data)
    records = [record for resource in batch.resource_logs
               for scope in resource.scope_logs for record in scope.log_records]
    if not records:
        raise ValueError("OTLP request contains no log records.")
    for record in records:
        if not record.time_unix_nano and not record.observed_time_unix_nano:
            record.observed_time_unix_nano = observed_at
    payload = batch.SerializeToString()
    if len(payload) > MAX_REQUEST_BYTES:
        raise ValueError("OTLP request exceeds 1 MiB after recording observation time.")
    return payload


def upload(session, endpoint, machine, payload, opener=None):
    headers = session.headers(endpoint)
    headers["content-type"] = "application/x-protobuf"
    headers["x-botspy-machine"] = machine
    request = Request(endpoint, data=payload, headers=headers, method="POST")
    with (opener or build_opener(NoRedirect())).open(request, timeout=30) as response:
        if response.status != 200:
            raise ValueError("BotSpy Cloud did not confirm the upload.")
        raw = response.read(65537)
    if len(raw) > 65536:
        raise ValueError("BotSpy Cloud returned an oversized response.")
    if raw.lstrip().startswith(b"{"):
        rejected = int(json.loads(raw).get("partialSuccess", {}).get("rejectedLogRecords", 0))
    else:
        rejected = ExportLogsServiceResponse.FromString(raw).partial_success.rejected_log_records
    if rejected:
        raise ValueError(f"CloudWatch rejected {rejected} record(s); others may have been stored.")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("login", "logout", "upload"):
        command = commands.add_parser(name)
        command.add_argument("--config", required=True, type=Path)
        if name == "upload":
            command.add_argument("file", type=Path)
            command.add_argument("--machine", required=True)
    args = parser.parse_args(argv)
    try:
        target = read_target(args.config)
        if args.action == "upload":
            if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,62}", args.machine):
                raise ValueError("Machine labels must use 1–63 lowercase letters, digits, or hyphens.")
            payload = prepare_payload(args.file, time.time_ns())
        session = Session(target, api_token="access", authorization_scheme="Bearer",
                          login_command="botspy login --config <file>")
        if args.action == "login":
            session.login()
            print("Signed in to BotSpy Cloud.")
        elif args.action == "logout":
            report = session.logout()
            print("Signed out of BotSpy Cloud." if report["remote_revocation"] != "unconfirmed"
                  else "Local session removed. Remote revocation was not confirmed.")
        else:
            upload(session, target.api_endpoint, args.machine, payload)
            print(f"Uploaded OTLP logs for {args.machine}.")
    except HTTPError as error:
        print(f"BotSpy Cloud returned HTTP {error.code}.", file=sys.stderr)
        return 1
    except (AuthError, DecodeError, KeyError, TypeError, ValueError, OSError) as error:
        print(f"BotSpy Cloud: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
