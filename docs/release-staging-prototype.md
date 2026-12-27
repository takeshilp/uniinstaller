# Local release staging prototype

[stage_release_set.py](../.github/scripts/stage_release_set.py) makes a local copy for structural tests.
It uses the [offline checker](release-set.md) and never signs, downloads, uploads or launches a package.
The [production workflow](../.github/workflows/release.yml) is unchanged.

## Trial in a private directory

Use Python 3.13 on Windows in an isolated checkout. The operator supplies a private, local, stable
working directory. Keep other writers out. Prepare exactly the four inert files named in the
[release contract](release-set.md#release-evidence) in a dedicated input directory. Do not include
the inventory there. Both updater URLs in the fixture use the same synthetic NSIS asset ID.
The example uses 42. There is no request to GitHub and no evidence that this ID exists.

The destination's parent must already exist outside the input. The destination itself must be new.
Choose a new name even after a failed attempt. The tool neither removes partial data nor replaces
anything from an earlier attempt.

```powershell
$commit = git rev-parse HEAD
if ($LASTEXITCODE) { throw "Cannot identify checkout" }
$tool = '.github/scripts/stage_release_set.py'
$settings = @('--version', '0.15.0', '--platform', 'windows-x86_64', '--commit', $commit, '--nsis-id', '42')
$expected = python -I -B $tool digest .\fixtures @settings
if ($LASTEXITCODE) { throw "Inventory failed" }
python -I -B $tool stage .\fixtures .\trial-01 --expected $expected @settings
if ($LASTEXITCODE) { throw "Staging failed" }
```

The digest step records what the fixture contains before staging. It writes one SHA-256 value to
standard output and a scope notice to standard error. Keep the digest independently of the copy.
If a baseline already exists, use it directly. Regenerating a digest from suspect files would hide
a change to an opaque installer. A self-generated baseline cannot attest to the original build.

When consuming the result later, supply the **original** expected digest and settings.

```powershell
python -I -B $tool verify .\trial-01 --expected $expected @settings
if ($LASTEXITCODE) { throw "Local set is incomplete or changed" }
```

Only a successful `verify` establishes current local readiness. Exit 0 means the selected step
succeeded. Exit 1 rejects the attempt and exit 2 indicates incorrect usage. No output includes
signature contents or a key. The only materials read from the package set are the four artifacts
and the generated inventory.

## Staging and failure semantics

1. Inspect only the four exact names. Reject unexpected entries, hard links, reparse points, missing
   files and invalid sizes. Read the bounded inputs and create the [inventory](release-set.md#local-inventory-format)
   with version, tag, repository, channel, platform, source commit, workflow digest, NSIS ID, byte
   counts and SHA-256 values. Sort JSON keys recursively, omit inter-field whitespace and terminate
   the ASCII representation with one LF. No timestamp or local path enters the digest.
2. Compare the inventory with the original baseline before creating the destination. On Windows,
   keep handles open through the final check. Deny rename on the directories and deny modification
   and replacement of input and finished files. Compare identities, sizes and times throughout.
3. Create a fresh directory and an `assets` child. Copy each artifact once using exclusive creation.
   Check its digest during the copy, flush the file and verify that the name still identifies the
   written file. Write `assets/release-set.json` the same way.
4. Run the independent release checker on `assets`. Require the exact canonical inventory bytes,
   the original digest, unchanged file identities and the expected contents of both directories.
   Only then create the empty `STRUCTURE-OK` directory in the trial root in one exclusive operation.
5. The final set has exactly two entries, `assets` and `STRUCTURE-OK`. The latter records completion
   of this attempt. It can outlive subsequent damage. Verification checks the whole set again and
   rejects a missing, nonempty or redirected marker, an edited inventory or any changed asset.

The handle protections described above are Windows-specific. Metadata snapshots alone cannot exclude
races with hostile local writers. This prototype assumes a private trial directory and controlled source
checkout. It provides no power-loss transaction or public release lock.

## Comparison with the current release process

| Point | Current release | Local prototype and unresolved evidence |
| --- | --- | --- |
| Source and tests | The tag starts the workflow. Audit and exact Windows CI evidence or the full test suite precede packaging. | The operator supplies the SHA. A local digest cannot prove tag ownership, CI success or build provenance. |
| Installer and feed | Tauri builds the signed NSIS installer and publishes the release with updater metadata. | A fixture represents the installer, detached signature and metadata. The real API ID becomes available only after upload. Binding that ID to the intended asset needs separate authorized evidence. |
| Portable ZIP | The workflow adds the ZIP after the release is public and appends its hash to the release text. | The ZIP must be present before the local copy can pass. Interrupted writes cannot complete that copy. This does not establish draft visibility or atomic public access. |
| Verification | The ordinary updater verifies the signature. The [published-package lab](lab.md#published-packages) checks downloaded packages separately. | Local checks cover structure and byte equality. Signing, upgrade, visibility and post-download checks remain separate. |

## Offline test protocol

Run `python -B -m unittest discover -s .github/scripts -p 'test_*.py'` from the checkout.
The [staging tests](../.github/scripts/test_stage_release_set.py) use inert fixtures. Compare two
fresh outputs byte for byte. Remove the detached signature, add a stale ZIP and change each input
before staging. Interrupt the inventory write, attempt an occupied destination, substitute a hard
link and replace an input with identical bytes during the copy. No failed attempt may create the
completion marker. Alter each output in turn, then replace the installer and rewrite its inventory.
Verification must reject both the changed bytes and the new digest. The input files stay untouched.

Withdrawing the prototype leaves the independent checker and the [existing release procedure](development.md#release)
intact. A change to draft publication requires separate approval and an isolated visibility trial.
