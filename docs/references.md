# References into a program's folder (report only)

## What it is
A report of what still points into a program's folder from places Windows keeps outside it: firewall rules, file and protocol handlers, COM servers
and event log sources. It answers "what will keep pointing at nothing after this program is gone". It is shown in the review (the preview and the
review after the uninstall); the result and history views do not show it. Code: `crates/core/src/references.rs` (the scanner), section K of
`crates/core/src/scan.rs` (the second thread and the nested-program filter), the GUI card in `ui/app.js`. **Its records are never candidates**:
nothing in them is selected, removed or restored. Stage 6 offers one thing next to them: a handler's whole `shell` key, when every command in it runs a file
of the program that is gone (docs/handlers.md).

`references::find(env, target, folder) -> References` takes a canonical local path (long names). `folder = true` matches the path itself or anything
inside it, `folder = false` that one file only. A drive root or a non-local path gives an empty result. It returns plain records and never fails.
The scan calls it with the confirmed install folder, or with the picked file of a file-only forced removal.

## Places
| Kind (`RefKind`) | Keys (`Env` field) | Value read | Path taken from it | Label |
|---|---|---|---|---|
| `firewall` | `firewall_rules`: HKLM 64 `SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules` | every REG_SZ value (one rule string each) | the `App=` field, `%VAR%` expanded | the `Name=` field, else the value name (rule id) |
| `handler` | `classes`: HKLM 64 `SOFTWARE\Classes`, HKCU 64 `Software\Classes` | default of `<base>\shell\<verb>\command`; `<base>` is every top-level key except `CLSID` and `Wow6432Node`, every child of `Applications` and `SystemFileAssociations`, and `Directory\Background` | the command line's program (`program_of`) | `<base> (<verb>)` |
| `com` | `clsid`: HKLM 64 and 32 `SOFTWARE\Classes\CLSID`, HKCU 64 and 32 `Software\Classes\CLSID` | default of `<class>\InprocServer32` (a path) and `<class>\LocalServer32` (a command line); a 32-bit root is read as a 32-bit process sees it (`wow32`) | the path, or the command's program | `<class> <class default value>` |
| `eventSource` | `event_log`: HKLM 64 `SYSTEM\CurrentControlSet\Services\EventLog` | `EventMessageFile`, `CategoryMessageFile`, `ParameterMessageFile` of `<log>\<source>`; every log key except `Security`, `State`, `Parameters` | each `;` item, `%VAR%` expanded | `<log>\<source>` |

