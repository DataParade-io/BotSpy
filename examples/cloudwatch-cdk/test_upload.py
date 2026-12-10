import io
import os
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

from botocore.credentials import Credentials
from opentelemetry.proto.collector.logs.v1.logs_service_pb2 import (
    ExportLogsServiceRequest,
    ExportLogsServiceResponse,
)

from upload import build_request, main, prepare_payload, verify_response


class UploadTests(unittest.TestCase):
    def test_body_context_and_time_round_trip(self):
        batch = ExportLogsServiceRequest()
        scope = batch.resource_logs.add().scope_logs.add()
        original = scope.log_records.add(trace_id=b"x" * 16, span_id=b"y" * 8)
        original.body.string_value = "synthetic archive"
        scope.log_records.add(time_unix_nano=42)
        sent = ExportLogsServiceRequest.FromString(
            prepare_payload(batch.SerializeToString(), 123)
        )
        first, second = sent.resource_logs[0].scope_logs[0].log_records
        self.assertEqual(first.observed_time_unix_nano, 123)
        self.assertEqual(first.time_unix_nano, 0)
        self.assertEqual(first.body, original.body)
        self.assertEqual(first.trace_id, original.trace_id)
        self.assertEqual(first.span_id, original.span_id)
        self.assertEqual(second.time_unix_nano, 42)

    def test_signs_same_endpoint_and_different_machine_headers(self):
        credentials = Credentials("EXAMPLE", "example")
        requests = [
            build_request(b"synthetic", "us-east-1", "amazonaws.com",
                          "/botspy/Pilot", stream, credentials)
            for stream in ("desk", "laptop")
        ]
        for request, machine in zip(requests, ("desk", "laptop")):
            self.assertEqual(request.url, "https://logs.us-east-1.amazonaws.com/v1/logs")
            self.assertEqual(request.method, "POST")
            self.assertEqual(request.headers["x-aws-log-group"], "/botspy/Pilot")
            self.assertEqual(request.headers["x-aws-log-stream"], machine)
            auth = request.headers["Authorization"]
            self.assertIn("/us-east-1/logs/aws4_request", auth)
            self.assertIn("x-aws-log-group;x-aws-log-stream", auth)
        self.assertNotEqual(requests[0].headers["Authorization"],
                            requests[1].headers["Authorization"])

    def test_rejects_empty_or_oversize_payload(self):
        for data in (b"", bytes(1_048_577)):
            with self.assertRaises(ValueError):
                prepare_payload(data, 1)

    def test_surfaces_partial_rejection(self):
        verify_response(b"")
        verify_response(b"{}")
        rejected = ExportLogsServiceResponse()
        rejected.partial_success.rejected_log_records = 1
        with self.assertRaisesRegex(ValueError, "rejected 1"):
            verify_response(rejected.SerializeToString())

    def test_command_sends_standard_protobuf_with_sigv4(self):
        batch = ExportLogsServiceRequest()
        scope = batch.resource_logs.add().scope_logs.add()
        scope.log_records.add().body.string_value = "synthetic command upload"
        response = io.BytesIO(b"")
        response.status = 200
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "sample.pb"
            path.write_bytes(batch.SerializeToString())
            with patch.dict(os.environ, {
                "AWS_ACCESS_KEY_ID": "EXAMPLE",
                "AWS_SECRET_ACCESS_KEY": "example",
            }, clear=True), patch("upload.build_opener") as opener, redirect_stdout(io.StringIO()):
                opener.return_value.open.return_value = response
                self.assertEqual(main([
                    str(path), "--region", "us-east-1", "--log-group", "/botspy/Pilot",
                    "--machine", "desk",
                ]), 0)
        request = opener.return_value.open.call_args.args[0]
        headers = {key.lower(): value for key, value in request.header_items()}
        self.assertEqual(headers["x-aws-log-stream"], "desk")
        self.assertIn("/us-east-1/logs/aws4_request", headers["authorization"])
        sent = ExportLogsServiceRequest.FromString(request.data)
        record = sent.resource_logs[0].scope_logs[0].log_records[0]
        self.assertEqual(record.body.string_value, "synthetic command upload")
        self.assertGreater(record.observed_time_unix_nano, 0)
