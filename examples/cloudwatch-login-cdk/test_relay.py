import base64
import unittest
from unittest.mock import patch

from relay import handler


def event(subject="fixture-user", machine="desk", raw=b"synthetic"):
    return {
        "requestContext": {"authorizer": {"jwt": {"claims": {"sub": subject, "token_use": "access"}}}},
        "headers": {"content-type": "application/x-protobuf", "x-botspy-machine": machine},
        "body": base64.b64encode(raw).decode(),
        "isBase64Encoded": True,
    }


class RelayTests(unittest.TestCase):
    def test_verified_identity_separates_two_users_with_the_same_label(self):
        with patch("relay.forward", return_value=(200, b"")) as forward:
            self.assertEqual(handler(event("fixture-one"), None)["statusCode"], 200)
            self.assertEqual(handler(event("fixture-two"), None)["statusCode"], 200)
        first, second = [call.args for call in forward.call_args_list]
        self.assertNotEqual(first[0], second[0])
        self.assertTrue(first[0].endswith("-desk"))
        self.assertEqual(first[1], b"synthetic")

    def test_rejects_id_tokens_and_bad_input_before_forwarding(self):
        invalid_token = event()
        invalid_token["requestContext"]["authorizer"]["jwt"]["claims"]["token_use"] = "id"
        bad_label = event(machine="../laptop")
        oversize = event(raw=b"x" * (1_048_576 + 1))
        with patch("relay.forward") as forward:
            self.assertEqual(handler(invalid_token, None)["statusCode"], 401)
            self.assertEqual(handler(bad_label, None)["statusCode"], 400)
            self.assertEqual(handler(oversize, None)["statusCode"], 413)
            forward.assert_not_called()

    def test_preserves_otlp_partial_success_bytes(self):
        with patch("relay.forward", return_value=(200, b"protobuf-reply")):
            response = handler(event(), None)
        self.assertTrue(response["isBase64Encoded"])
        self.assertEqual(base64.b64decode(response["body"]), b"protobuf-reply")
