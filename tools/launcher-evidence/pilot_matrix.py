"""Report the evidence for one launcher and version. Never dispatch a request."""

import hashlib
import json
from pathlib import Path
import re
import stat
import sys

import check


CRITERIA = {
    "identity": ("uniqueGame", "move", "twoLibraries"),
    "request": ("supportedRoute", "cold", "running", "cancel"),
    "outcome": ("completion", "delay", "stopWait", "diskLoss"),
    "preservation": ("sharedParent", "foreignFolder", "launcher", "saves", "unreadableSaves", "cloudSaves"),
}
TIMELINE = {"cold", "running", "completion", "delay", "cancel", "move", "twoLibraries"}

# Only a separate code review of an authorized guest protocol can add a record here.
# Key: (provider, client version, SHA-256 of exact schema 1 bytes). Never load approvals from input.
GUEST_REVIEWS = {}


def observed(cases):
    """Limit what even a reviewed timeline can support. Other controls need the guest protocol."""
    seen = set()
    for case in cases:
        events = case["events"]
        first, last = events[0], events[-1]
        if first["state"] != "listed":
            continue
        states = [event["state"] for event in events]
        expected = case["expected"]
        if expected == "stillListed" and all(state == "listed" for state in states):
            if any(event["library"] != first["library"] and event["ms"] == first["ms"] for event in events):
                seen.add("twoLibraries")
        if expected == "moved" and states == ["listed", "moving", "missing", "listed"]:
            if (all(event["library"] == first["library"] for event in events[:-1])
                    and first["library"] != last["library"] and last["ms"] > first["ms"]):
                seen.add("move")
        if any(event["library"] != first["library"] for event in events) or states.count("request") != 1:
            continue
        if expected == "cancelled" and states == ["listed", "request", "cancelled", "listed"]:
            seen.add("cancel")
        # shortcut: count only the reviewed event shapes, extend after a new client protocol.
        if (expected == "complete" and states[1] == "request"
                and states[-2:] == ["registrationGone", "stable"] and last["ms"] > events[-2]["ms"]
                and all(state in ("childExit", "inProgress") for state in states[2:-2])):
            seen.add("completion")
            if case["mode"] in ("cold", "running"):
                seen.add(case["mode"])
            if any(event["ms"] < events[-2]["ms"] for event in events[2:-2]):
                seen.add("delay")
    return seen


def matrix(provider, version, raw=None):
    if provider not in check.CHOICES["provider"]:
        raise check.Invalid("provider")
    check.label(version, r"[A-Za-z0-9._-]{1,48}", "clientVersion")
    if check.SENSITIVE.search(version):
        raise check.Invalid("clientVersion")
    groups = {name: dict.fromkeys(rows, "unknown") for name, rows in CRITERIA.items()}
    result = dict(provider=provider, clientVersion=version, evidence="none", decision="reportOnly", criteria=groups)
    if raw is None:
        return result

    check.check(raw)
    data = json.loads(raw.decode("utf-8"))
    cases = [case for case in (data if isinstance(data, list) else [data]) if case["provider"] == provider]
    if not cases:
        return result
    if any(case["clientVersion"] != version for case in cases):
        result["evidence"] = "versionMismatch"
        return result

    origins = {case["origin"] for case in cases}
    seen = observed(cases)
    if origins == {"synthetic"}:
        result["evidence"] = "model"
        for rows in groups.values():
            for row in rows.keys() & seen:
                rows[row] = "model"
        return result

    result["evidence"] = "unreviewed"
    if origins != {"lab"}:
        return result
    review = GUEST_REVIEWS.get((provider, version, hashlib.sha256(raw).hexdigest()))
    required = {row for rows in CRITERIA.values() for row in rows}
    if (not isinstance(review, dict) or review.keys() != {"protocolSha256", "route", "checks"}
            or not isinstance(review["protocolSha256"], str)
            or not re.fullmatch("[0-9a-f]{64}", review["protocolSha256"])
            or review["route"] not in ("existing", "pilot")
            or not isinstance(review["checks"], dict) or review["checks"].keys() - required):
        return result

    result.update(evidence="reviewed", protocolSha256=review["protocolSha256"])
    for rows in groups.values():
        for row in rows:
            value = review["checks"].get(row)
            if value is False:
                rows[row] = "failed"
            elif value is True and (row not in TIMELINE or row in seen):
                rows[row] = "confirmed"
    if all(value == "confirmed" for rows in groups.values() for value in rows.values()):
        result["decision"] = "useExisting" if review["route"] == "existing" else "reviewPilot"
    return result


def read_local(path):
    if path.replace("\\", "/").startswith("//"):
        raise check.Invalid("file")
    path = Path(path).absolute()
    for part in (*reversed(path.parents), path):
        info = part.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise check.Invalid("file")
    if not stat.S_ISREG(info.st_mode):
        raise check.Invalid("file")
    with path.open("rb") as source:
        return source.read(check.MAX_BYTES + 1)


def main(args):
    if len(args) not in (2, 3):
        print("Usage: pilot_matrix.py PROVIDER CLIENT_VERSION [LOCAL_OBSERVATIONS]", file=sys.stderr)
        return 2
    try:
        result = matrix(args[0], args[1], read_local(args[2]) if len(args) == 3 else None)
    except check.Invalid as error:
        print(f"Invalid {error}", file=sys.stderr)
        return 1
    except OSError:
        print("Cannot read observations", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
