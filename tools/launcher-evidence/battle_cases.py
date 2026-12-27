"""Replay the fictional Battle.net controls in memory. No client reader or adapter."""

import json
from pathlib import Path

import check


BRANCH = {"game-71": "live", "game-72": "test"}
LIBRARIES = {"lib-71", "lib-72"}
# These are the only scenarios with independent, simultaneous sibling observations.
PAIRS = {
    "sample-702": ("sample-701", "test", "live", "running"),
    "sample-713": ("sample-714", "live", "test", "cold"),
}
SAMPLES = {f"sample-{n}" for n in range(701, 716)}


def examples():
    """Read only the checked-in, synthetic schema 1 examples."""
    doc = Path(__file__).resolve().parents[2] / "docs" / "launcher-battle.md"
    raw = doc.read_text(encoding="utf-8").split("```json\n", 1)[1].split("\n```", 1)[0].encode()
    return raw


def checked(raw):
    if len(raw) > 8192:
        raise check.Invalid("size")
    count = check.check(raw)
    cases = json.loads(raw)
    if not isinstance(cases, list) or count > 16 or sum(len(c["events"]) for c in cases) > 64:
        raise check.Invalid("cases")
    for case in cases:
        if (case["origin"] != "synthetic" or case["provider"] != "battle"
                or case["case"] not in SAMPLES or case["game"] not in BRANCH
                or case["mode"] not in ("running", "cold", "offline")
                or any(e["library"] not in LIBRARIES for e in case["events"])):
            raise check.Invalid("case.source")
    return {case["case"]: case for case in cases}


def sibling_present(case, cases):
    pair = PAIRS.get(case["case"])
    if not pair:
        return False
    sibling_id, target, sibling, mode = pair
    other = cases.get(sibling_id)
    if not other or other["clientVersion"] != "fixture-1":
        return False
    start, end = case["events"][0], case["events"][-1]
    controls = other["events"]
    return (BRANCH[case["game"]] == target and BRANCH[other["game"]] == sibling
            and case["mode"] == other["mode"] == mode and start["library"] == "lib-71"
            and controls[0]["ms"] <= start["ms"] and controls[-1]["ms"] >= end["ms"]
            and all(e["state"] == "listed" and e["library"] == start["library"] for e in controls))


def classify(case, cases):
    # Identical samples of a state at the same instant carry no additional evidence.
    events = list(dict.fromkeys((e["ms"], e["library"], e["state"]) for e in case["events"]))
    times, places, states = zip(*events)
    ordered = len(set(times)) == len(times)  # Schema 1 already checks nondecreasing time.
    if "unreadable" in states:
        return "unknown", "incomplete-read"
    if "inProgress" in states:
        return "unknown", "partial-update"
    if "timeout" in states:
        return "unknown", "timeout"
    if case["mode"] == "offline":
        if set(states) == {"listed"}:
            return "stillListed", "cached-only"
        return "unknown", "offline"
    if states == ("listed", "moving", "missing", "listed") and ordered:
        if places[0] == places[1] == places[2] != places[3]:
            return "moved", "transfer-witnessed"
    if set(states) == {"listed"}:
        return "stillListed", "ambiguous-location" if len(set(places)) > 1 else "listed"
    if len(set(places)) > 1:
        return "unknown", "conflicting-libraries"
    if not ordered:
        return "unknown", "ambiguous-order"
    if states == ("listed", "request", "cancelled", "listed"):
        return "cancelled", "request-cancelled"
    if "missing" in states:
        return "unknown", "not-visible"
    if "request" in states and (states[-1] == "listed" or states[-2:] == ("listed", "stable")):
        return "stillListed", "listed-again"
    if states in (("listed", "request", "registrationGone", "stable"),
                  ("listed", "request", "childExit", "registrationGone", "stable")):
        if sibling_present(case, cases):
            return "complete", "private-location-stable"
        return "unknown", "missing-control"
    return "unknown", "insufficient-evidence"


def report(raw):
    cases = checked(raw)
    rows = []
    for key, case in sorted(cases.items()):
        last = {}
        if case["clientVersion"] != "fixture-1":
            result, reason = "unknown", "unsupported-version"
        else:
            for event in case["events"]:
                if event["state"] == "listed":
                    last[BRANCH[case["game"]], event["library"]] = event["ms"]
            result, reason = classify(case, cases)
        row = dict(case=key, result=result, reason=reason,
                   lastListed=[dict(branch=b, library=lib, ms=t) for (b, lib), t in sorted(last.items())])
        if key in PAIRS:
            # Only a branch-private registration and location can leave the simulated tree.
            retained = set(BRANCH.values())
            if result == "complete":
                retained.remove(BRANCH[case["game"]])
                row["completedMs"] = case["events"][-1]["ms"]
            row["protected"] = sorted(retained) + ["common-root", "assets", "saves", "settings"]
        rows.append(row)
    return rows


if __name__ == "__main__":
    print(json.dumps(report(examples()), indent=2))