Measured value before building (the planner's probe, see "Measurements"): 47 of 64 programs with a confirmed folder had at least one reference in
these four places (51 with every place looked at).

## Not read, and why
Counts are references / programs on the owner's machine, 2026-11-27, for the 64 confirmed folders.

| Place | Measured | Why not |
|---|---|---|
| AppCompat `Layers` (HKCU, HKLM both views) | 1 entry on the machine, 0 hits | nothing to show |
| `Compatibility Assistant\Store` | 186 entries, 45 / 33 | a record of programs that ran, the same class as UserAssist, MuiCache and BAM that docs/research.md section 6 rejects |
| RegisteredApplications | 78 entries (68 without a readable icon), 9 / 4 | indirect: a value naming a `Capabilities` key that usually sits in the vendor key the name rule already finds |
| IFEO `Debugger`, `FilterFullPath` | 6 entries, 0 | no hit; they belong to stage 5b, as Winlogon does |
| WINEVT publishers | 2,074, 0 | no hit |
| TypeLib `win32`/`win64` | 576, 23 / 5 (21 files, 15 missing) | a candidate for a later slice next to COM |
| COM `CodeBase` | 17, 0 | no hit |
| Group Policy firewall store (`SOFTWARE\Policies\Microsoft\WindowsFirewall\FirewallRules`) and the MDM store (`...\FirewallPolicy\Mdm\FirewallRules`, path unverified) | both absent here (2026-12-12) | read after the local store and reported, never a candidate (docs/firewall.md) |
| The `Security` event log | not readable without rights | see "Rights" |

## Matching
Lexical, on parsed paths.
- `hits`: the path is a local absolute path (UNC, device, relative and empty never match) and is the target folder or inside it, or equals the file
  target. `..` is resolved lexically.
- Prefilter (`wanted`) before any parsing or disk call: the text is at most 2,048 bytes and `squash(text)` (lowercase, `/` as `\`, runs of `\`
  collapsed, so a path with doubled backslashes passes) contains the normalised target.
- `program_of` (command lines): the first token is the quoted text (an unbalanced quote gives nothing) or the text up to the first white space.
  `rundll32` gives its DLL (quoted, or up to the first `,`). `msiexec` gives the first argument that is a local absolute path; a product code is
  not a file. Otherwise a quoted program is taken as written; an unquoted one is the longest prefix ending at a space that is a local absolute path
  of an existing file, else the first such prefix ending in a program extension (the file may be gone), else the whole text.
- `wow32` (values of a 32-bit CLSID root): `%ProgramFiles%` and `%CommonProgramFiles%` become their `(x86)` forms, then environment variables are
  expanded, then the Windows `System32` folder becomes `SysWOW64`. Literal paths and bare names stay as written.
- **The disk is touched only for paths inside the target**, through one probe (`fs::symlink_metadata`) that never follows the last link.
  Intermediate links in a path inside the target are followed by Windows, as in every other read of the scan (sections A to D). A file is
  **missing** only when the probe fails with `NotFound`; any other error counts as present.
- The scan (not the scanner) drops records whose path lies in another listed program's folder strictly inside ours, by `anchors.dirs` and
  `anchors.derived_dirs`, the folders `Anchors::referenced_in` treats as other programs' (measured: 40 firewall rules of games inside a launcher's
  folder). Stage 5b keeps every record.
- 8.3 spellings are not resolved: the probe found 0 hits that needed it.

## Reading
- **Views and hives.** Classes handlers are read in the 64-bit view only: ProgIDs are shared between the views (measured: the same 709 HKLM
  commands in both). CLSID is redirected, so both views of HKLM and HKCU are read, and 32-bit values go through `wow32`. Subkeys are opened relative
  to their parent's handle, so the view is the parent's.
- **Rights.** Every open is `KEY_READ`. A missing key is empty; any other error lists the key as **not checked**, never as "nothing found". The
  EventLog keys `Security` (readable by administrators only), `State` and `Parameters` (not logs) are never read, with or without rights, so a
  preview (always without rights) and a scan with rights read the same places and a normal preview says nothing is unchecked. Registering a source
  in the security log needs the audit privilege, so third-party sources there are rare. Whether an administrator can read `Security` and `State`
  was not measured.
- **Caps.** A match is counted per kind before the disk is touched; past `HARD_CAP` (3,000 per kind) nothing more is probed or kept. After sorting
  at most `MAX_PER_KIND` (300, measured maximum 144) records per kind are kept; the rest is counted in `dropped`. At most `MAX_UNCHECKED` (20)
  unreadable keys are kept, the rest counted in `dropped_keys` (keys, not records). Values over 2,048 bytes are skipped. Worst-case JSON is about
  7 MB, under the helper's 64 MB reply.
- **Untrusted input.** HKCU values are writable by any same-user process, HKLM ones by administrators; the parser also runs in the elevated
  helper's scan. Nothing is run, loaded, resolved through COM or `SHLoadIndirectString`, and no icon is extracted: `@dll,-123` names are shown raw.
  Labels lose control characters and are cut at 200 characters.
- **Firewall: registry, not `INetFwPolicy2`.** Both list 659 rules, 571 with a program path (PowerShell `HNetCfg.FwPolicy2`: 27 ms to enumerate and
  17 ms to filter; the registry read takes 2 ms and needs no COM or service). Removal is not through `INetFwPolicy2` (it has no rule id: no delete by id, no create with the old id): it is WMI `MSFT_NetFirewallRule` by `InstanceID` in the helper (docs/firewall.md).
- **Cost and concurrency.** An early measurement found 13,301 COM class keys. Opening `<class>\<server>` relative to
  the root was fastest of three methods (114 / 110 ms for the two HKLM views). The scan starts the reference read alongside
  the tasks read. It joins near the end. If the thread cannot start, the scan reads inline. A panic in the reference thread
  becomes `References.error`. If a Windows Installer read fails before the join, the thread can finish with its own `Env` clone.
- **COM views.** Two scoped readers start on the first two CLSID roots (the two machine views in a system scan)
  while the caller reads the firewall and handlers. A failed spawn falls back to reading that root inline.
  Each reader sends only prefiltered server text, the key, a bounded label and the command flag through a channel
  of 16 rows. The caller drains channels in root order, then reads any remaining roots. It parses commands and
  probes files itself. All roots share the original per-kind caps. Unreadable keys merge in traversal order
  before sorting, including overflow counts. A worker panic propagates to the enclosing read. No data crosses
  requests. The same order applies to `find_no_disk`. The unbounded inventory for orphans (`collect_all`) stays sequential.

## MSI startup commands

A post-uninstall [MSI scan without an installation folder](msi.md#missing-msi-startup-target) has a narrower
report. `references::msi_runs` reads only `Env.run_roots` (HKCU and both HKLM views). An inaccessible root,
an interrupted enumeration or HKCU under another administrator is listed as unchecked. There is no general
registry walk, COM lookup or event-log check here.

The first word must be a quoted executable followed by whitespace or the end of the command, or a single
unquoted token. Match the first word literally and case-insensitively against the saved absolute EXE key
paths. Never expand variables, resolve hosts, guess a prefix, match an argument or probe a path from the
Run text. Check the saved path only after a match. It must pass the MSI zone checks, have no competing
application anchor, live Installer block or SharedDLLs claim, and be verifiably absent below a plain local
NTFS path. A link, missing volume, uncertain read or still present file gives no record.

A trusted installation trace can already account for a Run value. The report excludes those candidates by
physical key and case-insensitive value name before grouping, even if another value opens the same EXE.
The card explains the limited scope and shows the value name and target. Arguments are discarded. The report
shares the normal sort and caps. The sandbox tests in `tests/msi.rs` compare candidate lists, reload the report
and verify the value across apply and restore. GUI fixtures are `msirun` and `msirunself`.

## Data model and downgrade
`Plan.references: Option<References>` (`serde(default, skip_serializing_if = "Option::is_none")`): `References { found, unchecked, dropped,
droppedKeys, error? }`, `Reference { kind, key, value, label, path, missing }`, `Unchecked { kind, key, denied, detail }`, `RefKind` as
`firewall` / `handler` / `com` / `eventSource` / `run` / `other`. With no reference target the field is omitted,
except when the MSI startup check has a hit or an unchecked root.
No schema bump: older builds ignore the field, and plans with a target now carry it. `RefKind::Other` (`serde(other)`) keeps operations loadable
when a later build adds kinds. Records are sorted by kind, key, value and path.

## Invariants
- Report records have no candidate IDs. The helper protocol and plan binding (`created_ms`) are unchanged.
  With a confirmed folder, [handler shells](handlers.md) and [local firewall rules](firewall.md) have separate
  candidate checks. The no-folder MSI report is appended after both sections.
- In the seeded `tests/references.rs::only_dangling_records_become_candidates` fixture, every candidate under a reference root is a `Handlers` `RegKey` accepted by
  `safety::handler_base` and there are exactly the two seeded shells; ids built from the records (`<verb>\command` keys and values) are ignored by apply;
  the CLSID-32 and EventLog stand-ins are equal after the scan, the apply and the restore, and `classes[0]` after the scan and the restore. The firewall rules
  of the folder are candidates since docs/firewall.md (`tests/firewall.rs`).
- `tests/scan.rs::dry_run_is_read_only` snapshots the whole sandbox key and folder around previews, so it also covers this read.

## GUI
The card "Ссылки в системе" follows "Другие пользователи" in the review. It is shown only when something was found, a key was not checked or the
read failed. Collapsed: a summary of records, distinct files and files not on disk, and the badge "ТОЛЬКО ОТЧЁТ". Expanded: one row per kind and
file (a program can register 144 ProgIDs for one exe), files that are not on disk first within a kind, a tooltip with up to 20 labels and keys, then
the notes, in one closed "Подробнее" since S6 (nothing found, the read failed, each key not checked, the dropped counts, and that the Security event log is not looked at). It has no
checkbox and no folder button, every string goes through `esc()`, and the header total, the selection and the bar do not change. The text of a "not
checked" detail is Windows' own error text, in the system language, shown in parentheses like other users' details.

**Manual walk** (sandbox only, the title bar shows the ПЕСОЧНИЦА pill; never open the GUI on the real system for this, the counts come from the
real-system tests): `sandbox-clean`, `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set.
1. Sandbox Notes -> "Предпросмотр остатков": the card is collapsed with "7 записей · 3 файла · нет на диске: 2"; the header total counts the
   candidates only.
2. Expanded: 6 rows (firewall `notes.exe` with "Файла нет на диске…" first, then `Sandbox Notes.exe`; handlers `Sandbox Notes.exe` "2 записи";
   COM `notes-shell.dll` with "Файла нет на диске…" first, then `Sandbox Notes.exe`; event sources `Sandbox Notes.exe`), then the Security note;
   no checkbox in the card.
3. "Запустить деинсталлятор": the review card says "нет на диске: 3" -> "Удалить выбранное" -> "Восстановить всё". The default selection is
   unchanged: the new group "Связи с файлами" (the two dangling handler shells, docs/handlers.md) is not ticked, so the apply leaves them. `reg query /s` of the
   sandbox `FirewallRules`, `Clsid32` and `EventLog` keys is identical before the uninstall, after it, after the apply and after the restore, and so is
   `Classes` (with the group ticked it differs after the apply by the two `shell` keys, and is identical again after the restore).
4. Sandbox Suite preview: one firewall row (`suite.exe`), no Shared Tool row. Sandbox Broken: no card.

Verified on 2026-11-27 with UI Automation, posted clicks and `PrintWindow` screenshots: all of the above; the header total (3,8 КБ) equals the
3,934 bytes of unblocked candidates in `uni plan`; the four registry listings were identical. Not seen in the window: the tooltips and the notes
for a key not checked, a failed read, nothing found and the dropped counts (the sandbox seeds none of those).

## Tests
- Unit tables in `references.rs`: `program_of`, `hits`, `rule_field`, `wow32`, lists, labels and the prefilter; caps and order (counts the probe
  calls); `disk_is_touched_only_inside_the_target`, whose probe panics on any path outside the target.
- `tests/references.rs` (sandbox): the seeded records, a file target, a drive root, nested programs, no folder, `Directory\Background` and the
  skipped logs, and `only_dangling_records_become_candidates`.
- `class_readers_preserve_the_probe_sequence_and_the_report` compares zero, one and two readers with
  both server kinds, more matches per view than the buffer holds, and no-disk reads.
  `class_views_share_caps_and_keep_the_first_unreadable_keys` checks the disk probe limit and key overflow.
- Read-only on the real machine: `real_system_references` (counts and ms only); `real_system_preview_dump` adds one line per program with the
  section, `<id> REFS <found> <missing> <unchecked> <dropped> <droppedKeys> <failed>`.
- Lab: no scenario in this stage (nothing is removed; real data shapes are proven read-only); stage 6 added the HKLM handler shell to `nsis-machine-svc`
  (docs/handlers.md, docs/lab.md); the shells of HKCU needed none.

## Measurements
Owner's machine, 2026-11-27, release build, not elevated. Counts only.

### Before building (the planner's throwaway probe)
100 programs, 47 with InstallLocation, 64 confirmed folders. Preview median 435-468 ms.

| Place | Entries read | Substring upper bound (refs / programs) | Proper matching: refs / programs / files / missing | Read time |
|---|---|---|---|---|
| Firewall rules (`App=`) | 659 rules, 571 with a program | 127 / 28 | 86 / 27 / 47 / 4 (40 more excluded as nested programs' rules) | 2 ms |
| Handlers | 898 commands + 55 under `Applications\*` and `SystemFileAssociations\*` + 5 under `Directory\Background` | 332 / 29 | 327 + 5 + 2 / 29 / 35 / 90; 320 ProgIDs; max 144 records per program, at most 3 files per program | 59 ms |
| COM `InprocServer32` | 11,886 values | 15 / 6 | 15 / 6 / 14 / 0 | 224 ms for both |
| COM `LocalServer32` | 417 values | 31 / 9 | 31 / 9 / 11 / 0 | (above) |
| Event sources | 539 values | 7 / 3 | 7 / 3 / 3 / 0 | 8 ms |

- Hits that needed 8.3 resolution: 0. References only in a non-program argument: 1 (a handler). Hosts (rundll32) among hits: 0.
- The 90 missing handler records are real: quoted `.exe` paths in 2 programs whose folder exists but whose exe is gone.
- Of the 9 keys under `EventLog`, `Security` and `State` cannot be read without rights.
- With the whole reference read on a parallel thread the median of the 64 programs with a folder went from 468 to 497 ms (+29 ms), p90 from 617 to
  625 ms; the read alone had a median of 309 ms; matching one folder against everything read took at most 3 ms.

### Reference coverage

The November [substring count](research.md) had 41 matches in 48 programs. The original registry snapshot
was unavailable. On 2026-12-17 a new comparison used the **same programs for every column**. It took
visible registry programs with a local, non-root `InstallLocation`. Of 42 folders, the product confirmed
41 at the registered path. Each cell below counts programs, once per source. A program may have several
sources. The final row counts each program once across all five.

| Source | Substring | Same folder confirmed | Parsed path | In preview |
|---|---:|---:|---:|---:|
| Firewall | 18 | 18 | 18 | 18 |
| Handler | 21 | 20 | 20 | 20 |
| COM | 8 | 7 | 7 | 7 |
| Event source | 2 | 2 | 2 | 2 |
| AppCompat | 23 | 22 | 22 | 2 |
| Any | 36 | 35 | 35 | 34 |

The initial match searches normalized texts in the four reference sources and value names in Layers and
Compatibility Assistant Store. It excludes `DefaultIcon`. Parsed paths use the reference reader before
nested programs are excluded. [AppCompat](usage-traces.md) uses the trace decoder. Its preview also
requires the file to be gone. A preview match may be a report or a blocked row. These counts establish
neither removal eligibility nor the number of items an uninstall would leave behind.

Run `cargo test --locked --release -p uni-core --lib references::measurement::real_reference_coverage -- --ignored --nocapture --exact`.
The check rejects incomplete reference reads, missing ownership inputs and changes to the compared program
paths or normalized registry texts between the starting and ending snapshots. It writes no details to disk.

The separate `real_system_references` check covers the whole visible list including Store applications.
The shared `Software\Classes` root contains [MuiCache](usage-traces.md) values as well as [shells](handlers.md)
and [whole types and extensions](protocols.md). Each candidate needs its own shape, a missing target and
the expected evidence and selection. Whole types need a matching command. An extension must point to a
whole ProgID in this plan. No direct registry edit may target a COM, firewall or event source root.
The 156-program run verified 106 MuiCache values, three whole types and 90 shells (76 blocked).
The two `reference_rows` fixture tests cover invalid rows and both extension shapes. With `UNI_PREVIEW_HIDDEN=1`,
491 rows yielded 221 sections. The first run exposed 15 shared framework IDs. Repeating the check with
[distinct framework selectors](store-frameworks.md) covered the same 491 rows and 221 sections with no skipped
keys, dropped records or failed reads. All 33 affected cards matched the listed versions and architectures.

### The product (`real_system_references`)
100 programs, 64 with a section; 0 keys not checked, 0 records and 0 keys dropped, 0 failed reads.

| Kind | records | programs | distinct files | missing |
|---|---|---|---|---|
| firewall | 86 | 27 | 47 | 4 |
| handler | 334 | 30 | 36 | 90 |
| com | 46 | 12 | 25 | 0 |
| eventSource | 7 | 3 | 3 | 0 |

`references::find` per confirmed folder: median 328 ms, max 357 ms. The preview dump without its 64 `REFS` lines (473 records, 94 missing) is
byte-identical to the dump of the build before.

### Preview time and the budget
`real_system_preview_timing`, all 100 programs, milliseconds. "Planned runs" compare two runs before the change with two runs after it, taken some
minutes apart. "Alternating" runs the old and the new release binary in turn, back to back (the old one built from a temporary worktree).

| Comparison | median: before -> after | delta | p90: before -> after | delta |
|---|---|---|---|---|
| planned runs 1 | 415 -> 477 | +62 | 564 -> 595 | +31 |
| planned runs 2 | 415 -> 479 | +64 | 581 -> 596 | +15 |
| alternating 1 | 416 -> 475 | +59 | 575 -> 587 | +12 |
| alternating 2 | 419 -> 476 | +57 | 580 -> 584 | +4 |
| alternating 3 | 416 -> 478 | +62 | 567 -> 598 | +31 |

The 100 previews took about 39.3 s in total instead of 36.6 s (about 27 ms per program on average).

**Budget.** The plan set the median at most +60 ms and p90 at most +100 ms over the build before, and expected about +29 ms. The median was over in
three of the five comparisons, so the work stopped there. **The owner's decision (2026-11-27):** the cost is accepted, because +57 to +64 ms is not
noticeable and the preview is still twice as fast as before stage 1 (docs/research-results.md section 9: median 957 ms). **The budget of this stage is now
median at most +75 ms; p90 stays at +100 ms.** The code was not changed to chase the number.

Why it is more than the planner's +29 ms is not verified. His figure is over the 64 programs with a folder, the timing test takes the median of all
100, and the read alone (about 0.33 s) is close to a whole preview, so a short preview probably waits for the second thread at the join.

### Parallel class views

On 2026-12-17, `references::tests::real_class_views` alternated the order of sequential and parallel
reads for the same eleven program folders in a release build. Both runs compared complete reports,
including labels, paths, flags, counts and order, without logging any paths. Both produced 17 records.
Excluding the first pair of each run, the two medians fell from 367.6 to 168.4 ms and from 372.5 to
174.5 ms. The parallel read finished first in all 20 measured pairs.

`references::tests::real_class_views_broad_target` uses the Windows directory only as a string to match
and never probes a target. Both schedules retained the same 1,082 rows (300 COM), counted 11,622 dropped
rows and reported no unreadable keys. Repeat both checks with
`cargo test --locked --release -p uni-core --lib references::tests::real_class_views -- --ignored --nocapture --test-threads=1`.

**Whole requests.** Alternating builds on the same machine using the [package and shortcut changes](research-results.md#fresh-package-and-shortcut-reads)
in both. The first sequential row is the second combined run in those measurements. There were 156 previews
and 120 review probes per build, including 45 MSI probes, with zero errors. Cells are median / p90 in ms.

| CLSID read | Preview | Review | MSI review |
| --- | ---: | ---: | ---: |
| Sequential 1 | 520 / 709 | 602 / 847 | 590 / 709 |
| Parallel 1 | 396 / 637 | 578 / 815 | 607 / 785 |
| Sequential 2 | 493 / 750 | 680 / 1271 | 655 / 1135 |
| Parallel 2 | 406 / 645 | 585 / 767 | 613 / 724 |

Both parallel runs reached the 550 ms preview and 600 ms review goals on this machine with a warm cache.
The first MSI subset was slower with the parallel read. The full request includes other work in parallel,
so it does not save the entire time of the class reader. A separate comparison with `UNI_PREVIEW_DIGEST=1`
and `UNI_PREVIEW_REVIEW=1` matched the original `18d3f33` result (5,747 lines and 719,816 bytes).
That digest includes aggregate reference counts. The paired class tests above compare individual records.

## Next
- [Registry mentions](mentions.md) also search TypeLib, `DefaultIcon`, vendor keys and history lists. The read-only
  system report and the seeded sandbox section both skip covered references. Only the seed adds reviewed rows from the broad walk.
- Stage 5b is built: docs/who-references.md. It reuses this scanner through `references::find_no_disk(env, target, folder)` (the same places, no disk access at all, nothing is `missing`) and resolves its input itself (long, 8.3 and SUBST spellings, bare names of files in Windows folders in its own places).
- Stage 6 makes one kind removable at a time (docs/research.md section 7, row 6). Done: HKCU handler shells and, 2026-12-04, HKLM handler shells
  (docs/handlers.md; lab run 20261204-140212, `nsis-machine-svc` PASS). Firewall rules followed (docs/firewall.md). Next: TypeLib next to COM if wanted.

## Shortcuts
Each is a `// shortcut:` comment in the code.
1. Only handler shells, protocol and file-type keys (docs/handlers.md, docs/protocols.md) and firewall rules (docs/firewall.md) are removable; COM servers and event sources stay report only (`references.rs`).
2. Caps: text over 2,048 bytes is skipped; hard cap per kind before the disk, per-kind cap, unchecked cap (`references.rs`).
3. The `Security` event log is never read (`references.rs`).
4. Matching is lexical: no 8.3, junction or SUBST resolution (`references.rs`, `hits`).
5. Hosts: only rundll32 and msiexec; other arguments are not matched; msiexec's unquoted package path is cut at the first space (`references.rs`).
6. `wow32` redirects only two variables and System32; Sysnative and bare names are not resolved (`references.rs`).
7. The target is matched as written; 5b resolves its input itself and searches 8.3 and bare-name spellings only in its own places, so here 8.3, bare names and a host's own exe are still not found (`references.rs`, `find`).
8. Firewall: the local store, then the Group Policy and MDM stores (report only), raw resource names, `%VAR%` expanded with our environment (`references.rs`).
9. Handler places not read: DelegateExecute verbs, DefaultIcon, OpenWithProgids, UserChoice, extension keys (`references.rs`).
10. COM values not read: CodeBase, InprocHandler32, AppID, TypeLib (`references.rs`).
11. Event sources: classic ones only, no manifest publishers (`references.rs`).
12. Every scan reads every place again on a second thread; no cache (`scan.rs`).
13. References into a nested program's folder are dropped after the caps are applied (`scan.rs`).
14. Not shown in the result and history views; rows are grouped per kind and file in the GUI only (`app.js`).

## Collect-all (3j, docs/orphans.md)
`references::collect_all(env)` runs the same readers as `find_no_disk` (firewall, handlers with `DefaultIcon`, COM servers, event sources) with no per-program caps and returns every text with its place as `Collected`, the number of roots that failed to read, and the `References` it would have built. The finder's own behaviour is unchanged. Test: `collect_all_has_no_caps`.
