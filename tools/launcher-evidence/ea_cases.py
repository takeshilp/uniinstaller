"""Compare synthetic EA listings with independent desktop controls. No client access."""

import json
from pathlib import Path
from typing import NamedTuple, Optional

import check


class Product(NamedTuple):
    game: str
    slot: str
    parent: Optional[str] = None


# Independent controls from the comparison table, outside schema 1.
FIRST = Product("game-01", "slot-1")
SECOND = Product("game-02", "slot-2")
ADD_ON = Product("game-03", "slot-1", FIRST.game)
DESKTOP = {
    "entry-1": (FIRST.game, "lib-01", FIRST.slot),
    "entry-2": (SECOND.game, "lib-01", SECOND.slot),
}
CONTROLS = {
    "sample-501": (FIRST, "entry-1"),
    "sample-502": (SECOND, "entry-2"),
    "sample-503": (ADD_ON, "absent"),
    "sample-504": (FIRST, "entry-1"),
    "sample-505": (FIRST, "entry-1"),
    "sample-506": (FIRST, "entry-1"),
    "sample-507": (FIRST, "entry-1"),
    "sample-508": (FIRST, "unknown"),
    "sample-509": (FIRST, "gone"),
    "sample-510": (FIRST, "entry-1"),
    "sample-511": (FIRST, "entry-1"),
    "sample-512": (FIRST, "absent"),
}


def examples():
    """Read only the checked-in, synthetic schema 1 examples."""
    doc = Path(__file__).resolve().parents[2] / "docs" / "launcher-ea.md"
    raw = doc.read_text(encoding="utf-8").split("```json\n", 1)[1].split("\n```", 1)[0].encode()
    check.check(raw)
    return json.loads(raw)


def compare(case, product, desktop):
    if case["clientVersion"] != "example-1":
        return "unknown", "unreviewed-version"
    if case["mode"] == "offline":
        return "unknown", "offline"
    events = case["events"]
    states = [e["state"] for e in events]
    libraries = {e["library"] for e in events}
    if "unreadable" in states:
        return "unknown", "update-interrupted" if "inProgress" in states else "unreadable"
    if "timeout" in states:
        return "unknown", "timeout"
    if "registrationGone" in states:
        return "unknown", "lost-registration"
    if states == ["listed", "moving", "missing", "listed"]:
        old = (product.game, events[0]["library"], product.slot)
        if (DESKTOP.get(desktop) == old and len(libraries) == 2
                and len({e["library"] for e in events[:3]}) == 1):
            return "moved", "old-location-stale"
    if len(libraries) > 1:
        return "unknown", "library-conflict"
    if states == ["listed", "request", "cancelled", "listed"]:
        return "cancelled", "request-cancelled"
    if "missing" in states:
        return "unknown", "listing-missing"
    if set(states) != {"listed"}:
        return "unknown", "no-current-evidence"

    location = (events[0]["library"], product.slot)
    if product.parent:
        if (product.parent, *location) in DESKTOP.values():
            return "add-on", "shared-directory"
        return "unknown", "parent-mismatch"
    if DESKTOP.get(desktop) != (product.game, *location):
        return "unknown", "desktop-mismatch"
    return "edition", "desktop-match"


def report(cases):
    """Combine checked observations by sample, never by title, game or directory."""
    unique = {}
    for case in cases:
        check.check_case(case, "case")
        if case["provider"] != "ea" or case["origin"] != "synthetic":
            raise check.Invalid("case.source")
        key = case["case"]
        evidence = {k: v for k, v in case.items() if k != "expected"}
        if unique.setdefault(key, evidence) != evidence:
            unique[key] = None

    rows = []
    for key, case in sorted(unique.items()):
        product, desktop = CONTROLS.get(key, (None, "unknown"))
        if case is None:
            desktop, result, reason = "unknown", "unknown", "conflicting-observations"
        elif not product or case["game"] != product.game:
            desktop, result, reason = "unknown", "unknown", "unbound-product"
        else:
            result, reason = compare(case, product, desktop)
        rows.append(dict(case=key, desktop=desktop, result=result, reason=reason))
    return rows


if __name__ == "__main__":
    print(json.dumps(report(examples()), indent=2))
