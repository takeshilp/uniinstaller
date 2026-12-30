# Windows Installer evidence

What the leftover scan takes from Windows Installer's component registrations: when they are read, which paths are offered, the rule that
keeps shared files, the measurements and the shortcuts. Code: `msi.rs`, section J of `scan.rs`, `ops::begin`.

## Purpose
After a clean msiexec uninstall most registered files are gone (msiexec removes them; what stays is permanent, shared or locked). The value
is in the component **folders** that survive with runtime files (logs, caches, settings). This covers the MSI programs with an empty
InstallLocation, which otherwise get no program-file leftovers. Nothing is ever Safe because of this evidence.

## Capture
- When: `ops::begin`, right before the operation is created, so before the vendor uninstaller can remove the registrations. Every route
  goes through it (the GUI, the elevated helper, batch, the lab). The helper reads the registrations in its own process; the pipe carries
  no manifest. Not at scan (the registrations are gone) and not in previews.
- Which product: `launch.msi_product` only, the product msiexec removes. Forced removal never captures.
- Which registrations: the keys `...\Installer\UserData\<SID>\Components\<component>`, values named with the product's squished code.
  `S-1-5-18` (per-machine, installed with rights): all of them. The current user's SID (per-user, installed without rights): only paths
  inside the user's own profile folder. Other SIDs: none.
- Which values: local file and folder key paths that pass the strict parser (`msi::key_path_strict`): exactly `X:\` and plain names, no
  white space around, no empty, `.` or `..` component, none ending with `.` or a space, no `:` after the drive, none of `* ? " < > | /`, no
  control character, not a drive root, at most 32,767 bytes. Nothing is expanded.
- Deduplicated and sorted by normalised path, at most `msi::MAX_PATHS` = 5,000 (truncation only loses evidence).
- Storage: `Operation.msi` (`MsiManifest { product, paths: [{ path, folder }] }`, `serde(default, skip_serializing_if =
  "Option::is_none")`), no schema bump; manifests of other programs stay byte-identical and older builds ignore the field.
- Downgrade: an older build lists an operation whose plan holds the evidence code `msiComponent` as Broken and cannot restore it. Do not
  rescan or restore such an operation in an older build.
- A failed read at begin leaves `msi: None`: the operation behaves exactly as before this stage. A failed read at scan or apply fails that
  step (fail closed).

