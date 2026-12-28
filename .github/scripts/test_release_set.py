"""Offline tests with inert fixture bytes. The PE headers contain no code."""

from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import zipfile
import zlib

import check_release_set as check


VERSION = "1.2.3"
PLATFORM = "windows-x86_64"
COMMIT = "a" * 40
SETUP = "Uninstaller_1.2.3_x64-setup.exe"
SIG = SETUP + ".sig"
ZIP = "Uninstaller_1.2.3_x64_portable.zip"
LATEST = "latest.json"
URL = "https://api.github.com/repos/takeshilp/uniinstaller/releases/assets/42"
SIGNATURE = "fixture-only-NOT-a-signature"


def pe(machine=0x8664):
    data = bytearray(256)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    struct.pack_into("<4sHH12xHHH", data, 64, b"PE\0\0", machine, 1, 112, 2, 0x20B)
    return bytes(data) + b"__TAURI_BUNDLE_TYPE_VAR_UNK"


def archive(members, method=zipfile.ZIP_DEFLATED):
    result = io.BytesIO()
    with zipfile.ZipFile(result, "w", method) as output:
        for name, data in members.items():
            output.writestr(name, data)
    return result.getvalue()


class ReleaseSet(unittest.TestCase):
    def setUp(self):
        temp = self.enterContext(tempfile.TemporaryDirectory())
        self.root = Path(temp)
        self.directory = self.root / "artifacts"
        self.directory.mkdir()
        self.inventory = self.directory / "release-set.json"
        self.enterContext(patch.object(check, "ROOT", self.root))
        self.sources = {
            "package.json": '{"version":"1.2.3"}',
            "package-lock.json": '{"version":"1.2.3","packages":{"":{"version":"1.2.3"}}}',
            "src-tauri/tauri.conf.json": json.dumps(dict(version=VERSION, productName="Uninstaller",
                                                         identifier="io.github.takeshilp.uniinstaller")),
            "src-tauri/Cargo.toml": '[package]\nname="uniinstaller"\nversion="1.2.3"',
            "crates/cli/Cargo.toml": '[package]\nname="uni-cli"\nversion="1.2.3"',
            "Cargo.lock": '\n'.join(f'[[package]]\nname="{name}"\nversion="{version}"'
                                    for name, version in (("uniinstaller", VERSION), ("uni-cli", VERSION),
                                                          ("uni-core", "0.1.0"))),
            ".github/workflows/release.yml": "fixture\r\n",
        }
        for name, text in self.sources.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(text.encode())
        self.latest = dict(version=VERSION, notes="fixture", pub_date="2026-12-27T00:00:00Z",
                           platforms={key: dict(url=URL, signature=SIGNATURE)
                                      for key in (PLATFORM, PLATFORM + "-nsis")})
        self.members = {"uni.exe": pe(), "uniinstaller.exe": pe(), "portable": b""}
        (self.directory / SETUP).write_bytes(b"inert installer fixture")
        (self.directory / SIG).write_bytes(SIGNATURE.encode())
        (self.directory / LATEST).write_bytes(json.dumps(self.latest).encode())
        (self.directory / ZIP).write_bytes(archive(self.members))
        self.record()

    def record(self):
        files = {}
        for name in (SETUP, SIG, LATEST, ZIP):
            data = (self.directory / name).read_bytes()
            files[name] = dict(size=len(data), sha256=hashlib.sha256(data).hexdigest())
        files[SETUP]["id"] = 42
        self.manifest = dict(schema=1, repository="takeshilp/uniinstaller", channel="stable",
                             tag="v1.2.3", version=VERSION, platform=PLATFORM, commit=COMMIT,
                             workflowSha256=hashlib.sha256(b"fixture\n").hexdigest(), files=files)
        self.inventory.write_bytes(json.dumps(self.manifest).encode())

    def snapshot(self):
        return {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in self.directory.iterdir()}

    def verify(self, error=None, version=VERSION, platform=PLATFORM, asset_id="42"):
        args = [str(self.directory), "--version", version, "--platform", platform,
                "--commit", COMMIT, "--nsis-id", asset_id]
        before = self.snapshot()
        stdout, stderr = io.StringIO(), io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            code = check.main(args)
        self.assertEqual(self.snapshot(), before)
        self.assertNotIn(SIGNATURE, stdout.getvalue() + stderr.getvalue())
        if error:
            self.assertEqual(code, 1)
            self.assertIn(error, stderr.getvalue())
            self.assertEqual(stdout.getvalue(), "")
        else:
            self.assertEqual(code, 0, stderr.getvalue())
            self.assertIn("structure", stdout.getvalue())
            self.assertIn("Signature authenticity unverified", stdout.getvalue())
            self.assertIn("normal updater", stdout.getvalue())

    def replace(self, name, data, error):
        (self.directory / name).write_bytes(data)
        self.record()
        self.verify(error)

    def test_product_name_boundary_and_installed_identity(self):
        for version, product in [("0.15.0", "Uniinstaller"), ("0.23.9", "Uniinstaller"),
                                 ("0.24.0", "Uninstaller"), ("1.0.0", "Uninstaller")]:
            with self.subTest(version=version):
                stem = f"{product}_{version}_x64"
                setup = stem + "-setup.exe"
                self.assertEqual(check.asset_names(version),
                                 (setup, setup + ".sig", "latest.json", stem + "_portable.zip"))
        path = "src-tauri/tauri.conf.json"
        for key, wrong in (("productName", "Uniinstaller"), ("identifier", "io.github.takeshilp.uninstaller")):
            config = json.loads(self.sources[path])
            config[key] = wrong
            (self.root / path).write_text(json.dumps(config), encoding="utf-8")
            self.verify("tauri.conf.json")
        (self.root / path).write_bytes(self.sources[path].encode())
        self.verify()

    def test_complete_set_and_each_missing_file(self):
        self.verify()
        for path in list(self.directory.iterdir()):
            with self.subTest(missing=path.name):
                saved = path.rename(self.root / path.name)
                self.verify("missing release file: " + path.name)
                saved.rename(path)
        (self.directory / "extra.exe").write_bytes(b"fixture")
        self.verify("unexpected file")

    def test_one_changed_byte_per_asset(self):
        for name in self.manifest["files"]:
            with self.subTest(name=name):
                path = self.directory / name
                original = path.read_bytes()
                path.write_bytes(bytes([original[0] ^ 1]) + original[1:])
                self.verify(name + ": SHA-256 mismatch")
                path.write_bytes(original)

    def test_each_of_eight_source_versions_is_independent(self):
        count = 0
        for name, text in self.sources.items():
            position = text.find(VERSION)
            while position != -1:
                with self.subTest(name=name, position=position):
                    path = self.root / name
                    path.write_bytes((text[:position] + "9.9.9" + text[position + len(VERSION):]).encode())
                    self.verify(Path(name).name)
                    path.write_bytes(text.encode())
                    count += 1
                position = text.find(VERSION, position + 1)
        self.assertEqual(count, 8)

    def test_wrong_version_platform_id_and_channel(self):
        self.verify("expected version", version="1.2.3/../other")
        self.verify("unsupported platform", platform="windows-aarch64")
        self.verify("expected the NSIS asset ID", asset_id="0")
        self.verify("NSIS asset ID mismatch", asset_id="43")
        for key, value in dict(schema=True, repository="takeshilp/uniinstaller_other", channel="beta",
                               tag="v1.2.4", version=True, platform="windows-arm64",
                               commit="b" * 40, workflowSha256="0" * 64).items():
            with self.subTest(field=key):
                self.inventory.write_bytes(json.dumps(dict(self.manifest, **{key: value})).encode())
                self.verify(f"inventory: {key} mismatch")

    def test_reject_linked_asset(self):
        (self.root / "another").hardlink_to(self.directory / SETUP)
        self.verify("without links")

    def test_inventory_must_describe_all_files_and_exact_sizes(self):
        self.manifest["files"][SETUP]["size"] += 1
        self.inventory.write_bytes(json.dumps(self.manifest).encode())
        self.verify(SETUP + ": size mismatch")
        del self.manifest["files"][SIG]
        self.inventory.write_bytes(json.dumps(self.manifest).encode())
        self.verify("wrong release file list")

    def test_updater_format_and_detached_signature(self):
        for version in (True, "v1.2.3", "1.2.4"):
            self.replace(LATEST, json.dumps(dict(self.latest, version=version)).encode(), "version mismatch")
        malformed = json.dumps(self.latest).replace('"version":', '"version":"x","version":')
        self.replace(LATEST, malformed.encode(), "duplicate JSON key")
        self.replace(LATEST, b"{", "invalid UTF-8 JSON")
        self.replace(LATEST, json.dumps(dict(self.latest, platforms={})).encode(), "both Windows")
        self.replace(LATEST, json.dumps(dict(self.latest, channel="beta")).encode(), "unexpected updater fields")
        (self.directory / LATEST).write_bytes(json.dumps(self.latest).encode())
        self.replace(SIG, b"", "empty file")
        self.replace(SIG, b"  ", "nonempty single-line")
        self.replace(SIG, b"another", "detached signature mismatch")

    def test_each_updater_entry_must_reference_the_exact_api_asset_and_signature(self):
        for key, item in self.latest["platforms"].items():
            for wrong in (URL + "?tag=v1.2.3", URL + "0", URL.replace("github.com", "github.com.example"),
                          URL.replace("uniinstaller", "uniinstaller_other"), URL.replace("https:", "http:")):
                with self.subTest(key=key, url=wrong), patch.dict(item, url=wrong):
                    self.replace(LATEST, json.dumps(self.latest).encode(), "wrong NSIS asset URL for " + key)
            with patch.dict(item, signature="changed"):
                self.replace(LATEST, json.dumps(self.latest).encode(), "detached signature mismatch for " + key)

    def test_zip_names_marker_and_links(self):
        self.replace(ZIP, archive(dict(self.members, portable=b"1")), "marker must be empty")
        self.replace(ZIP, archive({**self.members, "extra.exe": b""}), "exactly three")
        for wrong in ("UNI.EXE", "../portable", "nested\\portable", "/portable"):
            members = self.members.copy()
            members[wrong] = members.pop("portable")
            with self.subTest(name=wrong):
                self.replace(ZIP, archive(members), "duplicate" if wrong == "UNI.EXE" else "ZIP root")
        link = zipfile.ZipInfo("portable")
        link.external_attr = 0o120777 << 16
        self.replace(ZIP, archive({"uni.exe": pe(), "uniinstaller.exe": pe(), link: b""}), "link")

    def test_zip_crc_budgets_and_inconsistent_headers(self):
        stored = archive(self.members, zipfile.ZIP_STORED)
        self.replace(ZIP, stored.replace(b"MZ", b"NZ", 1), "CRC mismatch")
        self.replace(ZIP, stored[:-3], "three ZIP entries")
        self.replace(ZIP, stored.replace(b"uni.exe", b"UNI.EXE", 1), "inconsistent ZIP headers")
        for field in (28, 30, 32):
            with self.subTest(field=field):
                truncated = bytearray(stored)
                struct.pack_into("<H", truncated, stored.rindex(b"PK\x01\x02") + field, 500)
                self.replace(ZIP, truncated, "invalid ZIP directory field lengths")
        with patch.object(check, "MAX_EXE", 100):
            self.replace(ZIP, archive(self.members), "exceeds size limit")
        # A corrupt archive can advertise the valid CRC and length of just a prefix.
        raw = bytearray(archive(self.members))
        central = raw.index(b"PK\x01\x02")
        for offset, size in ((14, 22), (central + 16, central + 24)):
            struct.pack_into("<I", raw, offset, zlib.crc32(b"MZ"))
            struct.pack_into("<I", raw, size, 2)
        self.replace(ZIP, raw, "oversized deflate")

    def test_each_portable_executable_must_be_x64_and_static_crt(self):
        for name in ("uni.exe", "uniinstaller.exe"):
            for data, error in ((pe(0x14C), "x64"), (pe() + b"VCRUNTIME140.DLL", "vcruntime140.dll"),
                                (b"", "DOS header")):
                with self.subTest(name=name, error=error):
                    self.replace(ZIP, archive({**self.members, name: data}), error)
        self.replace(ZIP, archive({**self.members, "uniinstaller.exe": pe() * 2}), "one portable Tauri marker")


if __name__ == "__main__":
    unittest.main()
