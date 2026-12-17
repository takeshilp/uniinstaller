# Research results: the measured stages

Sections 9 to 13 of the research: what the stages measured and decided (split from `docs/research.md` on 2026-12-16, which was past 44 KB). Sections 1 to 8, the method and "Not checked" are in `docs/research.md`.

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
  the programs, `uni plan` takes one id; only the real-system tests loop), so the "100 previews in 15-20 s" estimate in docs/research.md section 1 does not apply.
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
- All 10 logs parse with the layout of docs/research.md section 3 (CRCs correct, versions 1048, 1054 and 1055, every non-empty string UTF-16); the largest is 16.3 MB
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

**The largest cost on December 12 was the package read in `others()`** (175 ms warm alone; the prefetch threads compete with its 8 workers, so it takes longer in a
preview): 35-40% of a 450-520 ms preview. Not changed: a cache across requests breaks the snapshot rule (a package installed or removed in between would be missed,
and a missing anchor fails open; owner question 2, answer: no), a lighter reader of the few fields `others` uses must match `msix::read` exactly (two readers to keep
equal). Also not changed: `list_apps` (186-219 ms, 170-190 of them the packages), `evaluate` (shared with apply, reads live by design), `describe` + `others` reading
`list_programs` twice per preview (15 ms). No request previews many programs (the GUI previews one per request, `uni plan` takes one id), so a multi-scan snapshot has
nothing to serve; `batch::prepare` was the only multi-program request and S5 is its snapshot.

### Fresh package and shortcut reads

On 2026-12-17 the release tests compared the same Windows objects with alternating read order. The first
pair warms both paths and is excluded from the medians. Each cell below represents ten further pairs.
No new cache survives a request.

| Read | Series 1, ms | Series 2, ms | Faster pairs |
| --- | ---: | ---: | ---: |
| Properties of 146 packages, fixed partitions → queue | 143.7 → 121.6 | 154.3 → 117.1 | 17/20 |
| Same queue, list fields → ownership fields | 118.1 → 22.4 | 96.8 → 20.0 | 20/20 |
| Pre-uninstall shortcuts, two loads → one | 144.4 → 72.4 | 151.0 → 77.7 | 20/20 |

The first two rows time properties after enumeration. They exclude finding the packages and starting the
request. The full `real_system_packages` check listed all 146 with zero invalid identities and both warning
differences empty. The package reads took 239–425 ms in the initial runs with the queue
and 168 / 166 / 188 ms in the final run. All three of the latter met the 300 ms budget, though earlier
times varied. The shortcut check covered 149 ordinary links and 3 pins. All loaded targets
agreed. The test folder yielded the same 28 shortcut paths and 5 application IDs.

To repeat, use `cargo test --locked --release -p uni-core --lib <name> -- --ignored --nocapture --exact` with
`msix::live::real_package_schedules`, `msix::live::real_ownership_fields` or `usage::tests::real_shortcut_loads`.
Each comparison fails on a difference in the retained data or order. The [package notes](store-apps.md#ownership-read)
list the omitted presentation fields. [Shortcut capture](usage-traces.md) still checks live claimants at apply.

**Whole requests.** Baseline `18d3f33` (A), queue alone (B), and queue plus ownership and shortcut
changes (C). The order was A/B/B/A, then C/A/C. No concurrent lab or build.
These use the existing `real_system_preview_timing` and `real_system_review_timing` tests, with 156 listed
programs and 120 review probes, including 45 MSI programs. Each cell shows median / p90 in milliseconds.

| Version | Preview | Review | MSI review |
| --- | ---: | ---: | ---: |
| Baseline 1 | 527 / 814 | 811 / 1200 | 698 / 999 |
| Queue 1 | 602 / 1068 | 749 / 1122 | 690 / 869 |
| Queue 2 | 590 / 1119 | 707 / 1047 | 688 / 744 |
| Baseline 2 | 585 / 876 | 862 / 1511 | 676 / 1304 |
| Ownership and shortcuts 1 | 549 / 740 | 696 / 1206 | 679 / 1167 |
| Baseline 3 | 600 / 1256 | 728 / 1143 | 669 / 816 |
| Ownership and shortcuts 2 | 520 / 709 | 602 / 847 | 590 / 709 |

Both C runs met the 550 ms preview goal. The 120 review probes were faster at the median than the
baseline between them. Neither reached the 600 ms review goal. The slower C run had a higher review p90
than that baseline and the MSI subset varied. Keep whole-request measurements separate from the
alternating pairs for the individual reads.

No request failed. The queue alone did not improve preview times. The independent folder walk counted 105,978
entries in 85 folders in each run, but its digest changed even between repeats of the same version. The plan
comparison is separate. `real_system_preview_dump` with `UNI_PREVIEW_REVIEW=1` gave byte-identical output
for the baseline, the queue alone and the combined changes (5,747 lines, 123 previews, 120 probes, no errors).
The raw files contain private paths and are never committed. For subsequent comparisons set
`UNI_PREVIEW_DIGEST=1` in place of `UNI_PREVIEW_DUMP` and keep `UNI_PREVIEW_REVIEW=1`. The test hashes
the same UTF-8 bytes including the last newline in memory. The 719,816-byte result matched the baseline SHA-256. An empty inventory or any plan error fails this
mode. Use the private raw dump only to investigate differences. This comparison checks the fields in the
dump (including candidate identities, scores, blocks and selections), not every byte in the operation store.

### Parallel COM reads

The next change read the two machine CLSID views alongside the other sources. [Paired reference checks
and full timings](references.md#parallel-class-views) showed unchanged reports. The preview medians
were 396 and 406 ms and the review medians 578 and 585 ms. Both warm runs met the two targets on this
computer. A separate read after a normal reboot remains outstanding.

### First and repeat preview timings

The cold-cache measurement remains an owner check before 1.0. Prepare with `cargo build --locked --release -p uni-cli`
**before** restarting. After a normal reboot, before opening other applications, run this once from the checkout.

```powershell
python -B docs/measure/timing.py
```

This follows the protocol from roadmap 15. It times `target\release\uni.exe list` once, then `uni plan <id>` for three
desktop programs in the same order twice. It includes process startup and output collection. The default sample takes the
first, middle and last desktop ids sorted case-insensitively. To keep the same three after an inventory change, record
them privately beforehand and pass `--ids "id1" "id2" "id3"`. The script runs only on demand. It never schedules a
task, restarts the computer, flushes caches or runs a removal.

Keep the JSON locally. It includes UTC time, uptime in seconds, the binary's SHA-256, elapsed milliseconds, candidate
counts and short fingerprints of the three ids. It omits program names, paths and plans. Fingerprints can be matched
against known ids. Only compare matching samples and builds, or record the different builds for a controlled comparison.
The script stops on an incomplete or mismatched preview, or if candidate ids, scores, tiers, selection or blocks differ
between passes. Test with `python -B docs/measure/test_timing.py`.

Uptime alone cannot prove a cold cache. A first pass during a running session is a warm functional check.
For repeated whole-inventory timings use `real_system_preview_timing` and `real_system_review_timing` in `crates/core/tests/real_system.rs`.

## 13. Rejected ideas re-evaluated (2026-12-12, roadmap 13)
Branch `claude/reeval-13`, from `claude/cli-uninstall`. Each rejected idea of docs/research.md section 6 was measured again on the owner's machine (read only, 135 listed programs); two of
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
