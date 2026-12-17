# Registry mentions (roadmap 13b)

On a real machine, after an uninstall the review shows a card "Упоминания в реестре": every place in the registry that still names the removed program's folder and that no
other section of the review already offers or reads. It is **report only**: the card has no checkbox, no folder button and no removal path. Removal is a
later decision, after the measuring protocol below. Code: `crates/core/src/mentions.rs` (the walk and the report), `crates/core/src/env.rs`
(`MentionRoot`, `RootKind`), `crates/core/src/sandbox.rs` (`seed_mentions`), `src-tauri/src/mention_slot.rs` and `main.rs` (`mentions_reserve`,
`mentions_find`, `mentions_cancel`, `mentions_export`), `ui/app.js` (`mentionsCard`), `crates/cli` (`uni mentions`).

The seeded sandbox also exercises an integrated review. Only this test environment can add rows from the walk.
See [Sandbox review](#sandbox-review-s3) for the scope and the test commands.
[Next steps](mentions-next.md) lists the implemented stages, the offline worksheet and the remaining system checks.

## What is walked
One read-only pass (`KEY_READ`, never a write) over these roots, from `Env.mention_roots`:
- HKCU without `Software\Classes` (`RootKind::User`; the sandbox stand-in tests key `Software\uniinstaller-tests` is skipped);
- the user's classes, `HKCU\Software\Classes`, as its own root (`UserClasses`): it is a registry link to `HKU\<SID>_Classes`;
- `HKLM\SOFTWARE` in the 64-bit physical view (`MachineSoftware`): the `WOW6432Node` subtree is the 32-bit view, so one walk covers both;
- two single machine keys (`Machine`, not recursive): `SYSTEM\...\Session Manager\Environment` and `AppCertDlls`.

Not read: the rest of HKLM\SYSTEM (services, firewall rules and event sources have their own sections), other users' hives (never loaded), `HKU\.DEFAULT`.
In the sandbox the roots are the stand-in keys (`Env::from_sandbox_var`): base key, `UserClasses`, `MachineSoft`, `EnvMachine`; the stand-in hives of other users
(`Users`) are never walked.

**Registry links are never followed** (`REG_OPTION_OPEN_LINK`). A key is a link candidate when it has exactly one value (`SymbolicLinkValue`, REG_LINK), no
subkeys and a name length of at most 17; the candidate is confirmed by comparing the `NtQueryKey` name of the key opened with and without the link flag.
Measured: following the 78 links in HKLM\SOFTWARE walked 91,786 extra keys (the 85k-key 32-bit Classes tree twice).

## The WOW64 mapping
Registry reports use logical views (`registry.rs`). `mentions::logical(kind, rel)` maps a physical path to (view, logical path):
- `User` is never mapped (HKCU\Software is shared by both views; a literal `HKCU\Software\Wow6432Node` stays literal);
- `MachineSoftware`: `WOW6432Node\...` becomes view 32; `Classes\WOW6432Node\<X>` becomes view 32 `Classes\<X>` only for the five names Windows redirects
  (CLSID, DirectShow, Interface, Media Type, MediaFoundation); every other child of `Classes\WOW6432Node` is a literal key and stays view 64;
- `UserClasses`: the same five names under `WOW6432Node`.

In the sandbox, `MachineSoft\WOW6432Node\Vendor` and `MachineSoft\Vendor` are distinct HKCU keys.
The former reports as `MachineSoft\Vendor` in view 32. The candidate and its journal retain the actual HKCU
address for comparison and restore. The stand-in applies machine-wide expansion checks, including the 32-bit
expansion rule. Only vendor values are modeled there. A literal user `Software\Wow6432Node` never maps.

## The skip list
Not walked: `Classes\Interface` (both views), SideBySide, Component Based Servicing, `AppModel\StateRepository` (no program paths; about 200k keys).
`Installer\UserData` is walked (33k keys); only its `Components` values count, other UserData values are `installer` records and dropped.

## Needles and matching
The needles are the folder's spellings: the plan's confirmed folder (`DirStatus::Confirmed`) plus the forms recorded at `begin`. Matching is `who::names` with
the `references::squash` normalisation and its boundary rule: the match must start at the beginning of the text or after a quote, a `\`, a `~` or a binary
separator, and end at the end, a `\`, a quote or a separator. What is matched: value data (REG_SZ, EXPAND_SZ with `%VAR%` expanded, MULTI_SZ items), value
names, key names (`#` read as `\`, `/` as `\`), and REG_BINARY/REG_NONE up to 64 KiB decoded as UTF-16 at both byte alignments. A value over 64 KiB is not
read but its name is still matched (`ERROR_MORE_DATA` re-enumeration).

### Path forms (`Operation.path_forms`)
At `begin` and `begin_forced` the folder's long form and the long/8.3 component mixes (at most 16) are recorded, only when some component has a distinct 8.3
name: `PathForms { of, forms, cut }` (additive field, no schema bump, byte-identical manifest when absent). At review the forms are used only if the recorded
folder is the plan's folder (`norm(of) == norm(plan folder)`); a short form that now resolves (`GetLongPathNameW`) to another folder is dropped and reported
("Короткое имя папки теперь занято другой папкой"). `begin` records from `own_folder_raw`, which already passed `dir_problem` (it refuses 8.3 and junction
aliases). Measured: 22 of 43 folders on the owner's machine have a distinct 8.3 form; 2 hits were 8.3-only (`AppInit_DLLs`).

## What is dropped, in this order (counted, shown as numbers)
1. `offered`: the keys and values that are candidates of the plan (identified by physical key via `NtQueryKey` names; a key already gone falls back to the
   logical comparison with HKCU views folded).
2. `references`: the places the reference records already show (firewall, COM, event sources, handlers).
3. `targeted`: the subtrees and places the targeted sections read: Uninstall, App Paths, UserAssist and FeatureUsage subtrees (13a usage places);
   the exact keys Run, autoruns, AppCompat Layers, MuiCache; the default value of `shell\*\command` and `CLSID\*\InprocServer32|LocalServer32`;
   our own MSI product's components.
4. `installer`: Installer\Folders, SharedDLLs, `Classes\Installer`, `Software\Microsoft\Installer`, UserData outside Components.
5. `nested`: records that belong to another listed program whose folder is inside this one.

Overlap with 13a (AUMID usage traces): an AUMID key (`TileProperties`, `Notifications\Settings`, `Classes\AppUserModelId`) is not dropped as a place. When its
ID was recorded it is a plan candidate and is dropped as `offered`; an untied one is shown in the `windows` group.

## The groups
- `program`: the program's own records the targeted sections do not reach (vendor keys, TypeLib, `DefaultIcon`, OpenXR runtimes, Active Setup, ...).
- `installer`: another Windows Installer product registered a component inside the folder (`Installer\UserData\...\Components`); the owner product is named.
  Never removable.
- `windows`: a fixed list of Windows' own records (FeatureUsage, NotifyIconSettings, ConsentStore, GPU preferences, GameConfigStore, JumpList, WER, CloudStore,
  UFH, AppListBackup, TypedPaths, RunMRU, RecentDocs, ComDlg32, Shell bags, StartPage, Taskband, NGenService, AppModel, the 13a AUMID places, UserAssist,
  MuiCache), matched anywhere in the logical path.
