"""Replay the accepted documentation packet, with a caller-supplied clock only."""

from copy import deepcopy
from itertools import permutations
import unittest

import check
from ubisoft_states import controls, observe, replay


CASES = controls()
RESULTS = ["complete", "complete", "cancelled", "moved", "stillListed", "stillListed",
           "stillListed", "unknown", "unknown", "unknown", "unknown", "unknown"]


def sequence(*states):
    return [dict(ms=i, library="lib-01", state=state) for i, state in enumerate(states)]


def run(case, now=check.MAX_MS, **kwargs):
    return observe(case, now, client_version=case["clientVersion"], game=case["game"], **kwargs)


class UbisoftStatesTest(unittest.TestCase):
    def test_all_twelve_controls_and_every_prefix(self):
        self.assertEqual([case["case"] for case in CASES], [f"sample-{n}" for n in range(301, 313)])
        self.assertEqual([case["expected"] for case in CASES], RESULTS)
        prefixes = premature = 0
        for case, expected in zip(CASES, RESULTS):
            with self.subTest(case=case["case"]):
                original = deepcopy(case)
                events = case["events"]
                for i in range(1, len(events)):
                    prefixes += 1
                    premature += replay(events[:i], events[i - 1]["ms"]) == "complete"
                self.assertEqual(run(case), expected)
                self.assertEqual(run(case, events[-1]["ms"]), expected)
                self.assertEqual(case, original)
        self.assertEqual((prefixes, premature), (47, 0))

    def test_completion_requires_a_later_observation_in_the_requested_library(self):
        for case, end in zip(CASES, (4390, 5090)):
            self.assertEqual(run(case, end - 1), "waiting")
            self.assertEqual(run(case, end), "complete")
            events = case["events"]
            self.assertEqual(replay(events[:-1], check.MAX_MS), "waiting")
            self.assertEqual(replay(events[:-2] + events[-1:], check.MAX_MS), "unknown")
            equal = events[:-1] + [dict(events[-1], ms=events[-2]["ms"])]
            self.assertEqual(replay(equal, end), "unknown")
            for i in (1, -2, -1):
                changed = deepcopy(events)
                changed[i]["library"] = "lib-99"
                self.assertEqual(replay(changed, end), "invalid")
        self.assertEqual(run(CASES[1], 47), "waiting")
        self.assertEqual(run(CASES[1], 2230), "waiting")

    def test_all_retimed_permutations_preserve_required_order(self):
        count = successes = 0
        for states in (("listed", "request", "registrationGone", "stable"),
                       ("listed", "request", "inProgress", "registrationGone", "stable"),
                       ("listed", "request", "childExit", "inProgress", "registrationGone", "stable")):
            for order in permutations(states):
                count += 1
                result = replay(sequence(*order), check.MAX_MS)
                if order[:2] == ("listed", "request") and order[-2:] == ("registrationGone", "stable"):
                    self.assertEqual(result, "complete", order)
                    successes += 1
                else:
                    self.assertIn(result, ("invalid", "unknown"), order)
        self.assertEqual((count, successes), (864, 4))

    def test_repeated_observations_cannot_invent_a_missing_signal_or_retry(self):
        total = 0
        for case, expected in zip(CASES, RESULTS):
            events = case["events"]
            for index, event in enumerate(events):
                total += 1
                doubled = events[:index] + [event] + events[index:]
                result = replay(doubled, check.MAX_MS)
                if event["state"] not in ("listed", "request"):
                    self.assertEqual(result, expected)
                else:
                    self.assertNotEqual(result, "complete")
        self.assertEqual(total, 59)
        first = sequence("listed", "request", "registrationGone")
        self.assertEqual(replay(first + first[-1:], check.MAX_MS), "waiting")
        retry = sequence("listed", "request", "request", "registrationGone", "stable")
        self.assertEqual(replay(retry, check.MAX_MS), "invalid")

    def test_move_reinstall_and_duplicate_targets_block_the_old_attempt(self):
        self.assertEqual(run(CASES[3], 112), "unknown")
        self.assertEqual(run(CASES[3], 2150), "moved")
        for index in (4, 5, 6):
            self.assertEqual(run(CASES[index]), "stillListed")
        events = sequence("listed", "request", "moving", "missing", "listed")
        self.assertEqual(replay(events, check.MAX_MS), "stillListed")
        events[-1]["library"] = "lib-02"
        self.assertEqual(replay(events, check.MAX_MS), "moved")
        transfer = sequence("listed", "request", "moving", "missing", "stable", "listed")
        transfer[-1]["library"] = "lib-02"
        self.assertEqual(replay(transfer, 4), "unknown")
        self.assertEqual(replay(transfer, 5), "moved")
        self.assertEqual(replay(sequence("missing"), 0), "unknown")
        for state in ("moving", "missing", "unreadable", "timeout"):
            events = sequence("listed", "request", state, "registrationGone", "stable")
            self.assertEqual(replay(events, check.MAX_MS), "unknown")

    def test_progress_invalidates_disappearance_and_cancellation_needs_its_own_event(self):
        states = ("listed", "request", "registrationGone", "inProgress")
        self.assertEqual(replay(sequence(*states), 3), "waiting")
        self.assertEqual(replay(sequence(*states, "stable"), 4), "unknown")
        self.assertEqual(replay(sequence(*states, "registrationGone", "stable"), 5), "complete")
        self.assertEqual(run(CASES[2], 569), "waiting")
        self.assertEqual(run(CASES[2], 570), "cancelled")
        self.assertEqual(run(CASES[2], 569, stopped=True), "stopped")
        self.assertEqual(run(CASES[0], stopped=True), "stopped")
        self.assertEqual(replay([], 0), "unknown")
        self.assertEqual(replay(sequence("listed", "request"), check.MAX_MS), "waiting")
        self.assertEqual(replay(sequence("listed", "cancelled"), 1), "invalid")

    def test_client_edition_and_origin_boundaries_and_no_oracle_input(self):
        case = CASES[0]
        self.assertEqual(observe(case, 4390, client_version="fixture-2", game="game-31"), "unknown")
        self.assertEqual(observe(case, 4390, client_version="fixture-1", game="game-32"), "unknown")
        self.assertEqual(run(CASES[10]), "unknown")
        for change in (dict(origin="lab"), dict(origin="owner"), dict(provider="steam")):
            self.assertEqual(run(dict(case, **change)), "informationOnly")
        for mode in ("offline", "standalone"):
            self.assertEqual(run(dict(case, mode=mode)), "unknown")
        for source, expected in zip(CASES, RESULTS):
            no_label = source.copy()
            del no_label["expected"]
            self.assertEqual(run(no_label), expected)
            self.assertEqual(run(dict(source, expected="complete")), expected)

    def test_malformed_events_and_clocks_are_rejected(self):
        events = sequence("listed", "request")
        for bad in (True, 1.0, -1, check.MAX_MS + 1):
            with self.assertRaises(check.Invalid):
                replay(events, bad)
        for data in (events[::-1], events * (check.MAX_EVENTS + 1), None, [{}],
                     [dict(events[0], state="success")], [dict(events[0], ms=True)],
                     [dict(events[0], library="../other")], [dict(events[0], other=1)]):
            with self.assertRaises(check.Invalid):
                replay(data, check.MAX_MS)


if __name__ == "__main__":
    unittest.main()
