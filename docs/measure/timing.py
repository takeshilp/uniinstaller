"""Time the release CLI's list and three previews twice. No writes, cache flushes or reboot."""
import argparse
import ctypes
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

CLI = Path(__file__).resolve().parents[2] / "target" / "release" / "uni.exe"


def invoke(*args):
    start = time.perf_counter_ns()
    try:
        proc = subprocess.run([CLI, *args], stdin=subprocess.DEVNULL, capture_output=True, timeout=120)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise ValueError(f"{args[0]} could not run ({type(exc).__name__})") from None
    ms = round((time.perf_counter_ns() - start) / 1_000_000, 2)
    if proc.returncode:
        raise ValueError(f"{args[0]} exited with code {proc.returncode}")
    return ms, proc.stdout


def sample(listing, chosen):
    ids = []
    for line in listing.decode("utf-8").splitlines():
        fields = line.split("\t")
        if len(fields) >= 4 and re.fullmatch(r"HK(?:CU|LM)(?:32|64):.+", fields[0]):
            ids.append(fields[0])
    ids.sort(key=str.casefold)
    if len(ids) < 3:
        raise ValueError("the list needs at least three desktop programs")
    selected = list(chosen) if chosen else [ids[0], ids[len(ids) // 2], ids[-1]]
    if len(selected) != 3 or len(set(map(str.casefold, selected))) != 3 or any(ids.count(app) != 1 for app in selected):
        raise ValueError("choose three distinct desktop ids from this build's list")
    return selected


def preview(data, app):
    plan = json.loads(data)
    if (not isinstance(plan, dict) or plan.get("dryRun") is not True or plan.get("appId") != app
            or not isinstance(plan.get("candidates"), list) or plan.get("packagesUnread") or plan.get("managersUnread")):
        raise ValueError("unexpected or incomplete preview")
    # Ignore timestamps. Check the user-visible choices before comparing two durations.
    choices = {c["id"]: (c["score"], c["tier"], c["selected"], c["blocks"]) for c in plan["candidates"]}
    if len(choices) != len(plan["candidates"]):
        raise ValueError("duplicate candidate in preview")
    return choices


def measure(run, chosen):
    list_ms, data = run("list")
    ids = sample(data, chosen)
    passes = []
    for _ in range(2):
        results = []
        for app in ids:
            elapsed, raw = run("plan", app)
            results.append((elapsed, preview(raw, app)))
        passes.append(results)
    rows = []
    for i, app in enumerate(ids):
        (first, before), (again, after) = (p[i] for p in passes)
        if before != after:
            raise ValueError(f"preview {i + 1} changed between passes")
        rows.append({"sample": hashlib.sha256(app.encode()).hexdigest()[:12], "candidates": len(before),
                     "firstMs": first, "repeatMs": again})
    return {"listMs": list_ms, "previews": rows}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ids", nargs=3, help="three exact desktop ids from a previous list, in measurement order")
    args = parser.parse_args()
    if sys.platform != "win32" or "UNIINSTALLER_SANDBOX" in os.environ or "UNIINSTALLER_LAB" in os.environ:
        parser.error("use an ordinary Windows session outside the fixture and lab")
    uptime = ctypes.windll.kernel32.GetTickCount64
    uptime.restype = ctypes.c_uint64
    started = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
    age = uptime() // 1000
    try:
        result = measure(invoke, args.ids)
        # Read the binary only after the timed part to avoid warming it.
        result.update(startedUtc=started, uptimeSeconds=age, cliSha256=hashlib.sha256(CLI.read_bytes()).hexdigest())
    except (ValueError, KeyError, TypeError, OSError) as exc:
        print(f"Timing unavailable: {exc}", file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
