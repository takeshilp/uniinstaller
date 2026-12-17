"""Bind a successful main CI attempt to the Windows test settings of a release.

The only output that can skip tests is confirmed=true. The workflows run Cargo
directly, including when this optional check cannot run.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys


TESTS = "cargo test --workspace --locked --no-fail-fast"
TOOLCHAIN = "Run dtolnay/rust-toolchain@stable"
FLAGS = (
    "RUSTFLAGS", "RUST_TEST_", "RUSTUP_TOOLCHAIN", "RUSTC", "RUSTDOC", "RUST_MIN_STACK",
    "CARGO_BUILD_", "CARGO_PROFILE_", "CARGO_TARGET_", "CARGO_ENCODED_", "CARGO_INCREMENTAL",
    "UNIINSTALLER_",
)


class NoEvidence(Exception):
    """A fixed diagnostic safe to include in a public log."""


def command(*args):
    return subprocess.check_output(args, timeout=20, stderr=subprocess.DEVNULL).decode().strip()


def settings():
    env = os.environ
    sha = env["GITHUB_SHA"]
    if (env["RUNNER_OS"] != "Windows" or env["RUNNER_ARCH"] != "X64"
            or not env["ImageOS"].strip() or not env["ImageVersion"].strip()
            or not re.fullmatch("[0-9a-f]{40}", sha) or command("git", "rev-parse", "HEAD") != sha):
        raise NoEvidence("unexpected checkout or Windows runner")
    rustc, cargo = command("rustc", "-vV"), command("cargo", "-vV")
    if not rustc or not cargo:
        raise NoEvidence("missing toolchain version")
    return {
        "repo": env["GITHUB_REPOSITORY"], "sha": sha, "tests": TESTS,
        "image": [env["ImageOS"], env["ImageVersion"]], "rustc": rustc, "cargo": cargo,
        "flags": {k: v for k, v in env.items() if k.startswith(FLAGS)},
    }


def artifact(config, run_id, attempt):
    # A rerun must never inherit an earlier attempt's evidence. Publish only a digest.
    payload = json.dumps([config, run_id, attempt], sort_keys=True).encode()
    return "windows-tests-" + hashlib.sha256(payload).hexdigest()


def api(path):
    return json.loads(command("gh", "api", path))


def one(response, key):
    if response["total_count"] != 1 or len(response[key]) != 1:
        raise NoEvidence("missing or ambiguous " + key)
    return response[key][0]


def passed(row):
    return row["status"] == "completed" and row["conclusion"] == "success"


def confirmed(config):
    repo, sha = config["repo"], config["sha"]
    root = f"repos/{repo}/actions"
    # Do not filter by success: a pending/failed rerun must not expose an older success.
    query = f"branch=main&event=push&head_sha={sha}&per_page=2"
    run = one(api(f"{root}/workflows/ci.yml/runs?{query}"), "workflow_runs")
    if not (passed(run) and run["path"] == ".github/workflows/ci.yml"
            and run["event"] == "push" and run["head_branch"] == "main" and run["head_sha"] == sha
            and run["repository"]["full_name"] == run["head_repository"]["full_name"] == repo):
        return False

    run_id, attempt = run["id"], run["run_attempt"]
    base = f"{root}/runs/{run_id}"
    job = one(api(f"{base}/attempts/{attempt}/jobs"), "jobs")
    if not (passed(job) and job["name"] == "test" and job["labels"] == ["windows-latest"]
            and job["run_id"] == run_id and job["run_attempt"] == attempt and job["head_sha"] == sha):
        return False
    for name in (TOOLCHAIN, "Run " + TESTS):
        steps = [s for s in job["steps"] if s["name"] == name]
        if len(steps) != 1 or not passed(steps[0]):
            return False

    name = artifact(config, run_id, attempt)
    item = one(api(f"{base}/artifacts?name={name}&per_page=2"), "artifacts")
    if not (item["name"] == name and item["expired"] is False and item["size_in_bytes"] > 0
            and item["workflow_run"]["id"] == run_id and item["workflow_run"]["head_sha"] == sha):
        return False

    # A rerun may have started while we were checking the job and artifact.
    current = api(base)
    if not (passed(current) and current["id"] == run_id and current["run_attempt"] == attempt
            and current["head_sha"] == sha):
        return False
    print(f"Verified Windows CI run {run_id}, attempt {attempt}, commit {sha}")
    return True


def output(line):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        print(line, file=stream)


def main(mode):
    try:
        config = settings()
        if mode == "record":
            name = artifact(config, int(os.environ["GITHUB_RUN_ID"]), int(os.environ["GITHUB_RUN_ATTEMPT"]))
            Path(os.environ["RUNNER_TEMP"], "windows-tests.txt").write_text(name, encoding="ascii")
            output("artifact=" + name)
        elif mode == "check":
            if confirmed(config):
                output("confirmed=true")
            else:
                print("Windows CI does not match. Running the full Rust workspace.")
        else:
            raise ValueError("expected record or check")
    except (NoEvidence, OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        reason = str(error) if isinstance(error, NoEvidence) else type(error).__name__
        print(f"Windows CI evidence unavailable ({reason}). Release keeps the full test step.")


if __name__ == "__main__":
    main(sys.argv[1])
