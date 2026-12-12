# Research: faster and better leftover detection (2026-11-26)

What was looked at, what was measured, what to build, what to reject. Stages 1 (speed), 2 (handle-based moves), 3 (MSI manifest evidence, docs/msi.md) and 5 (reference scanners, report only, docs/references.md) are done, see sections 9 and 10;
nothing else here is implemented yet.

## Method
- Read-only measurements on the owner's machine (Windows 11, build 26300), release build, warm cache: a throwaway benchmark outside the repo that links
  `uni-core`; phase timings came from a copy of `uni-core` with timers added. Nothing was uninstalled, changed or elevated.
- RedirectionGuard was tried in the benchmark process on its own temporary files.
- Web and GitHub: searches plus primary pages. Claims marked "unverified" were not confirmed at a primary source.

## 1. Where the time goes today
`ops::preview` for the 100 listed programs: **71-86 s in total, median 0.9-1.0 s, p90 1.1-1.3 s, max 4.4-6.6 s** (`list_apps` is only 15 ms).
Shares from one instrumented run (71 s):

| Phase of `scan::scan` | Time | Share | Cause |
|---|---|---|---|
| C. shortcuts (`links_into`) | 27.3 s | 38% | every scan resolves every `.lnk`, and `shortcuts::resolve` starts and stops COM for each one |
| H. services and tasks | 20.4 s | 29% | enumerated again on every scan; **tasks take 305 ms, services 25 ms** (202 tasks, 882 services) |
| G onwards (candidate evaluation; the label is the last section header before it) | 11.3 s | 16% | folder walks (`paths::walk`) and the per-candidate rules; not split further |
| other programs' anchors (`anchors_of`, `find_anchor`) | 9.0 s | 13% | path canonicalisation for every other program, every scan |
| everything else | < 0.2 s | | |

### Shortcuts: measured fix
155 links: resolving as today took 414-502 ms; with one `ComGuard` held around the loop **60-63 ms, identical targets** (two rounds).

### Folder walk: measured
`paths::walk` calls `fs::symlink_metadata` for every entry, which opens every file. Windows already returns attributes, size and times with the
directory listing (`DirEntry::metadata`).

| Root (files) | today | today, 8 threads | listing metadata | listing, 8 threads |
|---|---|---|---|---|
| Program Files (31k) | 1.08-1.20 s | 0.26 s | 0.15 s | 0.03 s |
| Program Files (x86) (32k) | 1.51 s | not measured | 0.18 s | 0.04 s |
| LocalAppData (214k) | 10.0-11.3 s | 2.7 s (16 threads: 2.4 s) | 2.8 s | 0.68 s |

Listing metadata is **not** a drop-in replacement:
- Directory sizes differ for about 30% of directories: an opened directory reports its index size, a listing reports 0. `walk` adds `len()` for
  directories too, so today's "size" includes index sizes (11 MB too much under Program Files). Counting file bytes only would be more correct.
