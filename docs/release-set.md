# Offline release set check

[check_release_set.py](../.github/scripts/check_release_set.py) checks one local directory with Python 3.11 or later.
It uses the standard library, reads the source checkout containing the script and leaves the input untouched.
It does not contact GitHub, follow a URL, launch a package, extract files to disk or use signing credentials.

## Invocation

Run from the intended source checkout. Supply the reviewed source commit, version, platform and the
numeric ID assigned to the exact NSIS asset in the intended repository. Obtain these values independently
of the candidate's JSON. The following PowerShell example uses the **synthetic** ID 42.

```powershell
$commit = git rev-parse HEAD
if ($LASTEXITCODE) { throw "Cannot identify checkout" }
python -I -B .github/scripts/check_release_set.py .\candidate --version 0.15.0 --platform windows-x86_64 --commit $commit --nsis-id 42
if ($LASTEXITCODE) { throw "Release set check failed" }
```

Exit 0 means the local structure and recorded SHA-256 values match. Exit 1 rejects a set, and argument errors
exit 2. A staging tool can import `check_release_set(directory, version, platform, commit, nsis_id)` from the
script with an integer ID. It returns the checked inventory. Treat every exception as a failed check.
Use `asset_names(version)` for the four public names in setup, signature, metadata and portable order, and
`workflow_sha256(root)` for the checkout's workflow digest.

Use a private, quiescent local directory. Its entire content is the four files below plus the local
`release-set.json` inventory. No links, reparse points, subdirectories or extra entries. Only the four
release assets belong on the release page. The inventory is a local input to this prototype.
The [release workflow](../.github/workflows/release.yml) and [publication sequence](development.md#release)
remain unchanged.

## Release evidence

For 0.24.0 and later the setup, detached signature and ZIP start with `Uninstaller_`.
The checker selects one prefix by version, checks the matching Tauri `productName` and keeps
`io.github.takeshilp.uniinstaller` and both executable names fixed. The original filenames
below still apply to the historical set. See [Windows identity](windows-identity.md).

The 0.15.0 release uses the following names and a GitHub **API asset ID** in the updater feed.
The [package lab](../lab/release-packages.ps1) checks the published installer and ZIP separately.

| File for 0.15.0 | Limit | Checks |
| --- | --- | --- |
| `Uniinstaller_0.15.0_x64-setup.exe` | 128 MiB | Nonempty, expected ID, size and digest. NSIS bytes remain opaque. |
| `Uniinstaller_0.15.0_x64-setup.exe.sig` | 4 KiB | One nonempty visible ASCII string, matched exactly in both platform records. |
| `latest.json` | 1 MiB | UTF-8 object with string `version`, `notes`, `pub_date` and object `platforms`. |
| `Uniinstaller_0.15.0_x64_portable.zip` | 128 MiB | Three root entries, bounded decompression and CRC checks. |

The only platform keys are `windows-x86_64` and `windows-x86_64-nsis`. Both must contain exactly
`signature` and `url`. For the example ID the literal URL is
`https://api.github.com/repos/takeshilp/uniinstaller/releases/assets/42`.
Similar repository names, other asset IDs, extra URL parameters and other channels fail the check.
Before a real ID exists the API binding remains unverified. A locally invented ID only exercises the
synthetic path. Never infer an ID from the candidate's URL or claim a verified publication from a fixture.

The source version must match exactly in `package.json`, both root entries of `package-lock.json`,
`src-tauri/tauri.conf.json`, both application manifests (`src-tauri`, `crates/cli`) and the unique
`uniinstaller` and `uni-cli` entries of `Cargo.lock`. The library `uni-core` has its own version.

## Local inventory format

Store UTF-8 JSON up to 16 KiB, with exactly these fields and no duplicate keys. Sizes are integer byte
counts. Supply lower-case hex digests from the independently recorded bytes. Convert a GitHub
`sha256:<hex>` digest to its 64 hex digits. The workflow digest covers `.github/workflows/release.yml`
with CRLF normalized to LF. The commit is a full 40-digit lower-case Git SHA. Placeholders below
are intentionally invalid to prevent treating the example as evidence.

```json
{
  "schema": 1,
  "repository": "takeshilp/uniinstaller",
  "channel": "stable",
  "version": "0.15.0",
  "tag": "v0.15.0",
  "platform": "windows-x86_64",
  "commit": "<source commit>",
  "workflowSha256": "<workflow digest>",
  "files": {
    "Uniinstaller_0.15.0_x64-setup.exe": {"id": 42, "size": 1, "sha256": "<installer digest>"},
    "Uniinstaller_0.15.0_x64-setup.exe.sig": {"size": 1, "sha256": "<signature digest>"},
    "latest.json": {"size": 1, "sha256": "<updater metadata digest>"},
    "Uniinstaller_0.15.0_x64_portable.zip": {"size": 1, "sha256": "<archive digest>"}
  }
}
```

## Portable checks and remaining evidence

The ZIP reader accepts the observed single-disk `Compress-Archive` layout. It bounds the central directory
to 4 KiB, requires three distinct root files and checks local headers against directory entries. It rejects
comments, extra fields, encryption, links, data descriptors, ZIP64 and unsupported compression.
Python's ZIP reader can return short fields when the last directory entry declares more bytes than
are available. The checker compares the raw name, extra field and comment lengths with the allowed
layout. The fixtures corrupt each of those three lengths independently.
Stored and raw Deflate entries must match the declared byte count and CRC, with at most 64 MiB per file.
The `portable` marker must be empty. Both EXE files must have x64 PE32+ executable headers and neither
may name `vcruntime140.dll`. The GUI must have exactly one `__TAURI_BUNDLE_TYPE_VAR_UNK` marker.

A successful check gives no assurance of origin from a self-generated inventory. It cannot establish
the tag target, the build environment, executable behavior or absence of concurrent writers. Compare the
commit and workflow against trusted build evidence. Verify uploaded hashes again after publication.
The normal updater must still authenticate the installer and the transition must be observed separately.
An installed GUI comparison belongs in the isolated lab, where the [bundle marker rule](bugs-lab-scenarios.md)
allows only the unique `UNK` to `NSS` change at its original offset with identical remaining bytes.
The [published package checks](lab.md#published-packages) still apply.

Run the offline fixture suite without writing Python caches.

```powershell
python -B -m unittest discover -s .github/scripts -p 'test_*.py'
```
