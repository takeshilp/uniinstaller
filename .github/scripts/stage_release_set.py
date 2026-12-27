"""Stage local Windows release fixtures. No signing, package execution or publication."""

import argparse
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys

if __name__ == "__main__" and sys.flags.isolated:
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_release_set as check
from check_release_set import require


if os.name == "nt":
    import ctypes
    from ctypes.wintypes import DWORD, HANDLE, LPCWSTR

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    open_handle = kernel.CreateFileW
    open_handle.argtypes = (LPCWSTR, DWORD, DWORD, HANDLE, DWORD, DWORD, HANDLE)
    open_handle.restype = HANDLE
    kernel.CloseHandle.argtypes = (HANDLE,)


ASSETS = "assets"
MARKER = "STRUCTURE-OK"


def stamp(path, directory):
    info = path.lstat()
    require(not check.reparse(info), "unexpected reparse point")
    if directory:
        require(stat.S_ISDIR(info.st_mode), "expected an ordinary directory")
        return info.st_dev, info.st_ino
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "expected a regular file without links")
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


class Guard(ExitStack):
    """Keep inputs and written files pinned through the final validation."""

    def __init__(self):
        super().__init__()
        self.stamps = {}

    def pin(self, path, directory=False):
        before = stamp(path, directory)
        # shortcut: only Windows pins handles, add equivalent locks before staging on another OS.
        if os.name == "nt":
            # Share reads only on files. Deny rename on all ancestors and open the reparse object itself.
            flags = 0x00200000 | (0x02000000 if directory else 0)  # OPEN_REPARSE_POINT, BACKUP_SEMANTICS
            handle = open_handle(str(path), 0x80 if directory else 0x80000000,
                                 3 if directory else 1, None, 3, flags, None)
            if handle == HANDLE(-1).value:
                raise ctypes.WinError(ctypes.get_last_error())
            self.callback(kernel.CloseHandle, handle)
        require(stamp(path, directory) == before, "file or directory changed while opening")
        self.stamps[path] = (directory, before)
        return before

    def folder(self, path):
        path = Path(path).absolute()
        require(not path.anchor.startswith("\\\\") and ".." not in path.parts, "expected a local directory")
        for part in (*reversed(path.parents), path):
            if part not in self.stamps:
                self.pin(part, directory=True)
        return path

    def check(self):
        for path, (directory, before) in self.stamps.items():
            require(stamp(path, directory) == before, "file or directory changed during staging")

    def create(self, path, data):
        with path.open("xb") as stream:
            require(stream.write(data) == len(data), "short write")
            stream.flush()
            os.fsync(stream.fileno())
            written = os.fstat(stream.fileno())
        require(self.pin(path)[:2] == (written.st_dev, written.st_ino), "output replaced after write")


def exact_names(directory, expected):
    missing = set(expected)
    with os.scandir(directory) as entries:
        for entry in entries:
            require(entry.name in missing, "unexpected staging entry")
            missing.remove(entry.name)
    require(not missing, "incomplete staging directory")


def canonical(record):
    return (json.dumps(record, sort_keys=True, separators=(",", ":")) + "\n").encode("ascii")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def inventory(guard, source, version, platform, commit, nsis_id):
    require(platform == check.PLATFORM and re.fullmatch("[0-9a-f]{40}", commit), "invalid platform or commit")
    require(type(nsis_id) is int and 0 < nsis_id < 2**63, "expected the fixture NSIS asset ID")
    names = check.asset_names(version)
    source = guard.folder(source)
    exact_names(source, names)
    for name in names:
        guard.pin(source / name)
    files = {}
    for name, limit in zip(names, (128 * check.MIB, 4096, check.MIB, 128 * check.MIB), strict=True):
        data = check.read_asset(source, name, limit)
        files[name] = dict(size=len(data), sha256=digest(data))
    files[names[0]]["id"] = nsis_id
    exact_names(source, names)
    guard.check()
    return dict(schema=1, repository=check.REPO, channel="stable", version=version, tag=f"v{version}",
                platform=platform, commit=commit, workflowSha256=check.workflow_sha256(check.ROOT), files=files)


def validate(assets, expected, **settings):
    record = check.check_release_set(assets, **settings)
    data = check.read_asset(assets, check.INVENTORY, 16384)
    require(data == canonical(record) and digest(data) == expected, "staged inventory differs from baseline")


def stage(source, destination, expected, **settings):
    with Guard() as guard:
        source = guard.folder(source)
        record = inventory(guard, source, **settings)
        encoded = canonical(record)
        require(digest(encoded) == expected, "input differs from baseline")

        destination = Path(destination).absolute()
        parent = guard.folder(destination.parent)
        require(destination.name and destination.name != ".." and not source.samefile(parent),
                "output must be separate from input")
        destination.mkdir(mode=0o700)
        guard.pin(destination, directory=True)
        assets = destination / ASSETS
        assets.mkdir(mode=0o700)
        guard.pin(assets, directory=True)
        for name, item in record["files"].items():
            data = check.read_asset(source, name, item["size"])
            require(digest(data) == item["sha256"], "input changed during copy")
            guard.create(assets / name, data)
        guard.create(assets / check.INVENTORY, encoded)

        validate(assets, expected, **settings)
        exact_names(source, record["files"])
        exact_names(destination, {ASSETS})
        exact_names(assets, {*record["files"], check.INVENTORY})
        guard.check()
        # Exclusive mkdir has no partially written marker. A marker alone never establishes readiness.
        (destination / MARKER).mkdir(mode=0o700)


def verify(destination, expected, **settings):
    with Guard() as guard:
        destination = guard.folder(destination)
        exact_names(destination, {ASSETS, MARKER})
        marker = guard.folder(destination / MARKER)
        exact_names(marker, ())
        assets = guard.folder(destination / ASSETS)
        names = (*check.asset_names(settings["version"]), check.INVENTORY)
        exact_names(assets, names)
        for name in names:
            guard.pin(assets / name)
        validate(assets, expected, **settings)
        exact_names(assets, names)
        exact_names(marker, ())
        exact_names(destination, {ASSETS, MARKER})
        guard.check()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="action", required=True)
    for action in ("digest", "stage", "verify"):
        command = modes.add_parser(action)
        if action != "verify":
            command.add_argument("source", type=Path)
        if action != "digest":
            command.add_argument("destination", type=Path)
            command.add_argument("--expected", required=True)
        command.add_argument("--version", required=True)
        command.add_argument("--platform", required=True)
        command.add_argument("--commit", required=True)
        command.add_argument("--nsis-id", type=int, required=True)
    args = vars(parser.parse_args(argv))
    action = args.pop("action")
    try:
        if action == "digest":
            with Guard() as guard:
                value = digest(canonical(inventory(guard, **args)))
            print("Local fixture inventory only. No authenticity check.", file=sys.stderr)
            print(value)
            return 0
        if action == "stage":
            stage(**args)
        else:
            verify(**args)
    except check.ReleaseError as error:
        print(f"Local fixture rejected: {error}", file=sys.stderr)
        return 1
    except (OSError, KeyError, TypeError, ValueError):
        print("Local fixture rejected: file access, occupied output or invalid source metadata", file=sys.stderr)
        return 1
    print("Local structure and SHA-256 only. Signature authenticity and publication unverified.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