- `other`: under another listed program's vendor key (`Software\<Vendor>` in HKCU, the first component under HKLM\SOFTWARE); the owner is named. A vendor is
  recognised by the vendor name of another installed program (names as written, trimmed, because `usable_name` rejects names ending in a dot).

Each hit is a `Mention { key, value (None = a key name matched), where (data|valueName|keyName), group, owner, list, binary, text, offered, ticked }`. `list` marks a value
with items outside the folder (never removable whole); `binary` marks a blob match.

## The report
`Mentions { opId, planMs, why, folder, spellings, formsDropped, formsCut, found, skipped{offered,references,targeted,installer,nested}, notWalked, userSkipped,
denied, deniedKeys (20 at most), vanished, tooLong, tooDeep, dropped, links, keys, values, ms, cut (deadline|keys|cancel), error }`. `why` is `noPlan`,
`package` or `noFolder`: no walk was made (Store and MSIX packages and programs without a confirmed folder get none). `complete()` is true only when nothing
was cut, denied, dropped or failed.

Caps (`Limits`): 20 s deadline, 1,500,000 keys, depth 64, 64 KiB data per value, 20,000 raw hits or 16 MiB of raw strings per worker, 3,000 visible rows per worker and in all, 8 threads over depth-2 work items (4 until roadmap 12: median 1472 ms on 4 threads, 1230 ms on 8, 1205 and 1226 ms on 12 and 16 for six folders; see docs/research-results.md section 12) (the
coordinator reads the root and depth-1 values). A key that vanishes during the walk is `vanished`, not `denied`.

