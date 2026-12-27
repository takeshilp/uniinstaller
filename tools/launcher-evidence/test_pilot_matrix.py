"""All records and guest reviews here are fictional, including those marked lab."""

from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check
import pilot_matrix as pilot


FILE = Path(__file__).with_name("synthetic.json")
SAMPLES = FILE.read_bytes()
VERSION = "example-2"
ROWS = {
    "uniqueGame", "move", "twoLibraries", "supportedRoute", "cold", "running", "cancel",
    "completion", "delay", "stopWait", "diskLoss", "sharedParent", "foreignFolder",
    "launcher", "saves", "unreadableSaves", "cloudSaves",
}


def timeline(number, mode, states, expected):
    return dict(schema=1, case=f"sample-{number}", provider="steam", clientVersion=VERSION,
                origin="lab", mode=mode, game="game-01", expected=expected,
                events=[dict(ms=2500 * i, library="lib-01", state=s) for i, s in enumerate(states)])


def cells(report):
    return {key: value for group in report["criteria"].values() for key, value in group.items()}


class PilotMatrixTest(unittest.TestCase):
    def setUp(self):
        self.cases = [
            timeline(10, "cold", ["listed", "request", "registrationGone", "stable"], "complete"),
            timeline(11, "running", ["listed", "request", "childExit", "registrationGone", "stable"], "complete"),
            timeline(12, "running", ["listed", "request", "cancelled", "listed"], "cancelled"),
            *(dict(case, origin="lab") for case in json.loads(SAMPLES) if case["provider"] == "steam"),
        ]
        self.raw = json.dumps(self.cases).encode()
        self.review = dict(protocolSha256="a" * 64, route="existing", checks=dict.fromkeys(ROWS, True))
        self.key = ("steam", VERSION, hashlib.sha256(self.raw).hexdigest())

    def reviewed(self, review, raw=None):
        data = self.raw if raw is None else raw
        key = ("steam", VERSION, hashlib.sha256(data).hexdigest())
        with patch.dict(pilot.GUEST_REVIEWS, {key: review}, clear=True):
            return pilot.matrix("steam", VERSION, data)

    def test_blank_matrix_for_one_provider(self):
        result = pilot.matrix("steam", VERSION)
        self.assertEqual((result["provider"], result["clientVersion"]), ("steam", VERSION))
        self.assertEqual(set(result["criteria"]), {"identity", "request", "outcome", "preservation"})
        self.assertEqual(cells(result), dict.fromkeys(ROWS, "unknown"))
        self.assertEqual(result["decision"], "reportOnly")
        self.assertEqual(pilot.matrix("ea", VERSION, SAMPLES)["evidence"], "none")

    def test_steam_examples_are_models_only(self):
        result = pilot.matrix("steam", VERSION, SAMPLES)
        self.assertEqual(result["evidence"], "model")
        self.assertEqual(result["decision"], "reportOnly")
        self.assertEqual({key for key, value in cells(result).items() if value == "model"},
                         {"move", "twoLibraries"})
        self.assertEqual(cells(result)["foreignFolder"], "unknown")
        self.assertEqual(cells(result)["saves"], "unknown")

    def test_labels_and_embedded_reviews_never_grant_trust(self):
        self.assertEqual(pilot.matrix("steam", VERSION, self.raw)["evidence"], "unreviewed")
        for origin in ("synthetic", "owner"):
            cases = [dict(case, origin=origin) for case in self.cases]
            result = self.reviewed(self.review, json.dumps(cases).encode())
            self.assertEqual(result["decision"], "reportOnly")
            self.assertNotIn("confirmed", cells(result).values())
        mixed = deepcopy(self.cases)
        mixed[0]["origin"] = "synthetic"
        self.assertEqual(self.reviewed(self.review, json.dumps(mixed).encode())["decision"], "reportOnly")
        with self.assertRaises(check.Invalid):
            pilot.matrix("steam", VERSION, json.dumps(dict(self.cases[0], review=self.review)).encode())

    def test_guest_review_binds_exact_bytes_provider_and_version(self):
        with patch.dict(pilot.GUEST_REVIEWS, {self.key: self.review}, clear=True):
            for provider, version, raw in (
                ("steam", VERSION, self.raw + b" "),
                ("steam", "example-3", self.raw),
                ("steam", VERSION, self.raw.replace(b"example-2", b"example-3", 1)),
                ("gog", VERSION, self.raw.replace(b"steam", b"gog")),
            ):
                with self.subTest(provider=provider, version=version):
                    self.assertEqual(pilot.matrix(provider, version, raw)["decision"], "reportOnly")
        for key in (("gog", *self.key[1:]), ("steam", "example-3", self.key[2])):
            with patch.dict(pilot.GUEST_REVIEWS, {key: self.review}, clear=True):
                self.assertEqual(pilot.matrix("steam", VERSION, self.raw)["evidence"], "unreviewed")

    def test_only_a_complete_review_can_recommend_a_route(self):
        for route, decision in (("existing", "useExisting"), ("pilot", "reviewPilot")):
            result = self.reviewed(dict(self.review, route=route))
            self.assertEqual(result["decision"], decision)
            self.assertEqual(cells(result), dict.fromkeys(ROWS, "confirmed"))
        for field in ("checks", "route", "protocolSha256"):
            review = self.review.copy()
            del review[field]
            self.assertEqual(self.reviewed(review)["decision"], "reportOnly")
        for changes in (dict(route="unknown"), dict(protocolSha256="lab"), dict(unknown=True),
                        dict(checks=dict(self.review["checks"], extra=True))):
            self.assertEqual(self.reviewed(dict(self.review, **changes))["decision"], "reportOnly")

    def test_every_proof_is_individually_required(self):
        for row in sorted(ROWS):
            with self.subTest(row=row):
                review = deepcopy(self.review)
                del review["checks"][row]
                self.assertEqual(self.reviewed(review)["decision"], "reportOnly")
                for bad in (None, "unknown", 1, False):
                    review["checks"][row] = bad
                    result = self.reviewed(review)
                    self.assertEqual(result["decision"], "reportOnly")
                    self.assertEqual(cells(result)[row], "failed" if bad is False else "unknown")

    def test_case_name_cannot_cover_a_missing_or_unconfirmed_observation(self):
        for index in range(len(self.cases)):
            cases = deepcopy(self.cases)
            del cases[index]
            with self.subTest(missing=index):
                self.assertEqual(self.reviewed(self.review, json.dumps(cases).encode())["decision"], "reportOnly")
        for state in ("childExit", "missing", "timeout", "unreadable"):
            cases = deepcopy(self.cases)
            cases[1] = timeline(11, "running", ["listed", "request", state], "unknown")
            result = self.reviewed(self.review, json.dumps(cases).encode())
            self.assertEqual(result["decision"], "reportOnly")
            self.assertEqual(cells(result)["running"], "unknown")
        cases = deepcopy(self.cases)
        cases[1]["events"][-1]["ms"] = cases[1]["events"][-2]["ms"]
        self.assertEqual(self.reviewed(self.review, json.dumps(cases).encode())["decision"], "reportOnly")

    def test_cli_is_read_only_and_rejects_malformed_input_without_disclosure(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp, "PRIVATE_VALUE.json")
            for raw in (SAMPLES, b'{"PRIVATE_VALUE":1}', b"\xff", b"[]" + b" " * check.MAX_BYTES):
                path.write_bytes(raw)
                output = io.StringIO()
                with redirect_stdout(output), redirect_stderr(output):
                    code = pilot.main(["steam", VERSION, str(path)])
                self.assertEqual(code, 0 if raw is SAMPLES else 1)
                self.assertNotIn("PRIVATE_VALUE", output.getvalue())
                self.assertEqual(path.read_bytes(), raw)
            self.assertEqual(list(Path(temp).iterdir()), [path])
        for args in (["other", VERSION], ["steam", "token-PRIVATE_VALUE"], ["steam", VERSION, "//PRIVATE_VALUE"]):
            error = io.StringIO()
            with redirect_stderr(error):
                self.assertEqual(pilot.main(args), 1)
            self.assertNotIn("PRIVATE_VALUE", error.getvalue())


if __name__ == "__main__":
    unittest.main()
