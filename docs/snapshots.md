# Manual program snapshots

The first part of the [0.20 plan](plan-after-0.15.md#f-compare-installations-without-a-resident-monitor)
is available in the local development tree. A snapshot records registrations visible to the running instance.
It cannot establish what caused a change, what owns a file or whether an uninstaller ran.
For changes made during a particular installation, see [install tracing](tracing.md).

## In the window

Open **Другие инструменты → Снимки программ**. Only **Создать снимок** starts an inventory read.
The first capture opens as a list. A second capture compares the previous snapshot to the new one.
Choose any two saved snapshots, swap them to reverse the comparison, or choose **Без сравнения**
to inspect just the first one. Search by name, version or source. Ctrl+F focuses the search field.
F5 reloads saved snapshots. Leaving the tool discards the view and any late answers.

Expand **Источники** to check counts and coverage. A warning about incomplete sources stays visible
when searching or filtering. A row is descriptive and has no button for running or removing a program.
Captures within one second get distinct labels. The trash button beside a selector asks before deleting
that snapshot. Its confirmation uses the same label. Cancel has initial focus.
This leaves the other snapshots, programs, operation history and backups alone.

## What is captured

The core reads the sources afresh, independent of filters or caches in the main program list.
It does not run package managers, start an installer, read other users' hives or contact the helper.
There is no timer, logon task, upload, automatic expiration or new backup policy.

| Source | Scope and stable identity within it | Fields for comparison |
| --- | --- | --- |
| Uninstall registry | Current user once, local machine 64-bit and 32-bit separately. The key leaf identifies the registration. | Display name, display version and absolute local install location when known. Child entries, updates, hidden and unnamed entries are excluded. |
| Microsoft Store | Current user's visible packages, grouped by family. | Display name, version, full package identity and install root. A versioned WindowsApps package folder is reduced to its parent. |
| Scoop | User and global roots separately, by package directory name. | Name, version from the active manifest and package directory. The changing target of `current` is not the package location. |
| Chocolatey | The selected local root, by package directory name. | Name, version from the package's own nuspec and package directory. |

The same program may have both a registry entry and a package record. Counts describe registrations.
They do not estimate the number of unique programs. Sources are read in sequence, so changes during
a capture may require a new snapshot.

## How to read a difference

Only two complete observations of a source can produce differences. The following rules apply in either direction.

| Observation | Result |
| --- | --- |
| A source is absent from both reads | Undetected on both sides. No differences. |
| A source appeared, vanished, failed or was read only in part | Unknown for that source. Omit its rows from all comparison counts, including the unchanged count. Single-snapshot inspection still shows readable rows. |
| Store returns no packages at all, even before filtering | Treat the provider as unavailable. A successful read containing only hidden packages can legitimately give zero visible rows. |
| One registration with the same identity on each side | Compare known versions and locations. A change to both counts once and matches both filters. A version change can also be a downgrade. |
| Missing comparison field, changed metadata, competing matches or same name with different identities | Explain the ambiguity. Do not select a twin by order or infer that one package replaced another. Identical groups count as unchanged. |
| An unmatched record on one side of a complete pair | Added to the later selection or missing from it. Neither result proves installation or removal. |

If no source is comparable, the window says that changes are unknown. Healthy sources remain usable
when another source fails. A known version or location change can still be shown when a different
optional field is missing.

## Local files

`crates/core/src/snapshots/` owns schema 1. Each file in `<data_dir>\snapshots` belongs to the current
instance's store. Its name is `inventory-<createdMs>-<count>-<gaps>-<digest>.json`. Only names are
needed to list summaries. Inspection validates the schema, all seven source records, bounds and content
digest. A damaged or replaced file is rejected. Publication uses a new file without overwriting an
existing one. Forgetting a snapshot validates and deletes the same file through one exclusive handle.

The file contains the capture time, source status, names, versions and SHA-256 fingerprints of matching
identities, package names and normalized local locations. There are no separate fields for account names,
raw registry keys, raw paths, uninstall commands, publishers, icons, settings or backup contents.
Names and version strings are supplied by software and may themselves be sensitive. The digests allow
matching and corruption detection. They provide no secrecy or proof of authenticity. Keep these files private.

The client receives only summaries, source counts, display labels, versions and explanations from the
four `snapshot_*` commands. It cannot provide a destination path or turn a comparison into an operation.
See [limits](shortcuts-reports.md#manual-program-snapshots) for size and manager read budgets.

## Checks

Run only with the synthetic Rust fixtures and the [mock window](ui-mocks.md).

```powershell
cargo test --locked -p uni-core --lib snapshots::
cargo test --locked -p uni-core --test snapshots
python -B tools/ui-harness/selftest.py snapshot20sb snapshot20emptysb snapshot20latesb snapshot20unknownsb snapshot20samesb
```

Local verification on 2026-12-20 passed 9 module tests, 5 integration tests and 3 adjacent tests of
the package reader. The five snapshot scenarios passed 51 UI assertions at the normal size and at
720 by 496. Navigation, keyboard and export scenarios brought the normal-size run to 133 assertions.
Clippy passed for the core, snapshot integration test and Tauri application. Light, dark and Windows
contrast layouts were checked in the headless harness.

The 5,000-package test covers failure, an empty reply, a truncated list and a missing provider in both
directions. The independent registry update remains visible. Other fixtures cover additions, omissions,
version and location changes, ambiguous twins, missing metadata, a malformed registry value, lost and
redirected manager roots, minimal serialization, incomplete and oversized files, altered contents, links
and confirmed deletion. The window also rendered a pair of serialized Rust fixtures with an escaped
display name, a simultaneous version and location change, and an unavailable Store in both directions.
These checks use invented data. A live inventory, real install or uninstall and release packaging are outside
this local verification.

On 2026-12-26 a sixth integration test exercised a controlled lifecycle in the fixture. The same key
was added, updated and moved. Two replacement keys with that name gave one ambiguous group. A lost
package source produced no missing programs. Removing both fixture keys restored the initial inventory.
In a seeded Tauri window, two consecutive captures each contained 19 registrations and no differences.
The [private report](diagnostics.md) reuses source totals without saving or reading snapshot files.