### Another administrator
`user_roots_allowed(elevated, own_sid, shell_sid)`: when the window runs elevated as another account than the signed-in user, the user roots would be that
administrator's registry; they are skipped and the report says so (`userSkipped`). The sandbox is always allowed.

## GUI
For plans without `mentionIds` the window keeps the separate report. For an integrated plan, see [Sandbox window](#sandbox-window-s5).

The card sits after the references card in the review (not in the preview, not in the result or history). It starts by itself (Q1) once per review in
`scanOp` (`startMentions`) and is collapsed; the header shows a spinner and the summary ("11 упоминаний в 7 разделах", "проверено не всё" when partial).
Groups are collapsible. Rows are grouped by hive, view and the first three path components, with entries listed (50 at most) and pills "Список", "Двоичные данные", "Имя раздела".
Notes under the groups (since S6 of the simplify review, in one closed "Подробнее" `details`; the header description is the tooltip of the header) say what was not shown: spellings searched, short forms dropped, offered elsewhere, installer records, not walked, vanished,
dropped, links, the cut reason, "Не ищется: ..." and the key and time counts. "Проверить снова" walks again with `fresh`.
"Сохранить CSV…" saves the current search, including retained rows beyond the display cap. See [capture a trial](mentions-next.md#capture-a-trial).
Keys that could not be read (108 on the owner's machine, all Windows' own) are not mentioned in the window, neither in the notes nor as "проверено не всё" in the header
(the owner, 2026-12-16); `uni mentions`, `--json` and `--csv` still report them. A walk that was cut still says so.

The data-group names are `mentions` and `mentions-<group>`, never a plan group name: Ctrl+A in a card ticks `groupOf(data-group)`. A single cancel point is the
start of `render()` (`mentionsGuard`): leaving the review while the walk runs calls `mentions_cancel` once; an answer counts only for the (opId, planMs, seq)
it was asked for.

### The Tauri contract
`mentions_reserve(opId, planMs, fresh)` issues a ticket for the current review. `fresh` forgets the cached report of this plan.
If the page leaves while waiting for the ticket it retires it without starting a worker. `mentions_cancel(opId, planMs, ticket)`
retires only the current request, including a queued one. A later request supersedes a pending one.
`mentions_find(opId, planMs, ticket)` reads the operation and checks the plan timestamp. The slot shares a running walk
of the same key and cancels a walk of another key. Only one runs at a time, in the GUI process with its own token.
A worker checks its ticket after waiting. Publishing a result and cancelling take the same lock. A cancelled walk is never cached.

The page receives a `reportId` with the report. `mentions_export(opId, planMs, reportId, title)` checks that exact cached report
before and after a native folder picker. The core reopens the manifest and checks the store, plan and operation state.
The page supplies neither CSV content nor a destination path. A new search of the same plan gets a new id.
`mentions/export.rs` uses the same CSV and review check as the CLI. This adds nothing to stored operations or CLI JSON.

## CLI
`uni mentions <op-id>` reads a stored operation (its plan); `uni mentions --app <id>` previews the plan of a program that is still installed (a note says so,
the result is only a rehearsal); `--json` prints the report, `--csv` one row per mention (columns: kind, group, where, view, key, value, owner, list, binary, text, offered, ticked;
cells starting with `=`, `+`, `-`, `@` are guarded). A summary line goes to stderr.
CSV metadata also identifies the operation and plan, reports row count, partial search flags and the result of the
shared post-walk review check. The original columns stay in their original order. See [the worksheet guide](mentions-next.md).

### Eligibility measurements (mentions-remove S2)

CSV and JSON predict which records could be considered after an uninstall. They never add a candidate to a plan.
Text output is unchanged. The two new columns are empty on CSV metadata rows. The pre-existing `skipped.offered`
still counts hits already covered by ordinary plan candidates.

- `offered=yes` means the simulated record passed. A vendor value with no strong tie can pass with `ticked=false`.
- `waits` means a referenced path is still present. A waiting row is never ticked.
- `no: ...` gives the first rejection, including incomplete inventory or lack of a verified context.
- `--app` intentionally simulates absence of the program entry for measurement. Files, Windows ownership and the other programs are real.
  A stored operation also checks the live entry and launcher state. Neither mode can authorize a write.

The walk buffers raw hits. Each worker's visible row limit is applied after deduplication against the plan, targeted sections and nested programs.
The checks read the original registry names and current values. Binary hits, abbreviated identities, other programs' keys and paths, unverified owners
and TrustedInstaller-owned machine keys are rejected. A TypeLib containing a sibling Windows-only registration is shared. A directory inside
a nested Steam or RecompLauncher library is not attributed to the launcher, even after the game's registration disappears.

| Place | Unit tested |
| --- | --- |
| Non-reserved vendor under Software | Text value. A first-level product or publisher name, a value named by an owned path, Khronos or Mozilla NativeMessagingHosts can establish a tie. |
| ProgID DefaultIcon | The key if only the default exists, otherwise the default value. |
| TypeLib, Applications and Explorer verbs | The captured tree. Each library platform default and each selected verb's command must name the program. |
| User and machine Environment | One variable or a simulated list edit. Custom indirection in either Environment key is protected. Empty entries, order, value type and trailing bytes are preserved. |
| GPU preferences, Jump List and error reporting | A path-named value with the observed numeric settings, QWORD or DWORD format respectively. |
| NonPackaged consent and NotifyIconSettings | The path encoded in the key name or stored in ExecutablePath. A tray IconSnapshot alone proves nothing. |
| UFH SHC | A shortcut and executable in a multi-string. Both must be gone. |

### Read-only check of S2 (2026-12-17)

Release CLI, one machine. Of 123 non-package entries, 57 had a confirmed folder. All 2,971 rows matched the baseline build
on the original CSV columns, including multiplicity. No rows were dropped. The highest denied-key count was 108.
The median search reported 1,253 ms (baseline 1,116 ms), maximum 2,024 ms. Tests and compilation ran during part of the
repeat, so these numbers do not isolate the cost of the new rules.

| Result | Rows |
| --- | ---: |
| Passed and hypothetically ticked | 15 |
| Waiting for files | 445 |
| Outside the closed table | 2,471 |
| Nested game library | 15 |
| List outside Environment | 8 |
| Unsupported value | 7 |
| Another vendor | 6 |
| Binary or abbreviated identity | 2 |
| Shared path | 2 |

The first simulation attributed game records to their launchers (see `docs/bugs-scan.md`). After the exclusion, all 15 remaining
ticks were inspected. Twelve were consent or error-reporting records for earlier versions of one app, and three were file-type
icons pointing inside a development suite. No incorrect tick was identified in the repeat. This is a sample of only two products.

A separate `--json` check of eight completed or partially completed operations skipped one package. Four had no hits.
The other three had 17 hits combined, two simulated ticks, three waiting and twelve rejected. These historical reads are
not labelled post-uninstall trials. The multi-machine and held-out checks below remain open.

## Sandbox review (S3)

The product on a real machine remains subject to the [owner's measuring protocol](#measuring-protocol-before-any-removal-owner).
`mentions/review.rs` requires both sandbox mode and a valid HKCU test branch. A plan flag, a CSV file or a
registry path copied from a report cannot enable it. Machine places in the sandbox are per-fixture HKCU stand-ins.

1. `ops::scan_leftovers` starts a read-only walk next to the reference prefetch, only after the native and live-entry
   checks. A preview never starts it. In `scan_pre`, a forced folder, a Steam library entry or a changed guess starts
   the read for the confirmed directory. A package, a manager operation, an unconfirmed folder and a file-only pick
   get no integrated rows. An incomplete inventory withholds the section.
2. Section K5 runs after the targeted sections, including usage traces. It uses the closed table above and raw identities.
   A key offered whole, including a key only waiting for files, covers its descendants. A blocked parent with another
   reason can leave a separately verified value. A whole key also cannot shadow an earlier candidate inside it.
   An untied vendor value needs a manual selection. An existing referenced file yields a block with its path, so
   the ordinary rescan hint works. Paths, installer records and unrelated keys keep their existing rules.
3. `Plan.mentionIds` holds the additional IDs. An empty array records a completed section with no eligible records.
   `Plan.mentionsCut` gives the reason for an incomplete search. Both fields are optional and omitted from legacy plans.
   A missing section gives no extra permission. The operation and targeting protocol and schema number are unchanged.
4. Apply repeats the live checks on the exact unit, including its type, group, install folder, launcher state, other programs
   and registry ownership. It compares the identity, saves the normal backup, then compares it with the live record again.
   A lifted parent key runs before its separately reviewed values. A value already removed with that key needs no second copy.
   A changed record, an unverified owner or an invalid unit cannot be accepted by lifting a previous file-related block.
5. Restore uses the journalled target and backup even after a rescan. The exact shape and sandbox address are checked
   before the ordinary key merge or value restore. Same-hive registry links cannot redirect a write to another fixture.
   Older readers lack these shape checks and can refuse to restore a new row. Use the build which made the backup.

Run `cargo test -p uni-core --test mention_rows --test mentions` for the sandbox coverage. The separate timing test
`cargo test --release -p uni-core --test mention_rows review_timings -- --ignored --nocapture` warms each operation
once and measures three reviews, including the plan save. The fixture size does not model a real HKLM registry.

### S3 verification on 2026-12-17

| Seeded sandbox review | Before K5, ms | With K5, ms | Mean change, ms |
| --- | --- | --- | ---: |
| Sandbox Notes | 37.23, 39.95, 41.21 | 59.41, 63.65, 61.28 | +21.98 |
| Forced portable folder | 28.29, 26.20, 30.83 | 35.53, 33.47, 27.77 | +3.82 |
| Steam stand-in | 27.04, 25.38, 27.81 | 26.68, 25.35, 25.80 | -0.80 |

A separate release run of `real_system_mentions` on 57 installed programs checked the report only. All 224 HKLM hits
marked eligible or waiting had readable owners other than TrustedInstaller. All walks finished with no cut.
They averaged 1,433 ms with a maximum of 1,968 ms while workspace tests ran. This gives no measurement of a
real uninstall or elevated write and supplies no labelled trials for the removal protocol.

## Environment list edits in the sandbox (S4)

Both Environment stand-ins support removal of direct entries in a semicolon-separated string. For example, an uninstalled
program under `D:\Apps\Example` leaves `A;;D:\Apps\Example\bin;B`. The edit produces `A;;B`. Other pieces keep their
spelling and order. The original string type and all bytes from the first UTF-16 NUL onward survive, including odd trailing bytes.
A malformed string or an element with unbalanced quotes stops the edit. A reference via a variable defined in either Environment
key stays in the list. Only direct owned paths are tested for references to other programs and file presence.

The keys `Path`, `PATHEXT`, `ComSpec`, `windir`, `TEMP`, `TMP`, `OS`, `PSModulePath` and `DriverData` never lose the variable itself.
`Path` uses the list operation even for a single entry. Removing the last piece leaves the variable present with empty text.
Ordinary whole non-reserved variables use the value rule. No environment-change message is broadcast.

- A list uses `Group::Registry` and `RegRevert`. Its `previous` is the proposed retained list. Apply independently regenerates the
  edit and compares the entire target, including the proposed bytes. The write handle checks the live bytes once more.
  `Reverted` tells verification that the variable is supposed to remain. Install-trace reverts keep their confirmation.
- Restore writes the exact backup over the exact edited value. When a user has since changed the list, restore keeps the
  current bytes and appends only the missing original pieces, once per case-insensitive spelling. It keeps any new entries.
  A missing variable, a different type, invalid current text or an oversized result gives `Conflict` with the removed entries.
- An interrupted edit followed by a third value keeps its backup on retry. The item reports `Changed` and can be restored.
  The final query and write are separate Windows calls. Another process can still change the variable between them.

`cargo test -p uni-core --test mention_lists` exercises these rules. `cargo test -p uni-cli --test flow` checks a CLI
review, selection and restore through the normal plan and history tokens.

## Sandbox window (S5)

The presence of the `mentionIds` array, even when empty, suppresses the report card and its separate search.
The two existing groups contain the new rows. Registry-only reviews count records in the heading and bottom bar.
An untied value starts unchecked with the "ВРУЧНУЮ" label. Select it individually. Ctrl+A and the group checkbox
skip it when adding rows. Clearing the group clears a manual selection too.
A waiting row identifies the path in its description and in the manual override dialog.
A partial search displays one warning with the reason in the tooltip and accessible text. Even an empty partial review
offers another scan. Denied-key counts remain in the CLI.

A list edit shows the exact entries being removed and the user or machine scope. It bypasses the trace revert question
only for a marked registry row with a valid list edit. A real trace revert named `Path` still asks. The result shows
"Убрано" and can reconstruct the entry names from the backup after a rescan. Restore explains an append or conflict.
`tools/ui-harness/selftest.py mentrowsself mentionsself` covers both paths with mock data.

## Measurements (owner's machine, 16 logical CPUs, read only, not elevated, 2026-12-12)
Plan phase (one-thread probe): HKCU 8,950 keys 129 ms, the user's classes 9,234 keys 121 ms, HKLM\SOFTWARE 368,913 keys about 5.1 s; with the skip list and 4
threads 761-768 ms; with `Installer\UserData` walked again 177,118 keys and 1,187-1,189 ms. 108 HKLM keys are unreadable without rights, 0 in HKCU.
Pre-uninstall hits for 43 programs: 2,349 after the skip list, 0 false matches (the boundary rule); 144 rows in 16 programs were the program's own
registration the targeted scan misses (vendor keys, OpenXR, Google Update, TypeLib, `Clients\StartMenuInternet`, ...).

Product phase, `real_system_mentions` (release build, `cargo test --release -p uni-core --test real_system real_system_mentions -- --ignored --nocapture`, 58
programs with a confirmed folder): **mean 1,325 ms, worst 1,417 ms per program**, 176,247 keys walked, 79 links skipped, 108 denied keys, `cut` none for all.
Mentions in all: program 636, installer 297, windows 2,080, other 27 (pre-uninstall state: the programs are still installed, so the preview does not offer
their keys and the numbers are an upper bound of what a review shows). Outliers: Visual Studio Build Tools 2022 has 1,850 `windows` mentions, all of them
`.NETFramework\v2.0.50727\NGenService\Roots\<file>` values (one row, 50 entries listed); Visual Studio Code 286 `program` (145 more are reference records);
one program has 238 `installer` records. The test prints counts only, never names.

## Measuring protocol before any removal (owner)
Labels per row: **O** the program's own record, safe to remove as a unit after the uninstall; **S** the program's entry inside a shared value or blob;
**W** Windows' record about the program; **H** another program's or the user's history naming the folder; **L** belongs to something still installed;
**F** a false match; **U** unknown (counts as wrong). The counting unit is (program, top key), a unit takes its worst label, no program may supply more
than 20% of the units of a decision.
1. Phase 1 (done, read only, pre-uninstall): the measurements above.
2. Phase 2: on at least two machines, at least 10 real uninstalls of different installer kinds (NSIS, Inno, MSI, Squirrel/Electron, Steam), deliberately
   including suites and shared parents (an NVIDIA component, Visual Studio Build Tools, an Office-like suite product, a Steam game in a library, a runtime).
   At the review, before "Удалить выбранное", use "Сохранить CSV…" or `uni mentions <op-id> --csv`. The owner labels every row in the
   [separate worksheet](mentions-next.md#capture-a-trial). Use `prepare --blind` to withhold the predictions and `status` to locate
   missing labels and F/L/U cases. Every F, L and U becomes a rule fix and a test before phase 3.
3. Phase 3 (rules frozen): at least 5 more uninstalls on a held-out machine, labelled the same way, including one suite.
4. Removal-stage condition (the owner decides): in group `program` the Wilson 95% lower bound of the O share among units is at least 0.90, units from at
   least 10 programs, 0 F and 0 L units on the held-out machine; `installer`, `other`, `list` and `binary` rows never removable; `windows` rows only through
   exact usage-trace rules (docs/usage-traces.md), never through this report; removal only as ordinary `RegValue`/`RegKey` candidates with backup and
   restore, never a new delete path, never preselected. Time: median walk at most 2 s, the 20 s deadline never fires.

## Tests
- `crates/core/src/mentions.rs` and `mentions/places` (unit tests): the WOW64 mapping table, value decoding (both byte alignments), the `#` key-name form, skip-list prefixes, the
  user-root rule, places and shapes, name boundaries, the CSV columns and the formula guard, current-user root identity, game libraries, environment indirection and byte-preserving list edits.
- `crates/core/tests/mention_rows.rs` covers the integrated review, identity changes, reinstall and Steam, forced removal,
  overlapping targets, interrupted writes, partial walks, old plans, tampered units and byte-for-byte recovery.
- `crates/core/tests/mentions.rs` (21 tests, sandbox): every rule puts its place in its group; the machine stand-in maps the views; a nested program is not a
  mention of the suite; our own product is targeted and another one is shown; the walk writes nothing; the JSON round trip and a manifest without forms
  staying byte-identical; the CSV; spellings recorded at `begin` find a mixed spelling after the folder is gone; a short name now taken by another folder is
  dropped; a failing install-location gate records no forms; no walk for a package, without a folder or without a plan; what the scan offers after an
  uninstall is dropped; the caps and cuts; cancel; a key deleted during the walk is vanished; a deep chain is cut and long names are bounded. Measurement fixtures cover owned, waiting, foreign and shared records in the table above.
  The explicit selection check backs up just the untied value and compares the seed after restore.
  The window export test checks 55 values, formula guards, the original snapshot and stale plans. Short walks observe early cancellation.
- `src-tauri/src/mention_slot.rs` covers sharing, cancellation before dispatch and at publication, stale tickets, `fresh` and replacement during the picker.
- `real_system_mentions` (ignored, read only): read-only previews without integrated rows, eligible HKLM records with a known owner other than TrustedInstaller, no duplicate rows, no mappable `WOW6432Node` in HKLM paths, `cut` none, at least one link, fewer than 300,000 keys.
- `crates/core/tests/mention_lists.rs` covers list edits, interruption, conflicts and restoration after later changes.
- UI tests include `mentionsself`, `mentionscancelself`, `mentionscsvself` and `mentrowsself` (docs/ui-mocks.md). The `registry-trail` scenario checks the
  read-only guest views and a separate seeded round trip under rule 49 (docs/lab-scenarios.md).

## Shortcuts
The list is in docs/shortcuts-reports.md, group "Registry mentions". The orphans pass keeps its own vendor-key walk; 13b did not replace it.
