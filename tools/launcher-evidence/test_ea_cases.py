"""Replay the EA examples and vary their evidence without touching an installation."""

import copy
import os
import unittest
from contextlib import ExitStack
from unittest.mock import patch

import check
import ea_cases as ea


class EaCases(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cases = ea.examples()
        cls.by_id = {int(case["case"].split("-")[1]): case for case in cls.cases}

    def test_documented_observations(self):
        rows = ea.report(self.cases)
        self.assertEqual([row["case"] for row in rows], [f"sample-{n}" for n in range(501, 513)])
        self.assertEqual([(r["desktop"], r["result"], r["reason"]) for r in rows], [
            ("entry-1", "edition", "desktop-match"),
            ("entry-2", "edition", "desktop-match"),
            ("absent", "add-on", "shared-directory"),
            ("entry-1", "unknown", "offline"),
            ("entry-1", "unknown", "update-interrupted"),
            ("entry-1", "moved", "old-location-stale"),
            ("entry-1", "unknown", "listing-missing"),
            ("unknown", "unknown", "timeout"),
            ("gone", "unknown", "lost-registration"),
            ("entry-1", "unknown", "library-conflict"),
            ("entry-1", "cancelled", "request-cancelled"),
            ("absent", "unknown", "unreadable"),
        ])

    def test_other_observations_survive_each_omission(self):
        rows = ea.report(self.cases)
        for i in range(len(self.cases)):
            self.assertEqual(ea.report(self.cases[:i] + self.cases[i + 1:]), rows[:i] + rows[i + 1:])

    def test_reordering_and_repeated_observations(self):
        rows = ea.report(self.cases)
        self.assertEqual(ea.report(reversed(self.cases)), rows)
        for case in self.cases:
            self.assertEqual(ea.report(self.cases + [copy.deepcopy(case)]), rows)

    def test_conflicting_duplicates_in_either_order(self):
        first = self.by_id[501]
        other = dict(first, clientVersion="example-2")
        for group in ([first, other, first], [other, first, other]):
            self.assertEqual(ea.report(group), [dict(case="sample-501", desktop="unknown",
                                                     result="unknown", reason="conflicting-observations")])

    def test_version_change_does_not_transfer_evidence(self):
        changed = [dict(case, clientVersion="example-2") for case in self.cases]
        for old, new in zip(ea.report(self.cases), ea.report(changed)):
            self.assertEqual(new, dict(old, result="unknown", reason="unreviewed-version"))

    def test_add_on_disappearance_cannot_remove_base(self):
        base, extra = self.by_id[501], self.by_id[503]
        gone = dict(extra, events=extra["events"] + [dict(ms=60, library="lib-01", state="missing")])
        rows = ea.report([base, gone])
        self.assertEqual(rows[:1], ea.report([base]))
        self.assertEqual(rows[1]["result"], "unknown")
        self.assertEqual(rows[1]["reason"], "listing-missing")

    def test_annotation_and_terminal_sequence_cannot_authorize_completion(self):
        first = self.by_id[501]
        changed = dict(first, expected="cancelled")
        self.assertEqual(ea.report([changed]), ea.report([first]))
        self.assertEqual(ea.report([first, changed]), ea.report([first]))
        events = [dict(ms=n, state=s, library="lib-01")
                  for n, s in enumerate(["listed", "request", "registrationGone", "stable"])]
        self.assertEqual(ea.report([dict(first, expected="complete", events=events)])[0]["result"], "unknown")

    def test_identity_and_location_must_agree(self):
        first = self.by_id[501]
        for case in (dict(first, case="sample-599"), dict(first, game="game-02")):
            self.assertEqual(ea.report([case])[0]["reason"], "unbound-product")
        for number, reason in [(501, "desktop-mismatch"), (503, "parent-mismatch")]:
            case = self.by_id[number]
            events = [dict(e, library="lib-02") for e in case["events"]]
            self.assertEqual(ea.report([dict(case, events=events)])[0]["reason"], reason)

    def test_conflict_cannot_be_resolved_by_order_or_requester_exit(self):
        conflict = self.by_id[510]
        events = [dict(e, ms=n) for n, e in enumerate(reversed(conflict["events"]))]
        self.assertEqual(ea.report([dict(conflict, events=events)]), ea.report([conflict]))
        request = self.by_id[508]
        self.assertEqual(ea.report([dict(request, events=request["events"][:3])])[0]["result"], "unknown")

    def test_move_needs_a_disappearing_old_listing_and_matching_desktop(self):
        move = self.by_id[506]
        events = move["events"]
        for changed in (events[:2] + events[3:], events[:-1], [dict(events[0], library="lib-03")] + events[1:]):
            self.assertEqual(ea.report([dict(move, events=changed)])[0]["result"], "unknown")

    def test_only_synthetic_ea_schema(self):
        for changed in (dict(provider="steam"), dict(origin="lab"), dict(origin="owner"),
                        dict(command="unused"), dict(schema=2)):
            with self.assertRaises(check.Invalid):
                ea.report([dict(self.by_id[501], **changed)])

    def test_no_io_or_action_fields(self):
        snapshot = copy.deepcopy(self.cases)
        with ExitStack() as stack:
            forbidden = [
                stack.enter_context(patch(name, side_effect=AssertionError(name)))
                for name in ("builtins.open", "io.open", "socket.socket", "subprocess.Popen",
                             "os.system", "os.startfile", "os.remove", "os.rename", "os.rmdir")
                if name != "os.startfile" or hasattr(os, "startfile")
            ]
            rows = ea.report(self.cases)
        self.assertEqual(sum(call.call_count for call in forbidden), 0)
        self.assertEqual(self.cases, snapshot)
        for row in rows:
            self.assertEqual(set(row), {"case", "desktop", "result", "reason"})
            for value in row.values():
                self.assertRegex(value, r"^[a-z0-9-]+$")
