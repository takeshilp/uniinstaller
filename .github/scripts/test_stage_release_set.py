"""Stage only the inert offline fixtures used by the independent release checker."""

from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import json
import unittest
from unittest.mock import patch

import stage_release_set as stage
import test_release_set as fixtures


def encoded(record):
    return (json.dumps(record, sort_keys=True, separators=(",", ":")) + "\n").encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


class StagingTest(unittest.TestCase):
    def setUp(self):
        fixture = fixtures.ReleaseSet()
        self.addCleanup(fixture.doCleanups)
        fixture.setUp()
        self.root = fixture.root
        self.source = fixture.directory
        self.output = self.root / "trial"
        self.assets = self.output / "assets"
        self.record = fixture.manifest
        self.expected = sha(encoded(self.record))
        fixture.inventory.rename(self.root / "independent-reference.json")
        self.before = fixture.snapshot()
        self.snapshot = fixture.snapshot

    def invoke(self, action, *, output=None, expected=None, error=None):
        args = [action]
        if action != "verify":
            args.append(str(self.source))
        if action != "digest":
            args += [str(output or self.output), "--expected", expected or self.expected]
        args += ["--version", "1.2.3", "--commit", fixtures.COMMIT,
                 "--platform", "windows-x86_64", "--nsis-id", "42"]
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = stage.main(args)
        self.assertNotIn(fixtures.SIGNATURE, out.getvalue() + err.getvalue())
        self.assertNotIn(str(self.root), out.getvalue() + err.getvalue())
        if error is not None:
            self.assertEqual(code, 1)
            self.assertIn(error, err.getvalue())
            self.assertEqual(out.getvalue(), "")
        else:
            self.assertEqual(code, 0, err.getvalue())
            if action != "digest":
                self.assertIn("structure and SHA-256 only", out.getvalue())
                self.assertIn("unverified", out.getvalue())
        return out.getvalue().strip()

    def test_deterministic_inventory_and_unchanged_sources(self):
        self.assertEqual(self.invoke("digest"), self.expected)
        for folder in (self.output, self.root / "another"):
            self.invoke("stage", output=folder)
            self.invoke("verify", output=folder)
            assets = folder / "assets"
            self.assertEqual({p.name for p in folder.iterdir()}, {"assets", "STRUCTURE-OK"})
            self.assertEqual(list((folder / "STRUCTURE-OK").iterdir()), [])
            self.assertEqual({p.name for p in assets.iterdir()}, {*self.before, "release-set.json"})
            self.assertEqual((assets / "release-set.json").read_bytes(), encoded(self.record))
            for name, (payload, _) in self.before.items():
                self.assertEqual((assets / name).read_bytes(), payload)
                self.assertFalse((assets / name).samefile(self.source / name))
        self.assertEqual(self.snapshot(), self.before)

    def test_one_changed_byte_before_stage_and_after_stage(self):
        for name, (original, _) in self.before.items():
            with self.subTest(source=name):
                path = self.source / name
                changed = bytes([original[0] ^ 1]) + original[1:]
                path.write_bytes(changed)
                self.invoke("stage", error="input differs from baseline")
                self.assertFalse(self.output.exists())
                self.assertEqual(path.read_bytes(), changed)
                path.write_bytes(original)
        self.invoke("stage")
        for path in self.assets.iterdir():
            with self.subTest(output=path.name):
                original = path.read_bytes()
                path.write_bytes(bytes([original[0] ^ 1]) + original[1:])
                self.invoke("verify", error="Local fixture rejected")
                path.write_bytes(original)

    def test_missing_signature_stale_archive_and_unexpected_file(self):
        signature = self.source / fixtures.SIG
        moved = signature.rename(self.root / "removed")
        self.invoke("stage", error="incomplete staging directory")
        moved.rename(signature)
        other = self.source / fixtures.ZIP.replace("1.2.3", "1.2.2")
        other.write_bytes(b"old")
        self.invoke("stage", error="unexpected staging entry")
        other.rename(self.root / "old")
        self.assertFalse(self.output.exists())
        self.assertEqual(self.snapshot(), self.before)

    def test_digest_alone_cannot_bless_bad_metadata_or_corrupt_zip(self):
        for name in (fixtures.LATEST, fixtures.ZIP):
            with self.subTest(name=name):
                path = self.source / name
                original = path.read_bytes()
                path.write_bytes(b"malformed")
                baseline = self.invoke("digest")
                target = self.root / ("trial-" + name)
                self.invoke("stage", output=target, expected=baseline, error="Local fixture rejected")
                self.assertFalse((target / "STRUCTURE-OK").exists())
                path.write_bytes(original)

    def test_no_overwrite_or_nested_output(self):
        self.invoke("stage", output=self.source / "inside", error="separate")
        self.output.mkdir()
        self.invoke("stage", error="occupied output")
        self.assertEqual(list(self.output.iterdir()), [])
        occupied = self.output / "preserve"
        occupied.write_bytes(b"existing")
        self.invoke("stage", error="occupied output")
        self.assertEqual(occupied.read_bytes(), b"existing")
        self.assertEqual(self.snapshot(), self.before)

    def test_links_at_input_and_output_cannot_redirect_a_write(self):
        alias = self.root / "another-name"
        alias.hardlink_to(self.source / fixtures.SETUP)
        self.invoke("stage", error="without links")
        self.assertFalse(self.output.exists())
        alias.unlink()
        sentinel = self.root / "sentinel"
        sentinel.write_bytes(b"existing")
        original = stage.Guard.create

        def collision(guard, path, data):
            path.hardlink_to(sentinel)
            original(guard, path, data)

        with patch.object(stage.Guard, "create", collision):
            self.invoke("stage", error="occupied output")
        self.assertFalse((self.output / "STRUCTURE-OK").exists())
        self.assertEqual(sentinel.read_bytes(), b"existing")
        self.assertEqual(self.snapshot(), self.before)

    def test_interrupted_write_never_finishes_and_retry_cannot_overwrite(self):
        original = stage.Guard.create

        def interrupt(guard, path, data):
            if path.name == "release-set.json":
                with path.open("xb") as stream:
                    stream.write(data[:12])
                raise OSError("simulated interrupted write")
            original(guard, path, data)

        with patch.object(stage.Guard, "create", interrupt):
            self.invoke("stage", error="file access")
        self.assertFalse((self.output / "STRUCTURE-OK").exists())
        self.invoke("verify", error="incomplete")
        self.invoke("stage", error="occupied output")
        self.assertEqual((self.assets / "release-set.json").stat().st_size, 12)
        self.assertEqual(self.snapshot(), self.before)

    def test_swap_between_inventory_and_copy(self):
        original = stage.inventory
        replacement = self.root / "same-bytes"
        replacement.write_bytes(self.before[fixtures.SETUP][0])

        def swap(*args, **kwargs):
            record = original(*args, **kwargs)
            replacement.replace(self.source / fixtures.SETUP)
            return record

        with patch.object(stage, "inventory", swap):
            self.invoke("stage", error="Local fixture rejected")
        self.assertFalse((self.output / "STRUCTURE-OK").exists())
        self.assertEqual((self.source / fixtures.SETUP).read_bytes(), self.before[fixtures.SETUP][0])

    def test_modification_after_validation_cannot_get_a_marker(self):
        original = stage.validate

        def modify(*args, **kwargs):
            original(*args, **kwargs)
            (self.assets / fixtures.SETUP).write_bytes(b"changed after validation")

        with patch.object(stage, "validate", modify):
            self.invoke("stage", error="Local fixture rejected")
        self.assertFalse((self.output / "STRUCTURE-OK").exists())
        self.assertEqual(self.snapshot(), self.before)

    def test_marker_and_rewritten_manifest_cannot_replace_baseline(self):
        self.invoke("stage")
        data = b"different fixture"
        (self.assets / fixtures.SETUP).write_bytes(data)
        self.record["files"][fixtures.SETUP].update(size=len(data), sha256=sha(data))
        (self.assets / "release-set.json").write_bytes(encoded(self.record))
        self.invoke("verify", error="inventory differs from baseline")
        self.assertEqual(self.snapshot(), self.before)


if __name__ == "__main__":
    unittest.main()