- NTFS updates the listing copy lazily, and only through the link that was used to write
  ([Old New Thing](https://devblogs.microsoft.com/oldnewthing/20111226-00/?p=8813),
  [MS-FSA](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fsa/2362e698-410d-42db-8475-6123d88b3263)). Measured: 0 stale files in both
  Program Files; in LocalAppData 4 stale sizes and 9 stale times out of 163,360 files.
- The walk feeds the fingerprint that revalidation compares before an item is moved. A stale entry could hide a change. Rule: **fingerprints keep
  opening every file** (parallel threads give 3.7-4x with the same data); listing metadata is acceptable only for sizes that are display only.

### Expected result (an estimate, not measured)
Held COM guard, tasks read on a second thread: a single preview from about 0.9 s to about 0.4-0.5 s. A request that previews many programs (batch)
reusing links, tasks and services: 100 previews from 71-86 s to about 15-20 s.

**Cache rule:** a snapshot lives for one request only, never across an uninstaller run or an apply. `apply` keeps reading the live system.

## 2. Safety: junction planting against elevated cleanup
The most relevant news. In 2026 uninstallers were patched for deleting through a planted junction while elevated: CCleaner
([CVE-2026-12410](https://www.zerodayinitiative.com/advisories/ZDI-26-565/)) and Okta Verify
([CVE-2026-78622](https://trust.okta.com/security-advisories/improper-link-resolution-in-okta-verify-for-windows-uninstaller-data-removal-cve-2026-78622))
(search summaries; the advisories themselves were not read). We refuse aliased paths and revalidate, but `docs/elevation.md` shortcut 10
(path-based moves, a TOCTOU window) is the same class.

**RedirectionGuard** is a Windows 11 process mitigation: an opted-in process does not follow junctions made by non-administrators
([MSRC](https://www.microsoft.com/en-us/msrc/blog/2025/06/redirectionguard-mitigating-unsafe-junction-traversal-in-windows),
[API](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-process-mitigation-redirection-trust-policy)).
Call: `SetProcessMitigationPolicy(ProcessRedirectionTrustPolicy = 16, {EnforceRedirectionTrust = 1}, 4)`.

**Measured here** (unelevated process, a junction made with `mklink /J` without rights): before the call, reading through it, listing it and renaming
a file out through it all worked; after the call **all three failed with os error 448** (`ERROR_UNTRUSTED_MOUNT_POINT`); removing the junction itself
still worked.

Limits: not hard links and not documented for symbolic links; junctions made by administrators, or made before the mitigation existed, are trusted;
the minimum build is not documented (Windows 10 behaviour not tested: treat a failed call as "not available"); not measured: restore, the quarantine,
the COM servers we call, child processes. A user's own junctions (a moved folder) would fail closed; we already refuse aliased paths.
Inno Setup has its own `ufRedirectionGuard` uninstall flag, so installers adopt it too.

**Decision (stage 2):** the three destructive file operations (the apply's move, the restore, the removal of emptied folders) work on handles. That
closes the class for every link type, a real folder put in place included, on every Windows build and in every process, with ordinary tests that run
in CI. RedirectionGuard is deferred to stage 2b: it covers only new junctions made without rights, and as a process-wide switch it makes every read
that fails with 448 look like "absent" to rules that must not weaken (section 7, row 2b).

## 3. Better evidence: the installer's own file list
Today evidence is heuristic unless the install was traced. Two installer types keep an exact list. On this machine, of 100 listed programs **43 have an
MSI product code and 10 an Inno-style uninstaller** (`unins0*`); 48 have an install folder.

The list must be read **before** the native uninstaller runs (it removes it). After it, anything from the list that still exists is a near-certain
leftover, including files outside the install folder that no name rule finds.

- **MSI.** `force.rs` already reads `Installer\UserData\<sid>\Components` (25,087 keys, 1.8 s in release on this machine): the key paths per product,
  including which components other products share (those stay blocked). Component key paths are one file or value per component, not every file; the
  full list needs the cached package's `File`, `Registry` and `Component` tables
  ([MsiOpenDatabase](https://learn.microsoft.com/windows/win32/api/msiquery/nf-msiquery-msiopendatabasew)). Start with key paths; measure how much
  the tables add before reading them. Never touch the cached package.
- **Inno Setup `unins000.dat`.** Format read from the source
  ([Setup.UninstallLog.pas](https://github.com/jrsoftware/issrc/blob/main/Projects/Src/Setup.UninstallLog.pas)): a packed header (`ID` is a 64-byte
  field "Inno Setup Uninstall Log (b)" or "... (b) 64-bit", then `AppId`, `AppName`, `Version` at most 1055, `NumRecs`, `EndOffset`, flags, CRC32),
  payload in chunks of at most 4096 bytes each with size, inverted size and CRC32, records of `type u16, extra u32, size u32, data`, strings with a
  length prefix (UTF-16 when the 32-bit length is negative). Useful records: delete file `0x81`/`0x82` (shortcuts too) and the registry records
  `0x86`-`0x89` (values read from that source file; the 64-byte `ID` texts from `Shared.Struct.pas`). There is no record type for shortcuts. About
  200-400 lines; a test with real logs decides.
  **The log is untrusted input** (CRC32 proves nothing, per-user installs keep it user-writable): our own parser with caps and bounds checks;
  never execute or follow anything in it (run, INI, shared-count, registration records are ignored); entries are only *evidence* for candidates that
  still pass every hard block; it may raise preselection only when the file's ACL lets administrators alone write it, and for paths in or near the
  confirmed folder. License: Inno Setup's own permissive licence; we write our own code from the format.
- NSIS keeps no log. Existing C# readers (CollapseLauncher/InnoSetupLogParser, isulr; both WTFPL) are references only.

## 4. Places we do not look
Bulk Crap Uninstaller (Apache-2.0, [repository](https://github.com/BCUninstaller/Bulk-Crap-Uninstaller), file names read, scanner bodies not) has
scanners for COM, firewall rules, event log sources, file associations and RegisteredApplications, AppCompat flags, UserAssist, audio policy,
tracing keys and installer folders.

**Measured here:** references into the 48 install folders, read from the registry in 0.34 s in total. **41 of 48 programs have at least one.**
A substring match, so an upper bound before our anchor rules.

| Place | References | Programs | Verdict |
|---|---|---|---|
| firewall rules | 74 | 24 | add: real, and they stay open rules for a missing exe. Remove through `INetFwPolicy2`, not the registry (unverified that registry edits are picked up) |
| file and protocol handlers (`Classes\<ProgID>\shell\open\command`) | 299 | 21 | add: a visible leftover ("Open with"). Needs care with shared ProgIDs and `UserChoice` |
| AppCompat flags (`Layers`, `Compatibility Assistant\Store`) | 32 | 23 | cheap, harmless values, low user value |
| COM servers (`CLSID\...\InprocServer32`, `LocalServer32`) | 41 | 9 | report only first: shared COM servers are the classic way to break other programs |
| event log sources | 7 | 3 | report only first |

All use the evidence we already trust (a reference into the confirmed folder). Each removable type needs a new allowed registry shape with backup and
restore, and a lab scenario. Ship them **report only first** (as for other users' profiles), then make one type removable at a time.

BCU's confidence score is a sum of small weights with Sift4 name similarity. We should not take fuzzy matching: it trades precision for recall, and
precision is our rule.

Re-measured with the product's anchor rules and parsed paths: docs/references.md.

## 5. Dependencies
- `tauri` 2.12.6: patched for [GHSA-w28w-mhc8-qvjv](https://github.com/tauri-apps/tauri/security/advisories/GHSA-w28w-mhc8-qvjv) (fixed in 2.11.6)
  and [GHSA-7gmj-67g7-phm9](https://github.com/tauri-apps/tauri/security/advisories/GHSA-7gmj-67g7-phm9) (2.11.1).
- `tauri-plugin-fs` 2.7.1 (patched from 2.5.2); the window has no fs permission.
- `npm audit`: 0 findings. `cargo audit` is not installed here and was not run. A search also named updater and CSP advisories
  (CVE-2026-95624, CVE-2026-95626); their GitHub pages returned 404: **unverified**.
- Add `cargo audit` to the release workflow.

## 6. Rejected
| Idea | Why not |
|---|---|
| Reading the MFT or USN journal ([ntfs-reader](https://crates.io/crates/ntfs-reader), [usn-journal-rs](https://github.com/wangfu91/usn-journal-rs)) | needs administrator rights (the window has none), reads the whole volume past file permissions, and parses raw NTFS in an elevated process. It pays off for whole-disk search; we walk only candidate folders, and the trace capture already takes 1.8 s |
| `jwalk` or another walking crate | about 60 lines of `std` threads gave the measured speed-up; jwalk was reported (2021) to query metadata twice (unverified today). Re-evaluated 2026-12-12: section 13, still rejected |
| Everything SDK | a third-party service and binary as a dependency. Re-evaluated 2026-12-12: section 13, still rejected |
| `winapp2.ini` rules | licence unclear (a mirror says it has no explicit licence, another source says CC-BY-SA 4.0); rules target caches, not evidence that a program owns something. Re-evaluated 2026-12-12: section 13, licence is CC BY-SA 4.0, still rejected |
| cleaning UserAssist, MuiCache, BAM wholesale | usage history, not leftovers; removing it wipes traces and gains the user nothing. Revisited 2026-12-09: values naming a removed file of an uninstalled program are offered one by one, opt-in, never preselected (docs/usage-traces.md); BAM stays out (section 13: unreadable from the window) |
| fuzzy name matching | more false positives. Re-evaluated 2026-12-12: section 13, the deterministic look-alike forms are built as a report, edit-distance matching stays rejected |
| vendor "leftover count" benchmarks | the two found contradict each other and come from a competing vendor's blog |

## 7. Plan, in order of value for risk
Since 2026-12-04 the stages skipped or not built here (2b, 4, 5c, the next kinds of stage 6) are back on the list: see docs/roadmap.md.

Each stage is a separate branch with its own planner run; the preview dump (`real_system_preview_dump`) is the safety net: stages 1 and 2 must leave
it identical except where stated.

| # | Stage | Done when | Risk |
|---|---|---|---|
| 1 | **Speed, same results:** hold COM in `links_into`; read tasks on a second thread; walk with threads, still opening every file; a per-request snapshot (links, tasks, services, anchors inputs) for many previews | dump identical; a single preview and 100 previews timed before and after; the walk gives equal `Walk` values (including the truncation case: define it for parallel order) | low; the snapshot must never outlive a request |
| 2 | **Handle-based move, restore and folder removal** (done, section 10) | a folder or link swapped in after the checks redirects nothing; error statuses unchanged; dump identical; full lab passes | high: the core destructive primitives change |
| 2b | **Built 2026-12-12 (roadmap 9, docs/redirection-guard.md); the `childRead` condition changed: children DO inherit the guard (measured), so it is an INFO measurement and the design keeps every program the user's out of the guarded processes.** Low value after stage 2 against about 12 read sites to change and a crate-wide ban on `Path::exists` (the real count was 100+ sites, all in the site table). **RedirectionGuard** in the helper and `uni-lab` only, as defence in depth. Never the elevated window or the window without rights: they start uninstallers, traced installers, the file dialog, icons and WebView2, and under the guard anything behind a user's junction stops working | see the conditions below the table | low value after stage 2; high if a read that fails with 448 weakens a rule |
| 3 | **MSI manifest evidence** (component key paths read before the uninstaller, stored in the operation) (done, docs/msi.md) | fixtures plus a lab MSI that leaves a file outside its folder; shared components stay blocked; count of new findings reported | medium: new evidence, never a new block bypass |
| 4 | **Inno log evidence: skipped after measuring, see section 11** | parser tests with real logs and hostile ones (truncated, huge, bad lengths, paths outside); lab Inno scenario | medium-high: untrusted input in the elevated path; ask for the critic |
| 5 | **New reference scanners, report only** (firewall, handlers, AppCompat, COM, event sources) | shown in the review, never candidates; real-machine counts | low (report only) |
| 5b | **"Who references this file", report only** (section 8; added at the owner's request; done without the signature check, docs/who-references.md; the signature is stage 5c) | fixtures per source; a snapshot proves nothing was changed; the file is never run or loaded | low (read only) |
| 6 | Make them removable one type at a time: handler shells first, HKCU only (done, docs/handlers.md; more measured value and less risk than the firewall, but mostly invisible); HKLM shells and the firewall next | per type: blocks, backup, restore, lab | high per type |

Conditions for 2b, all required:
- the link resolver is a pure, unit-tested function: a target only when `is_local_abs`, paths with `.` or `..` refused (448), 63 links (the OS limit);
  an elevated process never opens a root-relative (`\RPC Control\...`), UNC or `\\?\GLOBALROOT` target;
- "cannot look" counts as present for every existence check, `is_file` included, or the docs say exactly where it does not;
- `clippy.toml` `disallowed-methods` for `Path::{exists, is_file, is_dir, try_exists}` and `fs::canonicalize` in `uni-core` (allowed with a reason on
  store, sandbox and `data_volume` paths), and fixtures for App Paths, a service image and a task action reached through a junction;
- the guarded child test also measures a child started by an elevated guarded process (`guard-probe` field `childRead`, FAIL on 448); **built as an INFO measurement: a child inherits the guard (it reads 448 too), so the helper starts no program of the user's and `RmRestart` is skipped (docs/redirection-guard.md)**;
- the read sites that treat an error as absent, which would weaken a rule: `safety::canon_if_exists`, the data dirs in `scan::anchors_of`, the closure
  in `command::parse_uninstall`, `inventory::entry_state`, the AppStillInstalled check of the scan, `safety::program_protected`,
  `sysobj::service_binary`, two sites in `env::Folders::build`, the TargetMissing evidence in `scan.rs`, `ops::target_exists`, the Missing branch of
  the restore. Restart Manager calls run in-process (paths are canonical there). A guarded preview dump needs `--exact`. That the policy can never be
  turned off again is unverified (verified 2026-12-12: turning it off gives error 5, `tests/guard.rs`).

Separately and small (both done 2026-12-04): count file bytes only in sizes (the shown size only; the fingerprint keeps folder index sizes, so
plans made by older builds still compare equal); add `cargo audit` to the release workflow (the first run found `cookie` 0.18.2 and `url` 2.5.8,
both updated by patch versions).

## 8. Stage 5b: who references this file (report only)
Use case: an antivirus reported a file; the user pastes its path and sees what in the system points at it, before and after the antivirus cleans it.
**This is not malware removal** and the screen must say so: the past cannot be reconstructed, and no references does not mean the computer is clean.

- **Input:** a text field for a pasted path (quotes trimmed), or a file dialog. One local absolute path to a file or folder; network paths are refused.
  A path that no longer exists is still searched for (references to a quarantined file are the point). Protected folders are allowed: nothing is changed.
- **Looks at:** Run and RunOnce, Startup folders and shortcuts, services (image and `ServiceDll`), scheduled tasks **including arguments** (and decoded
  PowerShell `-EncodedCommand`), the stage 5 places (firewall, handlers, COM, event sources, AppCompat), `Image File Execution Options` and Winlogon
  values, WMI permanent event subscriptions, running processes with that image. A source that cannot be read (rights) is listed as **not checked**,
  never as "nothing found". Whether WMI subscriptions need rights is not checked yet.
- **About the file:** SHA-256, size, times, Authenticode signature (no network revocation check). The hash can be copied; **nothing is uploaded or
  looked up online.**
- **Safety:** the file is never run, loaded or parsed beyond hashing and signature verification (no icon or version-resource extraction); every string
  from the system is untrusted and escaped in the window; no remove, kill or quarantine button in this stage.
- **Not covered, said in the UI:** injected code, drivers and rootkits, browser extensions, `hosts` and proxy settings, other users, indirect launches
  (a script that builds the path at run time), copies under other names.

Built: docs/who-references.md; the signature check moved to an opt-in stage 5c, which the owner postponed (2026-12-02: not now).

## 9. Stage 1 done: speed, same results (2026-11-26)
Every step was compared with a worktree of the harness commit, run back to back: the preview dump and the walk digest of
`real_system_preview_timing` were identical. Times: release build, warm cache, the second of two alternating runs (base, new, base, new).

| Step | Dry runs of 100 programs: total / median / p90 / max | Walks of the Program Files child folders |
|---|---|---|
| before | 75.6 s / 957 ms / 1166 ms / 4599 ms | 3003 ms |
| 1. one COM apartment for all links in `links_into` | 52.5 s / 589 ms / 800 ms / 4211 ms | 3039 ms |
| 2. scheduled tasks read on a second thread (started once the install folder is known, joined at section H) | 47.7 s / 505 ms / 699 ms / 4165 ms | 3378 ms |
| 3. folder walk on threads (trees over 500 entries, up to 8 threads, every file still opened) | 42.4 s / 486 ms / 668 ms / 2006 ms | 1573 ms (base in the same pair: 3193 ms) |

Row 3 is from a repeated pair: a folder under Program Files changed during the second one, so its digests differed; in the repeat and in one more
base run after it all three digests were equal.

- **Walk rule.** Up to 500 entries the sequential walk runs alone. A larger tree is walked one folder level at a time on threads with the same
  reads per entry, and that result is used only when nothing order-dependent happened: no read error, not over the limit, at most one uninstaller
  name. Otherwise the sequential walk runs again and decides (the first error, the counts at the limit, the first ten uninstallers). Sizes still
  include folder index sizes and every file is still opened, so fingerprints in plans made by older builds compare equal.
- **Cut.** The per-request snapshot: no request previews many programs (the GUI previews one program per request, `batch::prepare` only describes
  the programs, `uni plan` takes one id; only the real-system tests loop), so the "100 previews in 15-20 s" estimate in section 1 does not apply.
  Repeats inside one scan that were found and left: `anchors_of` canonicalises `System32\msiexec.exe` once per MSI program (estimated about 1% of
  a scan, not measured); `evaluate` re-reads per candidate what the scan already read (the shortcut's target, the parent folder's canonical form,
  all services for `dependents`) because apply shares it and must read live; `ops::preview` lists the programs twice (15 ms).
- **Possible next.** Start the tasks read before `anchors_of` (about 90 ms more overlap, but it needs a guess whether section H will run);
  run `anchors_of` per program on threads and concatenate in order (identical results; its 13% share is untouched).
  Both were done, with more, in section 12.

## 10. Stage 2 done: handle-based moves, restore and folder removal (2026-11-26)
- **Apply** (`paths::move_checked`): the item is opened with DELETE as itself (a link as the link), its file id must equal the one the revalidation
  accepted (otherwise the item ends `Changed` and nothing moves), and the handle is renamed into the quarantine folder's handle.
- **Restore** (`paths::restore_path`): the destination folder is opened, its final path must be the expected parent (otherwise `Failed`, "a link or
  another folder was put in place"), and the payload is renamed relative to that handle. A folder merge repeats this for every child.
- **Emptied folders** (`paths::remove_empty_dir`): the handle must be a plain folder at that final path; the delete is refused unless it is empty.
- **Rename call:** `NtSetInformationFile(FileRenameInformation)` with `RootDirectory`, no replace. The `SetFileInformationByHandle` fallback was
  not needed.
- **Measurements (unit tests in `paths.rs`, unelevated).** M1: with a junction, and again with a real folder, put in place of the opened folder,
  the file lands in the opened folder. The first run failed with 24 for a one-character name only: a buffer-length bug (docs/bugs-operations.md). M2: after a
  junction or a real folder swap `move_checked` returns Ok(false) and nothing moves; a folder item and a junction item move. M3: only the folder
  itself, when empty, is removed. M4: a redirected parent is refused, the payload stays. M5: onto an existing name 183, held without delete sharing
  32 (Locked), a folder with an open file 5 (AccessDenied).
- **Compared once with `MoveFileExW`** (17 cases, a throwaway test): the same code in 16, among them the four collisions (183), another volume (17),
  a folder that is a process's current folder (32), a running exe and a read-only file (both move). Only a missing destination folder differs (2
  instead of 3, both NotFound); both callers create or open that folder first.
- **Folder removal** needs the POSIX disposition to behave like `fs::remove_dir` while another program holds the folder (docs/bugs-operations.md).
- The preview dump (100 programs, 2400 lines) is byte-identical before and after.
- **Full lab run 20261126-205830** (also the first full run since the threaded walk of stage 1): 16 of 16 PASS. Every result and table equals run
  20261125-224954 except the `crash-resume` resume cell: the kill landed "after the move, before the journal update" instead of "between items", so one
  applied item reads "recovered after an interruption" and `finalBefore` is 2 instead of 3. That cell depends on timing (docs/lab.md); of three reruns of
  the scenario one (20261126-211308) equals the baseline's result files byte for byte and two hit the other window, all PASS.
- Left: missing parent folders on restore are created by path (empty folders only), docs/elevation.md shortcut 10.

## 11. Stage 4 skipped: Inno logs add almost nothing (2026-11-27, owner's decision)
Read-only probe of the 10 listed programs with an `unins*.exe` uninstaller, counts only:
- All 10 logs parse with the layout of section 3 (CRCs correct, versions 1048, 1054 and 1055, every non-empty string UTF-16); the largest is 16.3 MB
  with 64,053 records. One log writes 10,437 paths with a `\?\` prefix, all inside the program's folder.
- Outside the install folders: 299 files, 87 folders (51 in Roaming, 36 in the Start Menu), 16 `[UninstallDelete]` records; none in Program Files or
  ProgramData. Of 37 existing shortcuts 35 are already found by reference. Registry records: 8,797, of which 8,705 are under `Classes` (a protected
  shape today); **0 new candidates**.
- What would survive an uninstall: of 50 existing Roaming folders only **1** holds files the log does not list, and no current rule finds it; 3 Local
  `[UninstallDelete]` folders would stay only if the uninstaller failed to delete them. So about **1 new finding for 10 programs**.
- 8 of the 10 logs are writable by the user.

Decision: not built. The cost was an own parser of an untrusted, usually user-writable file inside the elevated helper, plus a stored-format change,
for about one folder. Revisit only if reports show leftovers that only these logs name. The smallest design considered: folders only, inside the user's
profile only, no preselection.

Revived 2026-12-04 (no-compromise rule) and built 2026-12-12 with trust tiers by who can write the log: docs/inno.md.

## 12. Stage 1b done: speed after the scan features (2026-12-12, roadmap 12)
Branch `claude/speed-12`, from `3a93b33`. Since section 9 the scan grew (references, usage traces, firewall, Windows Installer and Inno evidence, Store packages,
launchers), and a preview of a listed program had gone from a median 486 ms to about 800 ms. Same rule as section 9: the results must not change.

**Oracle.** `real_system_preview_dump` (102 registry programs, 2,680 lines) and, new, the same dump with `UNI_PREVIEW_REVIEW=1`: for every program with a
launch it adds the lines of `ops::review_probe` (the scan a review runs, with the captures of `begin`: Windows Installer manifest, shortcuts, application IDs,
Inno log; 2,755 more lines, prefixed `R<tab>`; it covers the Windows Installer blocks, sections J and N, the shortcut and AUMID traces that a preview never
reaches). Every slice was built on its own and its dumps were compared with the previous build's: the base preview dump was taken three times over the session
(start, middle, end) and is byte-identical in all three and in the preview part of every later build; the review dump of the S0 build was taken at the start and at the end
(equal), and the review dumps of S1, S2, S3, S4, S5 and of the final tree equal it byte for byte (5,435 lines, no `ERROR` line); with the hidden entries (`UNI_PREVIEW_HIDDEN=1`: 318 programs, 8,158 lines, 1,548 of them with a Windows Installer block) the final tree's dump, taken twice, equals the S0 build's. The walk digest of
`real_system_preview_timing` is equal in every pair taken within a few minutes (it changed once, between two runs, in all builds alike: a folder under Program Files changed).

**Where the time went** (base `ef8cd7e`, laps in a copy with a lap accumulator, 135 previews, ms per call, median 766 ms): the scheduled-tasks read waited for
283 (37% of a folder program: the read takes 340-400 ms and was started after `anchors_of`), the package read in `others()` 175, `anchors_of` 102, `evaluate`
61, shortcuts (`links_into`) 54, the services read 29, `describe` 19. A review adds `msi::Live::read` (543 ms on each of the 26 Windows Installer programs). Outside
the scan: `batch::prepare` 18 ms per id, the registry search 1.47 s.

**Slices** (release builds, this machine: 16 logical CPUs, Windows 11 build 26300; paired runs back to back):

| Slice | What | Result | Equal |
|---|---|---|---|
| S0 | `ops::review_probe`, `ops::captures` (the read-only part of `begin`, moved), the review dump, `real_system_review_timing` | the oracle | preview dump equal to base |
| S1 | `sysobj::tasks`: folders listed on one connection, tasks read by 4 workers with their own connections (`sysobj::tasks_sequential` keeps the old walk) | 199 tasks: 384-440 ms -> 143-164 ms, same 199 tasks (`real_system_tasks_parallel`, 4 runs); preview median 798 -> 739 ms | yes |
| S2 | `scan::anchors_of` on contiguous chunks of the other programs on up to 8 threads, joined in order (lists under 32 programs stay sequential) | preview median 739 -> 672 ms, review 1069 -> 962 ms | yes (unit test: 1, 4 and 7 threads on 40 programs) |
| S3 | `scan::prefetch`: tasks, shortcuts with their canonical targets, references into the guessed folder and the Windows Installer registrations start before `others()` (`ops::preview`, `ops::scan_leftovers` after its live-entry check, `ops::review_probe`; `scan_links` at its own entry) | preview median 672 -> 489 ms, review 962 -> 660 ms | yes (unit test: plan with the prefetch equals plan without it, for every seeded program and for a program whose folder is rejected) |
| S4 | `msi::registrations`: values of the component keys read on up to 8 threads in contiguous chunks, joined in order | 32,534 values: 514-533 ms -> 175-188 ms (2.9x, gate was 2x) on the real machine; Windows Installer reviews, median 1202 -> 561 ms | yes (unit test: 1, 4 and 7 threads on 3 SIDs and 300 keys; the real data: equal) |
| S5 | `batch::prepare` reads the registry program list once per call (`ops::describe_with`, `inventory::registry_programs`) | 135 ids: 2,542 ms -> 970 ms, entries equal to the per-id `describe` (`real_system_prepare`, the sandbox test); the rest is the Store ids' package reads | yes |
| S6 | `mentions::Limits::default().threads` 4 -> 8 | the registry search of 58 programs, mean 1,605 / 1,783 ms -> 1,388 / 1,407 ms (-13% / -21%; worst 1,946 / 2,396 -> 1,884 / 1,580 ms); 58 reports equal in every count (`real_system_mentions`, two runs each) | yes (rows are sorted after the walk; no cap fired) |

**Result** (135 listed rows, the second pair taken when the machine was quieter; the first pair is in brackets):

| | before | after |
|---|---|---|
| preview median / p90 / max | 769 / 912 / 2,274 ms (798 / 963 / 2,340); second base run 812 / 972 / 2,630 | 458 / 597 / 1,796 ms (516 / 683 / 2,060); second new run 532 / 729 / 2,500 |
| 135 previews in total | 91.7 s and 99.1 s (97.6 and 105.6 s) | 59.7 s and 70.9 s (67.2 and 73.3 s) |
| review scan median / p90 (100 programs, `review_probe`) | 1,084 / 1,621 ms and 978 / 1,461 ms (1,152 and 1,055 ms) | 629 / 865 ms and 618 / 874 ms (635 and 628 ms) |
| review of a Windows Installer program, median (26) | 1,565 and 1,443 ms (1,864 and 1,462 ms) | 548 and 541 ms (561 and 554 ms) |
| `batch::prepare`, 135 ids | 2,542 ms | 970 ms |
| registry search (mentions), mean per program | 1,605 / 1,783 ms | 1,388 / 1,407 ms |

The plan's ship condition was a preview median of at most 550 ms (met: 458 and 532 ms) and a review median of at most 600 ms (not met in absolute terms: 618-635 ms).
Its base figure was 800 ms for the scan alone; `review_probe` also reads the captures of `begin` (median 141 ms), so the base here is 980-1,150 ms and the review is
40% faster. **Every number above was taken while a full Windows Sandbox lab run, a cargo build or other work was running** (the machine was noticeably quieter for the
second pair): to be taken again on a quiet machine, which is also the only way to know whether the review median reaches 600 ms.

**Task workers 2, 4, 8** (three builds, preview medians in two rounds, same quiet stretch): 476 and 451 ms, 453 and 454 ms, 462 and 457 ms: no difference beyond the noise,
4 kept (half the load on the Task Scheduler service, the plan's choice).

**What is now the biggest cost: the package read in `others()`** (175 ms warm alone; the prefetch threads compete with its 8 workers, so it takes longer in a
preview): 35-40% of a 450-520 ms preview. Not changed: a cache across requests breaks the snapshot rule (a package installed or removed in between would be missed,
and a missing anchor fails open; owner question 2, answer: no), a lighter reader of the few fields `others` uses must match `msix::read` exactly (two readers to keep
equal). Also not changed: `list_apps` (186-219 ms, 170-190 of them the packages), `evaluate` (shared with apply, reads live by design), `describe` + `others` reading
`list_programs` twice per preview (15 ms). No request previews many programs (the GUI previews one per request, `uni plan` takes one id), so a multi-scan snapshot has
nothing to serve; `batch::prepare` was the only multi-program request and S5 is its snapshot.

**Cold cache is still not measured** (all runs here are warm; the first pass in a fresh process equals the warm one). The owner's protocol, once before 1.0: after a reboot,
before opening anything, `Measure-Command { uni list }`, then `uni plan <id>` for three programs twice (the first call of each is the cold one).

## 13. Rejected ideas re-evaluated (2026-12-12, roadmap 13)
Branch `claude/reeval-13`, from `claude/cli-uninstall`. Each rejected idea of section 6 was measured again on the owner's machine (read only, 135 listed programs); two of
them became report-only features, the rest stay rejected with the numbers below.

| Idea | Original reason | Measured now | Decision |
|---|---|---|---|
| `jwalk` | "about 60 lines of `std` threads gave the speed-up; jwalk queried metadata twice" | with the same per-entry read jwalk 0.8.1 is 1.3-1.6x faster on per-program folders under Program Files and Roaming, equal or slower on the largest LocalAppData trees, and on an access-denied tree it walks on for 3.2 s where ours stops at the first error. The walk share of a preview is inside `evaluate` (61 ms median, section 12): the ceiling is about 15-25 ms per preview. It adds jwalk, rayon and crossbeam and needs the same order-exact fallback (first error, limit, uninstaller list) | **Keep rejected.** The gain comes from the level barrier of `walk_par`; if walks ever dominate a scan, replace the barrier with a shared work queue in `std`, no crate |
| Usage traces (UserAssist, MuiCache, BAM) | "usage history, not leftovers" | already built except BAM: MuiCache, Compatibility Assistant, Layers, UserAssist by exact path and by recorded shortcut (docs/usage-traces.md) and the AUMID places of 13a. BAM from a Medium token: `HKLM\SYSTEM\CurrentControlSet\Services\bam\State\UserSettings` gives "Requested registry access is not allowed"; the ACL of `bam\State` cannot be read either (its parent `bam` gives Users ReadKey, so `State` has its own restrictive ACL) | **Done except BAM; BAM stays rejected.** The window cannot read it; the helper is an administrator, not SYSTEM (whether an administrator can read or delete it is unverified; reaching SYSTEM would be a new privilege path); Windows rewrites a value at the next run of any file and ages old ones out (unverified); the user never sees BAM |
| `winapp2.ini` | "licence unclear; rules target caches, not ownership" | **licence settled: CC BY-SA 4.0** (GitHub API `repos/MoscaDotTo/Winapp2` -> `license.spdx_id = CC-BY-SA-4.0`, file `License.md`; the header of `Non-CCleaner/Winapp2.ini` version 261121 says the same and asks for attribution and the same licence). Shipping the file unmodified with attribution is allowed; a converted rule set is Adapted Material and must itself be CC BY-SA 4.0 (our MIT code stays a separate work; not legal advice). Value against the 135 listed programs: 4,068 entries, 237 detect here; an entry links to a program only by its name (14 programs) or by a `Detect=` of an Uninstall key (49 entries in the file); 0 by DetectFile inside an InstallLocation. Of 59 existing FileKey paths of linked entries 35 lie in folders the exact-name rule already finds, 4 inside install folders, 4 outside the zones (`Documents\ShareX`, which the "your files" card now reports), 16 are Store-package internals; new roots: `Roaming\G HUB` (look-alike rule 2 finds it), `ProgramData\LGHUB` and `ProgramData\LogiShrd\LGHUB` (nothing else finds them), `Local\Pip\cache` (shared by every Python, must not be offered) | **Keep rejected.** After the two features below the rule set adds one program's folder (LGHUB) per 135 programs, for a 1.8 MB community file with ShareAlike data, a parser and an update channel. Revisit only the 49 `Detect=<Uninstall key>` entries (an exact link) if users report misses they name |
| Fuzzy name matching | "more false positives"; BCU's Sift4 "trades precision for recall" | on the 4 AppData roots (2 levels, 266 top folders, 5,612 children, listed in about 15 ms warm): deterministic look-alike forms found real leftovers the exact rule misses: squashed equality (`Local\NoHesiLauncher`, `Local\SouthOfMidnight`), publisher prefix removed (`Roaming\G HUB` for "Logitech G HUB", `Local\Google\Chrome`), exact name under another vendor folder (`ProgramData\ASUS\ROG Live Service`, `Local\Moonshot\Kimi`, `Roaming\Virtual Desktop, Inc\Virtual Desktop Streamer`), updater and desktop suffix (`Local\obsidian-updater`, `Roaming\kimi-desktop`). About 15 true and 1 false (`Roaming\uv\python` for "Python") on one machine. True fuzzy matching (any prefix, edit distance 2): about 1-3 true of 12 | **Built as a report, not as removal:** the four fixed rules (docs/lookalike-names.md) fill a card "Папки с похожим именем" and the measuring tool `uni lookalikes`. Removal waits for the owner's two other machines (one machine, 16 rows, is not enough; orphans and "installed together" were measured on three). **Edit-distance and free-prefix matching stay rejected** (15-25% precision) |
| Everything SDK | "a third-party service and binary as a dependency" | not installed here, so not measurable directly. SDK licence MIT (`include/Everything.h`, `src/Everything.c`, David Carpenter); IPC is `WM_COPYDATA` to the window class `EVERYTHING_TASKBAR_NOTIFICATION`. The value it would bring was measured with our own read-only walk of both fixed drives (1.72 M entries, 329 k folders, 25 s): folders named exactly like a listed program outside the places the scan looks: 178; after removing Temp, caches, `.git`, `node_modules`, `site-packages`, build trees, Start Menu and depth over 4: 32, of which the useful ones are `Documents\<name>` and `Documents\My Games\<name>` (7, one false: `Documents\ChatGPT` is the user's own project), the vendor-folder cases the look-alike rule 3 takes (6), install folders on D: of programs still listed (anchors already), Common Files (protected), `Downloads\Telegram Desktop` (user downloads) and `D:\KimiData\kimi` (another volume: blocked `OtherVolume` anyway) | **Keep rejected as a dependency.** Its measured value is captured by two cheap probes we do ourselves: the "your files" card for every program (Documents places) and the look-alike vendor-folder rule. A whole-drive search would add about 0-2 useful rows per machine, all on another volume or in user folders that can never be removed. Revisit when per-volume quarantine lands (the `OtherVolume` shortcut in `scan.rs`) |

**jwalk measurement** (release, warm, 8 threads, 16 logical CPUs, Windows 11 26300). Each child folder of a root was walked once by `uni_core::paths::walk` (sequential head, threaded
levels, every entry opened with `symlink_metadata`) and once by jwalk 0.8.1 (`RayonExistingPool` of 8 threads, `process_read_dir` doing the same `symlink_metadata`, reparse points not
descended, hidden kept), two rounds:

| Root (children) | entries | base | jwalk | equal results |
|---|---|---|---|---|
| Program Files (48) | 37,504 | 713 / 699 ms | 458 / 442 ms | 45 of 45 readable |
| Program Files (x86) (29) | 31,774 | 636 / 621 ms | 467 / 438 ms | 28 of 28 |
| Roaming (62) | 24,802 | 678 / 669 ms | 426 / 420 ms | 61 (1 changed while walking) |
| Local (143) | 191-201 k | 6,386 / 6,390 ms | 6,734 / 5,239 ms | 136-137 (live caches changed) |
| ProgramData (38) | 2.7 k | 81 / 91 ms | 5,644 / 2,874 ms | jwalk walks all of `ProgramData\Microsoft` after an access-denied entry (3.2 s); ours stops at the first error |

Largest single folders, 3 runs: `Program Files\dotnet` (12,853) 124-127 vs 89-91 ms; `Microsoft Visual Studio` (13,713) 140-197 vs 111-114 ms; `Local\Regaliant` (38,859) 966-978 vs 991-1,017 ms;
`Roaming\uv` (5,748) 58-64 vs 38-39 ms.

**Built from this re-evaluation** (both report only, nothing is ever removed by them):
- "Your files of this program" (docs/launchers.md, Saves): the Documents places by name, now for every program, not only Steam games.
- Look-alike folders and `uni lookalikes` (docs/lookalike-names.md). Removal of a look-alike folder is **not built**: it needs per rule at least 20 labelled rows over three machines with
  at least 90% true and no `data` row outside `userData` (docs/lookalike-names.md, "Gate"), and then its own plan and critic pass (data loss, stored format).

For the write CLI (roadmap 3r): no flag may select weak or look-alike rows wholesale; rows are chosen by number from the plan the token binds (docs/cli.md).

## Not checked
Windows 10 for RedirectionGuard; its effect on restore and COM; how much MSI tables add over key paths; whether the Inno record numbers hold for versions before 1048;
cold-cache timings (all runs were warm); how many of the 41 programs' references survive the anchor rules; BCU's scanner bodies and its drive
scanners; commercial tools' internals (nothing public found); Everything's own speed and its 1.5 pipe IPC (not installed here); BAM readability with an administrator token (not
elevated, by rule); the precision of the look-alike rules on a second and third machine (`uni lookalikes --csv`, docs/lookalike-names.md).