## Key path forms
| Form | Meaning | Evidence | Blocking rule |
|---|---|---|---|
| `C:\dir\file` | a registered file | yes | yes |
| `C:\dir\` | a folder component | yes (`folder`) | yes |
| `C?\dir\file` | SharedDLLs-counted file | no | yes, read as `C:\...` |
| `00:`..`03:`, `20:`..`23:` | registry key path: HKCR, HKCU, HKLM, HKU (+20: the 64-bit view) | no | no |
| `<\...`, `>\...`, `>x...` | assembly | no | no |
| empty | not installed locally | no | no |
| UNC, relative, device (`\\?\`) | not a local `X:\` path | no | no (`\\?\X:\...` counts) |

The planner's distribution for the visible programs is in Measurements.

## Candidates (scan section J)
For each manifest entry the scan looks at the registered file (when the key path is a file) and at its component folder (the file's
parent, or the folder key path). Each is offered only if it exists now and:
- is not the confirmed install folder, does not hold it and does not lie inside it (section A covers it);
- lies strictly inside a Program Files or AppData zone and outside every protected tree (the environment's and the real folders).
  Windows folders, Common Files and places outside the zones are never offered or walked for this evidence (stricter than a Blocked row;
  nothing there could be removed anyway);
- a folder is not named like a publisher variant and holds no path candidate of sections A to G, so a vendor folder never swallows a
  precise candidate (a folder that IS such a candidate merges into it);
- once per path.

Cost: a component folder repeats for each of its files, and the zone checks cost about 0.5 ms per path, so each path is filtered once per
kind, the folder comes first, and a file directly in an offered folder is skipped (the nested-path filter would drop it anyway). Without
this the scan with the manifest took up to 9.1 s longer than the same program's preview plus `Live::read`; with it at most 0.6 s. A digest
of every candidate (id, group, target, score, evidence, blocks, preselection) over all manifest scans of the real machine was equal before
and after (271 candidates for the visible programs, 2,372 with the hidden ones).

Only `Target::Path` (file, folder, link): apply, restore and revalidation needed no change. Group: the rule trace candidates use
(`scan::path_group`): a `.lnk` in a Start Menu or directly on a desktop is Shortcuts, inside Program Files or the confirmed folder
ProgramFiles, else Data.

Weight (`EvidenceCode::MsiComponent`): the initial points are a cap, `W_MSI` = 50 for a registered file or a component folder named like
the program, `W_MSI_FOLDER` = 35 for any other component folder. After all evidence is merged the points become
`max(0, cap - the other positive points)`. Invariant (`msi_tops_up_only`): the manifest alone cannot make a row Safe.
D1 still selects eligible rows in both lower tiers. A file or a program-named folder found only this way is Review (50). Any other component folder is Weak (35).
The review group checkbox can clear or reselect eligible visible folders in either tier. A candidate found otherwise is lifted at most to the cap. With a trace,
TraceCreated is other positive evidence, so the trace rules work as before.

## The Windows Installer rule (`msi::Live`)
Applied in `scan::eval_path` to every path candidate of an operation that has a manifest (scan and apply). Never in previews or for other
operations.
- Hits: every registration of every SID whose key path parses loosely (`X:\...`, or `X?\...` read as `X:\...`). A hit whose normalised
  path holds `~` is also added in its canonical form, so 8.3 spellings match; junction and SUBST spellings are not resolved.
- A path is blocked when a hit lies at or below it, or when it is not a folder and its parent is a hit's component folder (it may be an
  unregistered file of that component). The first matching hit gives the reason:
  - ours (`S-1-5-18` or the own SID, and the product itself): `AppStillInstalled` ("Windows Installer still lists the program for ...");
  - permanent (the all-zero client, ours included: the package keeps these on purpose): `SharedWithOtherApp` ("... as a permanent
    component");
  - anything else (another product, or the same product under another user's SID): `SharedWithOtherApp` ("... for another product or
    another user").
- SharedDLLs (both views on the real system): a value name at or below the path is `SharedWithOtherApp`. SharedDLLs only ever adds blocks.
- The registrations and SharedDLLs are read once per scan and once per apply call (`apply`, `apply_seen`, `close_and_retry`); every item
  of that call is checked against that snapshot right before it is acted on.
- Reading shares `msi::registrations` with the forced-removal component check (`force::msi_products`, docs/force.md).
- Speed (roadmap 12, docs/research-results.md section 12): `registrations` lists the SIDs and component keys on the calling thread and reads the values on up to 8 threads in contiguous chunks put together in the
  sequential order (`block` takes the first match, so the order matters; the unit test `registrations_threads_equal_sequential` and the ignored `registrations_real_system` compare 1 thread with 8, 32,534 values on
  the owner's machine: 514-533 ms with one thread, 175-188 ms with eight). A scan with a manifest starts `Live::read` on its own thread before `others` (`scan::prefetch`), so it overlaps the package read.

## Trust
- The `UserData` keys give Administrators and SYSTEM full control and Users read access. That protects the keys, not their content.
- A per-machine package needed rights to register anything. A per-user package is installed without rights and decides what it registers,
  so per-user paths count only inside the user's own profile.
- SharedDLLs is writable by any signed-in user; it can only add blocks.
- The elevated helper captures in its own process, so a client can never send a manifest. A manifest in the user store is read-only to an
  elevated process, like the rest of that store (docs/elevation.md).
- Vendor strings go through the strict parser before they can become candidates; every hard block applies to them at scan and at apply.

## Measurements
Planner's probe, PowerShell, read-only, 2026-11-26, owner's machine, counts only, before any uninstall:
- 25,200 component keys, 25,532 values (3.4 s to read in PowerShell). SIDs under `UserData`: `S-1-5-18` and the user's own.
- Visible list (100-101 programs): 43 with a GUID key name, 20 of them with component registrations; 16 of the 43 without InstallLocation.
- Their 2,777 key paths: 2,424 files, 7 folder components, 134 registry (`02:` 46, `22:` 76, `01:` 6, `21:` 5, `00:` 1), 30 assembly
  forms (`<\` 10, `>\` 10, `>` plus a letter 10), 3 other forms starting with two digits, 179 empty. No `X?\` form at all.
- Outside the program's install folder: 2,137 (all key paths of the 16 programs without InstallLocation count here); of those 9 in
  protected trees (3 under Windows), 43 outside the zones, 7 shared with another client, 0 permanent, 43 missing now.
- Component folders outside the install folders (topmost after merging nested ones, not shared): 25; 6 protected or a root, 7 outside the
  zones, 12 existing, inside a zone, with no other product's key path inside, in 10 programs (before the final skip rules).
- Hidden entries (189; 173 GUID, 159 with registrations): 22,743 key paths; 1,136 topmost component folders, 973 in a zone without
  another product's key path inside (77 programs), 107 with another product's key path inside; 8 permanent key paths outside install folders.
- SharedDLLs: 146 values (64-bit view), 138 (32-bit view): the views differ, both are read.
- ACLs of `UserData`, `UserData\S-1-5-18\Components`, `UserData\<own SID>` and its `Components`: Administrators and SYSTEM full control,
  Users and ALL APPLICATION PACKAGES read, owner SYSTEM.

`real_system_msi_counts` (release, read-only, 2026-11-27; programs still installed, their own `AppStillInstalled` blocks ignored, so "would
offer if left" is what would be offered if the files stayed after the uninstall). It is an upper bound: the rule reports the first hit, so a
candidate whose first hit is the program's own registration counts as offered even when another registration would also block it.

| | visible | with hidden |
|---|---|---|
| programs / removed by msiexec | 100 / 20 | 289 / 179 |
| manifests with at least one path | 16 | 149 |
| paths in total / at most per program | 2,388 / 1,993 | 23,112 / 3,502 |
| folder paths / paths with `~` | 7 / 0 | 21 / 0 |
| largest manifest (pretty JSON) | 282,017 bytes | 599,888 bytes |
| Windows Installer only, would offer: Review files / Review folders / Weak folders | 0 / 5 / 7 | 3 / 5 / 1,016 |
| Windows Installer only, blocked (all `SharedWithOtherApp`) | 0 | 270 |
| offered folders: Program Files / ProgramData / UserProgramFiles / user AppData | 10 / 1 / 1 / 0 | 1,012 / 1 / 4 / 4 |
| of them direct children of a zone root | 2 | 5 |
| existing component folders in a zone: named like the publisher / holding another section's candidate | 1 / 5 | 2 / 5 |
| other candidates the rule blocks (programs) | 0 | 1 (1) |
| `msi::capture` median / max | 471 / 502 ms | 458 / 515 ms |
| `msi::Live::read` median / max | 530 / 550 ms | 520 / 632 ms |
| scan with the manifest, its `Live::read` included: median / max | 651 / 1,189 ms | 634 / 1,967 ms |
| preview of the same programs: median / max | 146 / 679 ms | 132 / 1,396 ms |
| scan minus `Live::read` minus preview: median / max | 0 / 184 ms | 0 / 606 ms |

All listed programs stay under `MAX_PATHS`. The budgets were 3 s for `capture` and for `Live::read`. The large number of Weak folders with
the hidden programs comes from installed SDK and runtime packages: while installed, every component folder exists; after an uninstall only
the folders that survived are offered.

## Lab
Scenario `msi-keep` and rule 23 are described in docs/lab.md. Runs 2026-11-27 (Windows Sandbox, real msiexec): 20261127-020624 (the four MSI
scenarios) and the full run 20261127-021852, 17 PASS.
- `msi-keep`: the manifest held 4 key paths. Windows Installer evidence gave `Lab Keep Data` (the folder kept by a runtime file) at Weak 35; it
  was ticked by the lab's `unblocked` policy, removed and restored. `Lab Permanent Data` (permanent) and `Lab Shared Data` (shared with the
  installed twin) were Blocked `sharedWithOtherApp` and stayed. 0 false deletions.
- `msi-bare-x86` (empty InstallLocation): the program folder is now offered at Review 50 (named like the program) and removed.
- `msi-located` and `force-msi-bare`: unchanged.
Not exercised in the lab: per-user MSI packages, run-from-source entries, SharedDLLs references and Burn bundles.

## MSI table comparison

Roadmap 15, lab rule 50. The question is whether the additional files and registry values described by a package
still exist after its native uninstaller, and who owns them. This is a measurement in Windows Sandbox.
The scan, scoring and operation format are unchanged. The product never opens a package for this check.

Run `powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 -Scenario msi-keep,msi-bare-x86,msi-located`.
Before installation the guest reads the target's **input** MSI in `C:\labbin` via
[Installer.OpenDatabase](https://learn.microsoft.com/en-us/windows/win32/msi/installer-opendatabase) in read-only mode.
It never looks up a cached package or opens the twin's MSI for measurement. `msi-tables.json` contains the product code,
[component](https://learn.microsoft.com/en-us/windows/win32/msi/component-table) ids, directory ids, key files and flags,
[file](https://learn.microsoft.com/en-us/windows/win32/msi/file-table) names and
[registry](https://learn.microsoft.com/en-us/windows/win32/msi/registry-table) addresses. It omits registry data.

The host uses only the captured strings. For the four known WiX directories it derives inventory ids using guest folder
tokens, the target name, component bitness and the long part of a [file name](https://learn.microsoft.com/en-us/windows/win32/msi/filename).
The component key files must match the complete `op-begin.json` file manifest. Every authored target must be new since `s0`
and present at `s1`. The host counts survivors at `s2`, immediately after native removal and **before** cleanup.
The scenario's ownership rules separate controls from the target's own rows. Independent application files and values
created by `after_install` must survive at `s2` and be absent from these three tables. The ordinary rules still check
the controls, removal and restore. See `msiTableCounts` in the scenario result JSON and `msiTables` in the report.

Measured 2026-12-17 in Windows Sandbox, runs `20261217-100040` and `20261217-100554`.
Each pair is the number installed and the number still present after native removal.

| Target | Key files | Extra files | Registry values | Surviving extras owned / controls | Runtime markers outside the tables |
| --- | ---: | ---: | ---: | ---: | ---: |
| `msi-keep` with a shared component and a permanent component | 4 / 2 | 3 / 2 | 4 / 1 | 0 / 3 | 2 |
| `msi-bare-x86` without InstallLocation | 1 / 0 | 1 / 0 | 3 / 0 | 0 / 0 | 5 |
| `msi-located` with InstallLocation | 1 / 0 | 1 / 0 | 3 / 0 | 0 / 0 | 5 |

All three scenarios passed, with zero false deletions and successful restore. Of 15 extra targets the only survivors
were the two companion files and a permanent registry value, all controls. The 12 runtime markers were outside
the tables. The ordinary scan found 11, including the two files in `msi-keep`. The missing x86 per-user tray value
was created at runtime. Reading the package would not have supplied that value. Keep the product on key paths.

The packages exercise file key paths and fixed machine registry addresses only. The comparison cannot resolve arbitrary
directory properties, formatted keys, transforms, patches, features, per-user packages or registry key paths. It does not
measure the cost of reading a real package cache. Repeat with a representative installer in an isolated guest if a missed
leftover is known to be authored outside the current evidence.

### Missing MSI startup target

In `msi-bare-x86` the user Run value `LabMsiBareTray` launches the package's one EXE with `/tray`.
The uninstall removes that EXE. The program did not specify an installation folder, so the ordinary
folder-based scan (section D) has no target. The launcher's name and the component's parent directory
are insufficient to claim ownership of a registry value.

After a native MSI run, with `DirStatus::NotSet`, the same product code as the capture, and no existing
reference target, the scan can now add a `run` entry to [the report](references.md#msi-startup-commands).
It runs **after** candidate construction. It cannot change a folder status, score, checkbox or apply request.
A rejected folder, preview, package, forced target or leftovers-only operation never takes this path.

Rule 51 (`msiRunReport`) requires the exact value and the vanished EXE in the report and rejects even
an unticked candidate for that value. Snapshots `s1` through `s5`, including `s4r`, must agree on type
and contents. The existing measure of removable leftovers counts candidates only.

Guest run `20261217-103851` passed all three MSI scenarios. The x86 review showed four removable
leftovers and exactly one startup reference. All six snapshots kept the same value. The three
surviving table controls in `msi-keep` stayed intact, and every scenario passed restore.

## Shortcuts
Each is a `// shortcut:` comment unless marked "doc only".
1. Only products msiexec removes are captured; Burn bundles and setup.exe wrappers that remove MSI packages are not (`ops.rs`).
2. A failed read at begin leaves the operation without a manifest: no evidence and no rule (`ops.rs`).
3. At most `MAX_PATHS` key paths per product (`msi.rs`).
4. Per-user registrations count only inside the user's own profile; a per-user program that installs elsewhere gets no evidence (`msi.rs`).
5. A component folder of another name that holds an unlisted program or user data is still offered, Weak, pre-ticked like every unblocked row (`scan.rs`).
6. 8.3 spellings (`~`) are resolved, junction and SUBST spellings are not (`msi.rs`).
7. SharedDLLs is unbounded: a huge list slows an elevated scan, it can only add blocks (`msi.rs`).
8. Every scan and apply of an MSI operation reads all registrations (`msi.rs`, together with forced removal, docs/force.md).
9. `W_MSI` and `W_MSI_FOLDER` are not calibrated (`scan.rs`).
10. MSI apps with an empty InstallLocation get program-file leftovers only through component folders (`scan.rs`).
11. The product uses key paths only. Revisit package tables when they could explain a missed owned target outside a component folder.
12. Doc only: registry key paths are not used (msiexec removes its values, vendor keys are found by name).
13. Doc only: the rule runs only for operations with a manifest; widen it once the registration read is cached.
14. Doc only: one read costs 0.5 to 0.7 s in release on this machine (docs/force.md measured 1.8 s for the forced-removal check on
    2026-11-19, 9 to 11 s in a debug build).
15. Doc only: per-user registrations, run-from-source entries and SharedDLLs references are covered by fixtures only, not by a real
    installer.
16. For a missing install directory, only direct Run commands naming a captured EXE are reported. Extend on a documented miss.

## Rejected
- Reading `C:\Windows\Installer\*.msi`. The [input package comparison](#msi-table-comparison) found no extra owned survivors in three fixtures.
- Evidence in previews: about 1.8 s per card in release, and previews would change.
- +100 like a trace near the folder: a surviving component folder holds files msiexec did not install (runtime data, settings, plugins).
- A plain additive weight: name-matched folders would become Safe.
- Review for every component folder: one click on the group checkbox would take a vendor or shared folder.
- The rule for every scan: about 1.8 s per preview.
- Reading on a second thread: the read happens once per scan after an uninstall and once per apply, and a thread in the elevated path adds
  a concurrency risk for little gain; revisit if it gets slow.
