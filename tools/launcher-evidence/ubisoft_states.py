"""Pure, synthetic Ubisoft timeline replay. No client or system operations."""

import json
from pathlib import Path
import sys

import check


def replay(events, now_ms, *, stopped=False):
    """Observe one schema 1 event sequence up to the supplied test clock."""
    if type(now_ms) is not int or not 0 <= now_ms <= check.MAX_MS or type(stopped) is not bool:
        raise check.Invalid("clock")
    if not isinstance(events, list) or len(events) > check.MAX_EVENTS:
        raise check.Invalid("events")

    visible = []
    previous = 0
    for event in events:
        check.fields(event, check.EVENT_FIELDS, "event")
        check.label(event["library"], r"lib-[0-9]{1,8}", "library")
        ms = event["ms"]
        if type(ms) is not int or not previous <= ms <= check.MAX_MS or event["state"] not in check.STATES:
            raise check.Invalid("event")
        previous = ms
        if ms <= now_ms and (not visible or event != visible[-1] or event["state"] in ("request", "listed")):
            visible.append(event)

    if stopped:
        return "stopped"
    if not visible or any(e["state"] in ("timeout", "unreadable") for e in visible):
        return "unknown"
    first = visible[0]
    if first["state"] in ("missing", "moving"):
        return "unknown"
    if first["state"] != "listed":
        return "invalid"

    library = first["library"]
    request = gone = None
    moving = missing = False
    result = "stillListed"
    for event in visible[1:]:
        state, ms = event["state"], event["ms"]
        same = event["library"] == library
        if state == "listed":
            if result == "cancelled" and same:
                continue
            # A second listing invalidates this attempt, even if the old folder later settles.
            return "moved" if moving and not same else "stillListed"
        if not same:
            return "invalid"
        if state == "request":
            if request is not None or ms <= first["ms"]:
                return "invalid"
            request = ms
            result = "waiting"
        elif state == "moving":
            moving = True
        elif state == "missing":
            missing = True
        elif request is None:
            return "invalid"
        elif result == "cancelled":
            return "unknown"
        elif state == "cancelled":
            result = "cancelled"
        elif state == "childExit":
            if gone is not None:
                return "invalid"
        elif state == "inProgress":
            if result == "complete":
                return "unknown"
            gone = None
            result = "waiting"
        elif state == "registrationGone":
            if ms <= request:
                return "invalid"
            gone = ms
            result = "waiting"
        elif state == "stable":
            # The old location can settle during a move. Keep watching for the destination.
            if moving or missing:
                continue
            if gone is None or ms <= gone:
                return "unknown"
            result = "complete"
    return "unknown" if moving or missing else result


def observe(case, now_ms, *, client_version, game, stopped=False):
    """Replay one validated synthetic case, never joining attempts or editions."""
    if case["provider"] != "ubisoft" or case["origin"] != "synthetic":
        return "informationOnly"
    if case["clientVersion"] != client_version or case["game"] != game:
        return "unknown"
    result = replay(case["events"], now_ms, stopped=stopped)
    # shortcut: no verified offline or standalone completion signal, revisit with a reviewed guest protocol.
    if result == "complete" and case["mode"] not in ("cold", "running"):
        return "unknown"
    return result


def controls():
    doc = Path(__file__).resolve().parents[2] / "docs" / "launcher-ubisoft.md"
    packet = doc.read_text(encoding="utf-8").split("```json\n", 1)[1].split("\n```", 1)[0].encode()
    check.check(packet)
    return json.loads(packet)


def main():
    cases = controls()
    premature = errors = positives = prefixes = 0
    for case in cases:
        scope = dict(client_version=case["clientVersion"], game=case["game"])
        events = case["events"]
        for length in range(1, len(events)):
            prefixes += 1
            result = observe(dict(case, events=events[:length]), events[length - 1]["ms"], **scope)
            premature += result == "complete"
        result = observe(case, events[-1]["ms"], **scope)
        errors += result != case["expected"]
        positives += result == "complete"
        premature += result == "complete" and case["expected"] != "complete"
        print(f'{case["case"]} at {events[-1]["ms"]} ms: {result}')
    print(f"Synthetic only: {len(cases)} cases, {prefixes} proper prefixes, {positives} completions, "
          f"{premature} premature completions, {errors} outcome mismatches. Real clients: information only.")
    return int(bool(premature or errors))


if __name__ == "__main__":
    sys.exit(main())
