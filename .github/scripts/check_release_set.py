"""Read-only local release inventory and package structure checks. No signature verification."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import struct
import sys
import tomllib
import zipfile
import zlib


ROOT = Path(__file__).resolve().parents[2]
PLATFORM = "windows-x86_64"
REPO = "takeshilp/uniinstaller"
INVENTORY = "release-set.json"
MIB = 1024 * 1024
MAX_EXE = 64 * MIB
MEMBERS = {"uni.exe", "uniinstaller.exe", "portable"}


class ReleaseError(ValueError):
    """Report only fixed messages and expected names, never untrusted metadata."""


def require(condition, reason):
    if not condition:
        raise ReleaseError(reason)


def json_object(raw, name):
    def unique(pairs):
        obj = dict(pairs)
        require(len(obj) == len(pairs), f"{name}: duplicate JSON key")
        return obj

    try:
        value = json.loads(raw.decode("utf-8"), object_pairs_hook=unique)
    except (UnicodeError, json.JSONDecodeError, RecursionError):
        raise ReleaseError(f"{name}: invalid UTF-8 JSON") from None
    require(isinstance(value, dict), f"{name}: expected an object")
    return value


def product_name(version):
    part = r"(?:0|[1-9][0-9]{0,8})"
    require(re.fullmatch(rf"{part}\.{part}\.{part}", version), "expected version X.Y.Z")
    return "Uniinstaller" if tuple(map(int, version.split("."))) < (0, 24, 0) else "Uninstaller"


def check_versions(root, version):
    def read(name):
        return json_object((root / name).read_bytes(), name)

    package = read("package.json")
    lock = read("package-lock.json")
    config = read("src-tauri/tauri.conf.json")
    require(package["version"] == version, "package.json: version mismatch")
    require(lock["version"] == version, "package-lock.json: version mismatch")
    require(lock["packages"][""]["version"] == version, "package-lock.json: root package version mismatch")
    require(config["version"] == version, "tauri.conf.json: version mismatch")
    require(config.get("productName") == product_name(version), "tauri.conf.json: product name mismatch")
    require(config.get("identifier") == "io.github.takeshilp.uniinstaller", "tauri.conf.json: installed identity mismatch")

    packages = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    for path, name in (("src-tauri/Cargo.toml", "uniinstaller"), ("crates/cli/Cargo.toml", "uni-cli")):
        app = tomllib.loads((root / path).read_text(encoding="utf-8"))["package"]
        require(app["name"] == name and app["version"] == version, f"{path}: package or version mismatch")
        versions = [item["version"] for item in packages if item["name"] == name]
        require(versions == [version], f"Cargo.lock: expected one matching {name} version")


def workflow_sha256(root):
    # A Windows checkout may use CRLF for the same workflow blob.
    raw = (root / ".github/workflows/release.yml").read_bytes()
    return hashlib.sha256(raw.replace(b"\r\n", b"\n")).hexdigest()


def asset_names(version):
    stem = f"{product_name(version)}_{version}_x64"
    setup = stem + "-setup.exe"
    return setup, setup + ".sig", "latest.json", stem + "_portable.zip"


def check_exe(data, name):
    require(len(data) >= 64 and data[:2] == b"MZ", f"{name}: missing DOS header")
    pe = struct.unpack_from("<I", data, 60)[0]
    require(64 <= pe <= len(data) - 26, f"{name}: invalid PE offset")
    magic, machine, sections, optional, flags, kind = struct.unpack_from("<4sHH12xHHH", data, pe)
    require(magic == b"PE\0\0" and machine == 0x8664 and kind == 0x20B
            and flags & 2 and not flags & 0x2000 and 1 <= sections <= 96
            and optional >= 112 and pe + 24 + optional + 40 * sections <= len(data),
            f"{name}: expected an x64 PE32+ executable")
    require(b"vcruntime140.dll" not in data.lower(), f"{name}: mentions vcruntime140.dll")
    if name == "uniinstaller.exe":
        require(data.count(b"__TAURI_BUNDLE_TYPE_VAR_UNK") == 1, f"{name}: expected one portable Tauri marker")


def zip_payload(raw, entry, end):
    # ZipExtFile truncates output to the advertised size. Bound the inflater itself and require EOF.
    offset = entry.header_offset
    header = struct.unpack_from("<4sH2H4x3I2H", raw, offset)
    name = entry.filename.encode("ascii")
    start = offset + 30 + len(name)
    require(header == (b"PK\x03\x04", entry.extract_version, entry.flag_bits, entry.compress_type,
                       entry.CRC, entry.compress_size, entry.file_size, len(name), 0)
            and raw[offset + 30:start] == name and start + entry.compress_size == end,
            f"{entry.filename}: inconsistent ZIP headers or data length")
    compressed = memoryview(raw)[start:end]
    if entry.compress_type == zipfile.ZIP_DEFLATED:
        stream = zlib.decompressobj(-15)
        data = stream.decompress(compressed, entry.file_size + 1)
        require(stream.eof and not stream.unused_data, f"{entry.filename}: invalid or oversized deflate stream")
    else:
        require(entry.compress_size == entry.file_size, f"{entry.filename}: invalid stored length")
        data = compressed.tobytes()
    require(len(data) == entry.file_size and zlib.crc32(data) == entry.CRC,
            f"{entry.filename}: ZIP size or CRC mismatch")
    return data


def check_zip(raw):
    # shortcut: accept only the small single-disk Compress-Archive profile, review before changing packers.
    try:
        signature, disk, first, count, total, size, offset, comment = struct.unpack_from("<4s4H2IH", raw, -22)
        require(signature == b"PK\x05\x06" and disk == first == comment == 0 and count == total == 3,
                "expected exactly three ZIP entries in a single archive")
        # Bound central directory allocation before ZipFile parses any entries. No ZIP64 locator.
        require(size <= 4096 and offset + size == len(raw) - 22 and raw[-42:-38] != b"PK\x06\x07",
                "invalid or oversized ZIP directory")
        with zipfile.ZipFile(io.BytesIO(raw)) as archive:
            entries = sorted(archive.infolist(), key=lambda item: item.header_offset)
            names = [entry.orig_filename for entry in entries]
            require(len({name.casefold() for name in names}) == len(names), "duplicate ZIP member name")
            require(set(names) == MEMBERS and entries[0].header_offset == 0,
                    "expected only uni.exe, uniinstaller.exe and portable at the ZIP root")
            # ZipFile can silently return short fields at the end of the central directory.
            cursor = offset
            for entry in archive.infolist():
                lengths = struct.unpack_from("<3H", raw, cursor + 28)
                require(lengths == (len(entry.filename), 0, 0), "invalid ZIP directory field lengths")
                cursor += 46 + len(entry.filename)
            require(cursor == offset + size, "inconsistent ZIP directory size")
            for index, entry in enumerate(entries):
                require(entry.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED)
                        and entry.flag_bits in (0, 0x800) and not entry.volume
                        and not entry.external_attr & 0x410
                        and stat.S_IFMT(entry.external_attr >> 16) in (0, stat.S_IFREG),
                        f"{entry.filename}: unsupported ZIP entry or link")
                require(entry.file_size <= MAX_EXE, f"{entry.filename}: ZIP member exceeds size limit")
                end = entries[index + 1].header_offset if index < 2 else offset
                data = zip_payload(raw, entry, end)
                if entry.filename == "portable":
                    require(not data, "portable marker must be empty")
                else:
                    check_exe(data, entry.filename)
    except (zipfile.BadZipFile, struct.error, zlib.error, UnicodeError, NotImplementedError):
        raise ReleaseError("invalid or corrupt portable ZIP") from None


def check_latest(raw, version, nsis_id, signature):
    latest = json_object(raw, "latest.json")
    require(set(latest) == {"version", "notes", "pub_date", "platforms"}
            and isinstance(latest["notes"], str) and isinstance(latest["pub_date"], str),
            "latest.json: unexpected updater fields")
    require(latest["version"] == version, "latest.json: version mismatch")
    platforms = latest["platforms"]
    require(isinstance(platforms, dict) and set(platforms) == {PLATFORM, PLATFORM + "-nsis"},
            "latest.json: expected both Windows x64 platforms")
    expected = f"https://api.github.com/repos/{REPO}/releases/assets/{nsis_id}"
    for key in (PLATFORM, PLATFORM + "-nsis"):
        item = platforms[key]
        require(isinstance(item, dict) and set(item) == {"url", "signature"},
                f"latest.json: unexpected fields for {key}")
        require(item["url"] == expected, f"latest.json: wrong NSIS asset URL for {key}")
        require(item["signature"] == signature, f"latest.json: detached signature mismatch for {key}")


def reparse(info):
    return getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT


def read_asset(directory, name, limit):
    path = directory / name
    before = path.lstat()
    require(stat.S_ISREG(before.st_mode) and not reparse(before) and before.st_nlink == 1,
            f"{name}: expected a regular file without links")
    require(0 < before.st_size <= limit, f"{name}: empty file or size limit exceeded")
    with path.open("rb") as stream:
        require(os.path.samestat(before, os.fstat(stream.fileno())), f"{name}: changed before reading")
        data = stream.read(before.st_size + 1)
    after = path.lstat()
    require(len(data) == before.st_size == after.st_size and os.path.samestat(before, after)
            and before.st_mtime_ns == after.st_mtime_ns, f"{name}: changed while reading")
    return data


def check_release_set(directory, version, platform, commit, nsis_id):
    setup, sig, latest, portable = asset_names(version)
    require(platform == PLATFORM, "unsupported platform")
    require(re.fullmatch("[0-9a-f]{40}", commit), "expected a full source commit SHA")
    require(type(nsis_id) is int and 0 < nsis_id < 2**63, "expected the NSIS asset ID")
    check_versions(ROOT, version)

    directory = Path(directory).absolute()
    require(not directory.anchor.startswith("\\\\"), "expected a local release directory")
    for path in (*reversed(directory.parents), directory):
        info = path.lstat()
        require(stat.S_ISDIR(info.st_mode) and not reparse(info), "expected a directory without links")
    limits = {setup: 128 * MIB, sig: 4096, latest: MIB, portable: 128 * MIB}
    missing = set(limits) | {INVENTORY}
    with os.scandir(directory) as entries:
        for path in entries:
            require(path.name in missing, "unexpected file in release directory")
            missing.remove(path.name)
    require(not missing, "missing release file: " + ", ".join(sorted(missing)))

    inventory = json_object(read_asset(directory, INVENTORY, 16384), INVENTORY)
    expected = dict(schema=1, repository=REPO, channel="stable", tag=f"v{version}", version=version,
                    platform=platform, commit=commit, workflowSha256=workflow_sha256(ROOT))
    require(inventory.keys() == expected.keys() | {"files"}, "unexpected inventory fields")
    for key, value in expected.items():
        require(type(inventory[key]) is type(value) and inventory[key] == value, f"inventory: {key} mismatch")
    files = inventory["files"]
    require(isinstance(files, dict) and files.keys() == limits.keys(), "inventory: wrong release file list")
    for name, limit in limits.items():
        data = read_asset(directory, name, limit)
        asset = files[name]
        fields = {"size", "sha256", "id"} if name == setup else {"size", "sha256"}
        require(isinstance(asset, dict) and asset.keys() == fields, f"{name}: unexpected inventory fields")
        require(type(asset["size"]) is int and asset["size"] == len(data), f"{name}: size mismatch")
        require(asset["sha256"] == hashlib.sha256(data).hexdigest(), f"{name}: SHA-256 mismatch")
        if name == setup:
            require(type(asset["id"]) is int and asset["id"] == nsis_id, "inventory: NSIS asset ID mismatch")
        elif name == sig:
            require(re.fullmatch(rb"[!-~]+", data), "expected a nonempty single-line detached signature")
            signature = data.decode("ascii")
        elif name == latest:
            check_latest(data, version, nsis_id, signature)
        else:
            check_zip(data)
    return inventory


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--version", required=True)
    parser.add_argument("--platform", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--nsis-id", type=int, required=True)
    args = parser.parse_args(argv)
    try:
        check_release_set(**vars(args))
    except ReleaseError as error:
        print(f"Release set rejected: {error}", file=sys.stderr)
        return 1
    except (OSError, KeyError, TypeError, ValueError):
        print("Release set rejected: unreadable files or invalid source metadata", file=sys.stderr)
        return 1
    print("Release structure and inventory SHA-256 values match. Signature authenticity unverified: "
          "the normal updater must verify the installer.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
