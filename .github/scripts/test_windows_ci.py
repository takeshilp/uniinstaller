"""Offline release checks. No token, GitHub write, package launch or installation."""

from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import windows_ci as ci


SHA = "a" * 40
REPO = "example/app"
ROOT = f"repos/{REPO}/actions"
RUN = f"{ROOT}/runs/42"
QUERY = f"{ROOT}/workflows/ci.yml/runs?branch=main&event=push&head_sha={SHA}&per_page=2"
JOBS = f"{RUN}/attempts/2/jobs"
SUCCESS = dict(status="completed", conclusion="success")


def page(key, row):
    return {"total_count": 1, key: [row]}


class WindowsCI(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.out = Path(temp.name, "output")
        env = dict(GITHUB_REPOSITORY=REPO, GITHUB_SHA=SHA, GITHUB_OUTPUT=str(self.out),
                   GITHUB_RUN_ID="42", GITHUB_RUN_ATTEMPT="2", RUNNER_TEMP=temp.name,
                   RUNNER_OS="Windows", RUNNER_ARCH="X64", ImageOS="win25", ImageVersion="123.4")
        self.enterContext(patch.dict(os.environ, env, clear=True))
        self.versions = {("git", "rev-parse", "HEAD"): SHA, ("rustc", "-vV"): "rustc-a",
                         ("cargo", "-vV"): "cargo-a"}
        self.enterContext(patch.object(ci, "command", side_effect=lambda *args: self.versions[args]))
        self.enterContext(redirect_stdout(io.StringIO()))
        ci.main("record")
        name = Path(temp.name, "windows-tests.txt").read_text()
        self.assertRegex(name, r"^windows-tests-[0-9a-f]{64}$")
        self.assertEqual(self.out.read_text(), "artifact=" + name + "\n")
        # A release has its own run and attempt. The evidence belongs to the CI attempt.
        os.environ.update(GITHUB_RUN_ID="88", GITHUB_RUN_ATTEMPT="1")
        self.run = dict(SUCCESS, id=42, run_attempt=2, path=".github/workflows/ci.yml",
                        event="push", head_branch="main", head_sha=SHA,
                        repository=dict(full_name=REPO), head_repository=dict(full_name=REPO))
        self.job = dict(SUCCESS, name="test", run_id=42, run_attempt=2,
                        labels=["windows-latest"], head_sha=SHA,
                        steps=[dict(SUCCESS, name=ci.TOOLCHAIN), dict(SUCCESS, name="Run " + ci.TESTS)])
        self.item = dict(name=name, expired=False, size_in_bytes=180, workflow_run=dict(id=42, head_sha=SHA))
        self.artifacts = f"{RUN}/artifacts?name={name}&per_page=2"
        self.data = {QUERY: page("workflow_runs", self.run), JOBS: page("jobs", self.job),
                     self.artifacts: page("artifacts", self.item), RUN: self.run.copy()}
        self.api = self.enterContext(patch.object(ci, "api", side_effect=self.data.__getitem__))

    def verify(self, expected=False):
        self.out.write_text("")
        ci.main("check")
        self.assertEqual(self.out.read_text(), "confirmed=true\n" if expected else "")

    def test_only_complete_match_is_accepted(self):
        self.verify(True)
        self.assertEqual([x.args[0] for x in self.api.call_args_list], [QUERY, JOBS, self.artifacts, RUN])

    def test_wrong_workflow_repository_sha_or_attempt(self):
        for row, changes in [
            (self.run, dict(event="pull_request", head_branch="topic", head_sha="b" * 40,
                            path=".github/workflows/other.yml", repository=dict(full_name="another/app"),
                            head_repository=dict(full_name="fork/app"), conclusion="failure", status="queued")),
            (self.job, dict(name="lint", run_attempt=1, run_id=41, head_sha="b" * 40, labels=["ubuntu-latest"],
                            status="in_progress", conclusion="skipped")),
            (self.item, dict(expired=True, name="old", size_in_bytes=0, workflow_run=dict(id=41, head_sha=SHA))),
            (self.data[RUN], dict(run_attempt=3, conclusion="cancelled", status="in_progress")),
        ]:
            for field, value in changes.items():
                with self.subTest(field=field, value=value), patch.dict(row, {field: value}):
                    self.verify()

    def test_steps_must_run_successfully(self):
        for step in self.job["steps"]:
            for name, value in [("name", "Run cargo test -p uni-cli"), ("status", "queued"),
                                ("conclusion", "skipped"), ("conclusion", "failure")]:
                with self.subTest(step=step["name"], field=name), patch.dict(step, {name: value}):
                    self.verify()
        with patch.dict(self.job, steps=[]):
            self.verify()

    def test_image_flags_toolchain_and_checkout_must_match(self):
        for key in ["ImageVersion", "ImageOS", "RUNNER_OS", "RUNNER_ARCH", "RUSTFLAGS", "CARGO_BUILD_TARGET",
                    "CARGO_PROFILE_TEST_OPT_LEVEL", "RUST_TEST_THREADS", "UNIINSTALLER_SANDBOX"]:
            with self.subTest(key=key), patch.dict(os.environ, {key: "changed"}):
                self.verify()
        for key in self.versions.copy():
            with self.subTest(key=key), patch.dict(self.versions, {key: "changed"}):
                self.verify()
        with patch.dict(os.environ):
            del os.environ["ImageVersion"]
            self.verify()

    def test_older_attempt_cannot_supply_evidence_for_rerun(self):
        for row in [self.run, self.job, self.data[RUN]]:
            row["run_attempt"] = 3
        self.data[f"{RUN}/attempts/3/jobs"] = self.data[JOBS]
        self.verify()
        name = ci.artifact(ci.settings(), 42, 3)
        self.api.assert_called_with(f"{RUN}/artifacts?name={name}&per_page=2")

    def test_no_evidence_on_errors_empty_ambiguous_or_partial_responses(self):
        for path in [QUERY, JOBS, self.artifacts, RUN]:
            bad_pages = [{}, None, {"total_count": 0}]
            if path != RUN:
                bad_pages.append(dict(self.data[path], total_count=2))
            for bad in bad_pages:
                with self.subTest(path=path, response=bad), patch.dict(self.data, {path: bad}):
                    self.verify()
        for error in (OSError(), subprocess.CalledProcessError(1, ["gh", "api"]),
                      subprocess.TimeoutExpired("gh", 20), ValueError("invalid JSON")):
            self.api.side_effect = error
            self.verify()

    def test_record_cannot_publish_incomplete_settings(self):
        self.out.write_text("")
        with patch.dict(os.environ, ImageOS=""):
            ci.main("record")
        self.assertEqual(self.out.read_text(), "")

    def test_workflows_keep_the_same_unconditional_ci_and_full_fallback(self):
        workflows = Path(__file__).resolve().parents[1] / "workflows"
        main, release = ((workflows / f"{n}.yml").read_text(encoding="utf-8") for n in ("ci", "release"))
        self.assertIn("      - run: " + ci.TESTS + "\n", main)
        self.assertLess(main.index(ci.TESTS), main.index("windows_ci.py record"))
        self.assertIn("      - if: steps.ci.outcome != 'success' || steps.ci.outputs.confirmed != 'true'\n"
                      "        run: " + ci.TESTS + "\n", release)
        self.assertLess(release.index("windows_ci.py check"), release.index(ci.TESTS))
        self.assertLess(release.index(ci.TESTS), release.index("cargo build --release"))
        for workflow in [main, release]:
            self.assertIn("runs-on: windows-latest", workflow)
            self.assertIn("uses: " + ci.TOOLCHAIN.removeprefix("Run "), workflow)


if __name__ == "__main__":
    unittest.main()
