"""Offline checks for the schema 1 observation form."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import check


HERE = Path(__file__).parent
SAMPLES = (HERE / "synthetic.json").read_bytes()


def encode(data):
    return json.dumps(data).encode()


class ObservationTest(unittest.TestCase):
    def setUp(self):
        self.cases = json.loads(SAMPLES)
        self.case = self.cases[0]

    def reject(self, data, field):
        with self.assertRaises(check.Invalid) as error:
            check.check(encode(data))
        self.assertTrue(str(error.exception).endswith(field), str(error.exception))

    def test_examples_are_five_independent_observations(self):
        self.assertEqual(check.check(SAMPLES), 5)
        for case in self.cases:
            self.assertEqual(case["origin"], "synthetic")
            self.assertEqual(check.check(encode(case)), 1)
        self.assertEqual([case["expected"] for case in self.cases],
                         ["complete", "stillListed", "cancelled", "moved", "unknown"])

    def test_same_game_in_two_libraries_is_not_two_cases_or_a_removal(self):
        case = self.cases[1]
        self.assertEqual([(e["ms"], e["library"], e["state"]) for e in case["events"]],
                         [(0, "lib-01", "listed"), (0, "lib-02", "listed")])
        self.assertEqual(check.check(encode(case)), 1)
        self.reject([case, case], ".case")
        self.case["events"].insert(1, case["events"][1])
        self.reject(self.case, ".expected")

    def test_exit_absence_cancellation_and_move_do_not_confirm_removal(self):
        for case in self.cases[1:]:
            self.reject(dict(case, expected="complete"), ".expected")
        for state in ("childExit", "missing", "registrationGone", "stable"):
            event = dict(self.case["events"][0], state=state)
            self.reject(dict(self.case, events=[event]), ".expected")
        for absent in ("request", "registrationGone", "stable"):
            events = [e for e in self.case["events"] if e["state"] != absent]
            self.reject(dict(self.case, events=events), ".expected")
        for state in ("moving", "cancelled", "listed", "unreadable", "timeout"):
            events = list(self.case["events"])
            events.insert(-1, dict(events[-2], state=state))
            self.reject(dict(self.case, events=events), ".expected")
        self.case["events"][-1]["library"] = "lib-02"
        self.reject(self.case, ".expected")

    def test_all_documented_sources_and_modes(self):
        for provider in ("steam", "gog", "ubisoft", "epic", "ea", "battle"):
            for origin in ("synthetic", "lab", "owner"):
                data = dict(self.case, provider=provider, origin=origin)
                self.assertEqual(check.check(encode(data)), 1)

    def test_empty_corrupt_or_unexpected_input(self):
        for raw in (b"", b"\xff", b"null", b"[]", b"{}", b"[[]]", b"1e500",
                    b"[" * 4000 + b"]" * 4000, encode(self.case) + b"{}"):
            with self.assertRaises(check.Invalid):
                check.check(raw)

    def test_strict_keys_and_types(self):
        for obj in (self.case, self.case["events"][0]):
            for key in list(obj):
                value = obj.pop(key)
                self.reject(self.case, "." + key)
                obj[key] = {}
                self.reject(self.case, "." + key)
                obj[key] = value
            obj["unexpected"] = "dummy"
            self.reject(self.case, ".fields")
            del obj["unexpected"]
        for version in (0, 2, True, 1.0, "1"):
            self.reject(dict(self.case, schema=version), ".schema")
        for key in ("origin", "mode", "provider", "expected"):
            self.reject(dict(self.case, **{key: "other"}), "." + key)

    def test_duplicate_keys_including_escaped_spelling(self):
        for raw in (b'{"schema": 1, "schema": 1}', b'{"events": [{"ms":0,"m\\u0073":0}]}'):
            with self.assertRaisesRegex(check.Invalid, r"^(schema|ms)$"):
                check.check(raw)

    def test_labels_and_version(self):
        for key, bad in {
            "case": ("case-1", "sample-123456789", "sample-"),
            "game": ("game-١", "game-1\n", "123", "game-123456789"),
            "clientVersion": ("", "a" * 49, "α.2", r"C:\profile", "/game", r"\\share\id",
                              "https://example.invalid", "cmd /c", "ghp_example", "token-1",
                              "Bearer_dummy", "eyJhbGci.abc.def", "12345678901234567"),
        }.items():
            for value in bad:
                self.reject(dict(self.case, **{key: value}), "." + key)
        valid = dict(self.case, case="sample-12345678", game="game-0", clientVersion="v1.2-rc_" * 6)
        self.assertEqual(check.check(encode(valid)), 1)
        for value in ("lib-", "lib-123456789", r"D:\Games", "lib-２"):
            self.case["events"][0]["library"] = value
            self.reject(self.case, ".library")

    def test_time_is_bounded_and_nondecreasing(self):
        event = self.case["events"][1]
        event["ms"] = 0
        self.case["events"][-1]["ms"] = 86_400_000
        self.assertEqual(check.check(encode(self.case)), 1)
        for ms in (-1, True, 1.0, "0", 86_400_001):
            event["ms"] = ms
            self.reject(self.case, "events[1].ms")
        event["ms"] = 101
        self.reject(self.case, "events[2].ms")

    def test_file_and_event_limits(self):
        raw = encode(self.case).ljust(256 * 1024)
        self.assertEqual(check.check(raw), 1)
        with self.assertRaisesRegex(check.Invalid, "^size$"):
            check.check(raw + b" ")
        case = dict(self.case, expected="stillListed", events=[])
        self.reject(case, ".events")
        case["events"] = [self.case["events"][0]] * 1024
        self.assertEqual(check.check(encode(case)), 1)
        self.reject([case, self.cases[1]], ".events")
        case["events"].append(case["events"][0])
        self.reject(case, ".events")

    def test_cli_fails_without_echoing_input_keys_values_or_paths(self):
        marker = "DUMMY_PRIVATE"
        with tempfile.TemporaryDirectory(dir=HERE) as tmp:
            path = Path(tmp) / (marker + ".json")
            for raw, message in (
                (None, "Cannot read input file"),
                (encode(dict(self.case, **{marker: marker})), "Invalid cases[0].fields"),
                (encode(dict(self.case, clientVersion="secret-" + marker)), "Invalid cases[0].clientVersion"),
                (b'{"DUMMY_PRIVATE":1,"DUMMY_PRIVATE":2}', "Invalid object"),
                (b'{"DUMMY_PRIVATE":', "Invalid json"),
                (b"", "Invalid json"),
                (b"\xff", "Invalid json"),
                (SAMPLES.ljust(256 * 1024 + 1), "Invalid size"),
                (SAMPLES, "Valid observation records: 5"),
            ):
                if raw is not None:
                    path.write_bytes(raw)
                run = subprocess.run([sys.executable, "-B", HERE / "check.py", path],
                                     capture_output=True, text=True, timeout=10)
                self.assertEqual(run.returncode, 0 if raw is SAMPLES else 1)
                self.assertEqual((run.stdout + run.stderr).strip(), message)


if __name__ == "__main__":
    unittest.main()
