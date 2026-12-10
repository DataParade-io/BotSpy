import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

spec = importlib.util.spec_from_file_location(
    "cloud_login", Path(__file__).resolve().parents[2] / "src/cli/cloud_login.py"
)
client = importlib.util.module_from_spec(spec)
spec.loader.exec_module(client)


class ClientTests(unittest.TestCase):
    def test_account_and_upload_endpoint_are_part_of_the_secure_store_key(self):
        config = {
            "issuer": "https://issuer.example.test/pool",
            "client_id": "synthetic-client",
            "oauth_domain": "https://login.example.test",
            "upload_endpoint": "https://upload.example.test/v1/logs",
            "callback_uri": "http://127.0.0.1:8765/botspy/callback",
        }
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "config.json"
            path.write_text(json.dumps(config))
            first = client.read_target(path)
            config["upload_endpoint"] = "https://another.example.test/v1/logs"
            path.write_text(json.dumps(config))
            self.assertNotEqual(first.key, client.read_target(path).key)
            self.assertEqual(first.token_endpoint, "https://login.example.test/oauth2/token")
            config["callback_uri"] = "http://0.0.0.0:8765/callback"
            path.write_text(json.dumps(config))
            with self.assertRaisesRegex(ValueError, "loopback"):
                client.read_target(path)

    def test_uses_signed_in_bearer_session_and_sends_standard_otlp(self):
        endpoint = "https://upload.example.test/v1/logs"
        session = Mock()
        session.headers.return_value = {"Authorization": "Bearer synthetic", "content-type": "application/json"}
        opener = Mock()
        response = io.BytesIO(b"")
        response.status = 200
        opener.open.return_value = response
        client.upload(session, endpoint, "desk", b"synthetic", opener)
        session.headers.assert_called_once_with(endpoint)
        request = opener.open.call_args.args[0]
        self.assertEqual(request.data, b"synthetic")
        self.assertEqual(request.get_header("Authorization"), "Bearer synthetic")
        self.assertEqual(request.get_header("Content-type"), "application/x-protobuf")
        self.assertEqual(request.get_header("X-botspy-machine"), "desk")

    def test_no_request_is_made_without_a_session(self):
        session = Mock()
        session.headers.side_effect = client.AuthError("Sign in first.")
        opener = Mock()
        with self.assertRaises(client.AuthError):
            client.upload(session, "https://upload.example.test/v1/logs", "desk", b"data", opener)
        opener.open.assert_not_called()
