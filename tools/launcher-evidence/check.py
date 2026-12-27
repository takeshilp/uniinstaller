"""Check a local, normalized game observation. Never echo input or infer an outcome."""

import json
import re
import sys


MAX_BYTES = 256 * 1024
MAX_EVENTS = 1024
MAX_MS = 86_400_000
CHOICES = {
    "provider": ("steam", "gog", "ubisoft", "epic", "ea", "battle"),
    "origin": ("synthetic", "lab", "owner"),
    "mode": ("cold", "running", "standalone", "offline"),
    "expected": ("complete", "cancelled", "moved", "unknown", "stillListed"),
}
STATES = ("listed", "request", "childExit", "inProgress", "registrationGone",
          "moving", "stable", "missing", "cancelled", "unreadable", "timeout")
CASE_FIELDS = {"schema", "case", "clientVersion", "game", "events", *CHOICES}
EVENT_FIELDS = {"ms", "library", "state"}
# shortcut: a version-shaped secret can evade marker checks; require manual review until versions come from a trusted source.
SENSITIVE = re.compile(
    r"token|secret|bearer|password|api[_.-]?key|gh[pousr]_|github_pat_|sk-|eyJ[A-Za-z0-9_-]*\.|[0-9]{17,}",
    re.I,
)


class Invalid(Exception):
    """Only trusted field names or fixed diagnostics may leave the checker."""


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise Invalid(key if key in CASE_FIELDS or key in EVENT_FIELDS else "object")
        result[key] = value
    return result


def fields(obj, required, path):
    if not isinstance(obj, dict):
        raise Invalid(path)
    if missing := required - obj.keys():
        raise Invalid(f"{path}.{min(missing)}")
    if obj.keys() != required:
        raise Invalid(f"{path}.fields")


def label(value, pattern, path):
    if not isinstance(value, str) or not re.fullmatch(pattern, value):
        raise Invalid(path)


def check_case(case, path):
    fields(case, CASE_FIELDS, path)
    if type(case["schema"]) is not int or case["schema"] != 1:
        raise Invalid(f"{path}.schema")
    for key, choices in CHOICES.items():
        if case[key] not in choices:
            raise Invalid(f"{path}.{key}")
    label(case["case"], r"sample-[0-9]{1,8}", f"{path}.case")
    label(case["game"], r"game-[0-9]{1,8}", f"{path}.game")
    label(case["clientVersion"], r"[A-Za-z0-9._-]{1,48}", f"{path}.clientVersion")
    if SENSITIVE.search(case["clientVersion"]):
        raise Invalid(f"{path}.clientVersion")

    events = case["events"]
    if not isinstance(events, list) or not 1 <= len(events) <= MAX_EVENTS:
        raise Invalid(f"{path}.events")
    previous = 0
    for i, event in enumerate(events):
        at = f"{path}.events[{i}]"
        fields(event, EVENT_FIELDS, at)
        ms = event["ms"]
        if type(ms) is not int or not previous <= ms <= MAX_MS:
            raise Invalid(f"{at}.ms")
        previous = ms
        label(event["library"], r"lib-[0-9]{1,8}", f"{at}.library")
        if event["state"] not in STATES:
            raise Invalid(f"{at}.state")

    # Guard the annotation only. A hand-off or a missing client cannot establish removal.
    if case["expected"] == "complete" and not corroborated(events):
        raise Invalid(f"{path}.expected")


def corroborated(events):
    library = events[-1]["library"]
    requested = gone = False
    for event in events:
        state = event["state"]
        if state in ("cancelled", "moving", "unreadable", "timeout"):
            return False
        if event["library"] != library:
            if state != "missing":
                return False
            continue
        if state == "request":
            requested, gone = True, False
        elif state == "registrationGone":
            gone = requested
        elif state in ("listed", "inProgress", "missing"):
            gone = False
    return gone and events[-1]["state"] == "stable"


def check(raw):
    if len(raw) > MAX_BYTES:
        raise Invalid("size")
    try:
        data = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    except (ValueError, RecursionError):
        raise Invalid("json") from None
    cases = data if isinstance(data, list) else [data]
    if not cases:
        raise Invalid("cases")
    seen = set()
    total = 0
    for i, case in enumerate(cases):
        path = f"cases[{i}]"
        check_case(case, path)
        if case["case"] in seen:
            raise Invalid(f"{path}.case")
        seen.add(case["case"])
        total += len(case["events"])
        if total > MAX_EVENTS:
            raise Invalid(f"{path}.events")
    return len(cases)


def main():
    if len(sys.argv) != 2 or sys.argv[1].replace("\\", "/").startswith("//"):
        print("Usage: check.py LOCAL_FILE", file=sys.stderr)
        return 2
    try:
        with open(sys.argv[1], "rb") as source:
            count = check(source.read(MAX_BYTES + 1))
    except OSError:
        print("Cannot read input file", file=sys.stderr)
        return 1
    except Invalid as error:
        print(f"Invalid {error}", file=sys.stderr)
        return 1
    print(f"Valid observation records: {count}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
