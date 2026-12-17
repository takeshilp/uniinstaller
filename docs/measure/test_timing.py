"""Synthetic tests for the read-only CLI timing protocol."""
import json
import subprocess
import unittest
from unittest.mock import patch

import timing


IDS = ["HKCU64:Alpha", "HKLM32:Beta", "HKLM64:Gamma"]
LIST = ("msix:package\tpackage\t1\tpub\tmsix\n" +
        "".join(f"{app}\tdisplay\t1\tpub\n" for app in reversed(IDS))).encode()


def plan(app, turn):
    rows = [{"id": name, "score": 60, "tier": "review", "selected": True, "blocks": []}
            for name in ("item A", "item B")]
    return {"appId": app, "dryRun": True, "createdMs": turn, "candidates": rows if turn == 1 else rows[::-1]}


class Timing(unittest.TestCase):
    def measure(self, change=None, ids=None):
        self.commands = []

        def run(*args):
            self.commands.append(args)
            if args == ("list",):
                return 100, LIST
            cmd, app = args
            self.assertEqual(cmd, "plan")
            turn = self.commands.count(args)
            data = plan(app, turn)
            if change and turn == 2:
                change(data)
            return 500 // turn, json.dumps(data).encode()

        return timing.measure(run, ids)

    def test_list_first_then_two_passes_and_no_names_or_paths(self):
        result = self.measure()
        self.assertEqual(self.commands, [("list",)] + [("plan", app) for app in IDS] * 2)
        self.assertEqual(result["listMs"], 100)
        self.assertEqual(len(result["previews"]), 3)
        for row in result["previews"]:
            self.assertEqual((row["firstMs"], row["repeatMs"], row["candidates"]), (500, 250, 2))
        for name in [*IDS, "item A", "display"]:
            self.assertNotIn(name, json.dumps(result))

    def test_three_distinct_choices_must_be_in_the_first_list(self):
        self.measure(ids=IDS[::-1])
        self.assertEqual(self.commands[1], ("plan", IDS[-1]))
        for bad in [IDS[:2], [IDS[0]] * 3, [*IDS[:2], "HKCU64:absent"]]:
            with self.assertRaises(ValueError):
                self.measure(ids=bad)
            self.assertEqual(self.commands, [("list",)])

    def test_an_incomplete_list_or_duplicate_candidate_fails(self):
        with self.assertRaisesRegex(ValueError, "at least three"):
            timing.sample(b"msix:pkg\tpackage\t1\tpublisher\n", None)
        with self.assertRaisesRegex(ValueError, "duplicate candidate"):
            self.measure(lambda p: p["candidates"].append(p["candidates"][0]))

    def test_changes_to_the_decisions_and_incomplete_plans_stop_the_run(self):
        for key, value in [("selected", False), ("tier", "safe"), ("blocks", [{"code": "shared"}]),
                           ("score", 10), ("id", "replacement")]:
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "changed"):
                self.measure(lambda p: p["candidates"][0].update({key: value}))
        for key, value in [("dryRun", False), ("appId", "other"), ("packagesUnread", "error"),
                           ("managersUnread", "error"), ("candidates", None)]:
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "incomplete"):
                self.measure(lambda p: p.update({key: value}))

    @patch("timing.subprocess.run")
    def test_failed_or_timed_out_cli_never_prints_program_details(self, run):
        run.return_value = subprocess.CompletedProcess([], 3, b"private", b"private")
        with self.assertRaisesRegex(ValueError, "^plan exited with code 3$"):
            timing.invoke("plan", IDS[0])
        run.assert_called_once_with([timing.CLI, "plan", IDS[0]], stdin=subprocess.DEVNULL, capture_output=True, timeout=120)
        run.side_effect = subprocess.TimeoutExpired(["private"], 120)
        with self.assertRaisesRegex(ValueError, r"^plan could not run \(TimeoutExpired\)$"):
            timing.invoke("plan", IDS[0])


if __name__ == "__main__":
    unittest.main()
