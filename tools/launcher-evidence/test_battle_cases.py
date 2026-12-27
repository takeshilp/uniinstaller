"""Exercise synthetic branch and library controls without a client or a profile."""

import json
import os
import unittest
from contextlib import ExitStack
from unittest.mock import patch

import battle_cases as battle
import check


def packet(cases):
    return json.dumps(cases, separators=(",", ":")).encode()


def replay(*cases):
    return {row["case"]: row for row in battle.report(packet(cases))}


class BattleCases(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.raw = battle.examples()
        cls.cases = json.loads(cls.raw)
        cls.by_id = {int(case["case"].split("-")[1]): case for case in cls.cases}

    def test_examples_are_independent_of_order_and_annotations(self):
        rows = battle.report(self.raw)
        self.assertEqual(len(rows), 15)
        self.assertEqual(sum(len(c["events"]) for c in self.cases), 44)
        self.assertEqual(rows, battle.report(packet(list(reversed(self.cases)))))
        self.assertEqual(rows, battle.report(packet([dict(c, expected="unknown") for c in self.cases])))
        self.assertEqual({r["case"]: r["result"] for r in rows}, {c["case"]: c["expected"] for c in self.cases})
        self.assertEqual([r["reason"] for r in rows], [
            "listed", "private-location-stable", "ambiguous-location", "transfer-witnessed",
            "incomplete-read", "partial-update", "incomplete-read", "unsupported-version",
            "not-visible", "listed", "request-cancelled", "listed-again",
            "private-location-stable", "listed", "cached-only",
        ])

    def test_branch_library_and_region(self):
        rows = replay(*self.cases)
        live = rows["sample-701"]["lastListed"]
        self.assertEqual(live, [dict(branch="live", library="lib-71", ms=90)])
        self.assertEqual(live, rows["sample-710"]["lastListed"])
        self.assertEqual(rows["sample-714"]["lastListed"], [dict(branch="test", library="lib-71", ms=90)])
        self.assertEqual(rows["sample-703"]["lastListed"], [
            dict(branch="live", library="lib-71", ms=0), dict(branch="live", library="lib-72", ms=0)])
        self.assertEqual(rows["sample-705"]["lastListed"], [dict(branch="live", library="lib-71", ms=0)])
        for n in (707, 708):
            self.assertEqual(rows[f"sample-{n}"]["lastListed"], [])

    def test_private_completion_in_both_directions(self):
        for target, sibling, survivor in [(702, 701, "live"), (713, 714, "test")]:
            control = self.by_id[sibling]
            rows = replay(self.by_id[target], control)
            self.assertEqual(rows[control["case"]], replay(control)[control["case"]])
            row = rows[f"sample-{target}"]
            self.assertEqual(row["completedMs"], 90)
            self.assertEqual(row["protected"], [survivor, "common-root", "assets", "saves", "settings"])

    def assert_preserved(self, target, *other):
        row = replay(dict(target, expected="unknown"), *other)[target["case"]]
        self.assertNotEqual(row["result"], "complete")
        self.assertNotIn("completedMs", row)
        self.assertEqual(row["protected"], ["live", "test", "common-root", "assets", "saves", "settings"])

    def test_missing_or_unreliable_sibling_blocks_both_completions(self):
        for n, other in [(702, 701), (713, 714)]:
            target, control = self.by_id[n], self.by_id[other]
            start, end = control["events"]
            self.assert_preserved(target)
            for change in (dict(game=target["game"]), dict(mode="offline"), dict(clientVersion="fixture-9"),
                           dict(events=[dict(start, ms=1), end]), dict(events=[start, dict(end, ms=89)]),
                           dict(events=[start, dict(end, state="unreadable")]),
                           dict(events=[start, dict(end, library="lib-72")])):
                self.assert_preserved(target, dict(control, **change))

    def test_every_required_event_and_its_identity_matter(self):
        for n, other in [(702, 701), (713, 714)]:
            target, control = self.by_id[n], self.by_id[other]
            events = target["events"]
            for i, event in enumerate(events):
                if event["state"] != "childExit":
                    self.assert_preserved(dict(target, events=events[:i] + events[i + 1:]), control)
                wrong = events[:i] + [dict(event, library="lib-72")] + events[i + 1:]
                self.assert_preserved(dict(target, events=wrong), control)
            for change in (dict(game=control["game"]), dict(clientVersion="fixture-2"), dict(mode="offline")):
                self.assert_preserved(dict(target, **change), control)

    def test_old_signals_and_ties_cannot_finish_a_newer_observation(self):
        target, control = self.by_id[713], self.by_id[714]
        events = target["events"]
        for state in ("listed", "request", "registrationGone", "cancelled", "missing", "inProgress",
                      "unreadable", "moving", "timeout"):
            intervening = dict(ms=60, state=state, library="lib-71")
            self.assert_preserved(dict(target, events=events[:-1] + [intervening, events[-1]]), control)
        self.assert_preserved(dict(target, events=events[:-1] + [dict(events[-1], ms=40)]), control)
        out_of_order = dict(target, events=events + [events[1]], expected="unknown")
        with self.assertRaisesRegex(check.Invalid, r"\.ms$"):
            replay(out_of_order, control)
        late = self.by_id[712]
        self.assertEqual(replay(late)[late["case"]]["result"], "stillListed")

    def test_repeated_event_is_idempotent_and_duplicate_ids_rejected(self):
        rows = battle.report(self.raw)
        for i, case in enumerate(self.cases):
            events = case["events"]
            for j, event in enumerate(events):
                repeated = dict(case, events=events[:j] + [event] + events[j:])
                self.assertEqual(battle.report(packet(self.cases[:i] + [repeated] + self.cases[i + 1:])), rows)
            with self.assertRaisesRegex(check.Invalid, r"\.case$"):
                replay(*self.cases, case)

    def test_move_requires_transfer_and_distinct_destination(self):
        case = self.by_id[704]
        events = case["events"]
        for changed in (events[:1] + events[2:], events[:-1], events[:-1] + [dict(events[-1], library="lib-71")]):
            row = replay(dict(case, events=changed))[case["case"]]
            self.assertEqual(row["result"], "unknown")

    def test_schema_aliases_and_limits(self):
        case = self.by_id[701]
        for change in (dict(schema=2), dict(provider="ea"), dict(origin="lab"), dict(origin="owner"),
                       dict(command="unused"), dict(case="sample-799"), dict(mode="standalone"),
                       dict(game="game-99"), dict(events=[dict(case["events"][0], library="lib-99")])):
            with self.assertRaises(check.Invalid):
                replay(dict(case, **change))
        self.assertEqual(len(battle.report(self.raw.ljust(8192))), 15)
        with self.assertRaisesRegex(check.Invalid, "size"):
            battle.report(self.raw.ljust(8193))
        with self.assertRaisesRegex(check.Invalid, "^cases$"):
            replay(*(dict(case, case=f"sample-{i}") for i in range(701, 718)))
        self.assertEqual(len(replay(dict(case, events=[case["events"][0]] * 64))), 1)
        with self.assertRaisesRegex(check.Invalid, "^cases$"):
            replay(dict(case, events=[case["events"][0]] * 65))

    def test_no_io_or_action_fields(self):
        with ExitStack() as stack:
            forbidden = [
                stack.enter_context(patch(name, side_effect=AssertionError(name)))
                for name in ("builtins.open", "io.open", "socket.socket", "subprocess.Popen",
                             "os.system", "os.startfile", "os.remove", "os.rename", "os.rmdir")
                if name != "os.startfile" or hasattr(os, "startfile")
            ]
            rows = battle.report(self.raw)
        self.assertEqual(sum(call.call_count for call in forbidden), 0)
        for row in rows:
            self.assertLessEqual(set(row), {"case", "result", "reason", "lastListed", "completedMs", "protected"})
            for item in row["lastListed"]:
                self.assertEqual(set(item), {"branch", "library", "ms"})
            self.assertNotIn("://", json.dumps(row))
