# Leftovers with no program (roadmap 3j, report only)

## What it is and is not
A report of folders that sit directly in Program Files, Program Files (x86), `%LOCALAPPDATA%\Programs`, ProgramData, `%APPDATA%`,
`%LOCALAPPDATA%` and `%LOCALAPPDATA%Low`, that no listed program owns, nothing on the system refers to, nothing runs from and nobody wrote to for
N days (default 30). It reads and writes nothing: no checkbox, no remove button, no quarantine. A row offers "Открыть папку" and "Кто ссылается"
(the `who` view with the path filled in), and the whole report can be saved as JSON. The report never says "safe to delete".
Removal is a later decision (the owner's word, see "Ship condition").

Code: `crates/core/src/orphans.rs` (types, readers, `find`, `csv`), `orphans/index.rs` (the reverse index of every text that names a root),
`orphans/disk.rs` (`look()` funnel, probes, the light walk, links), `orphans/rules.rs` (allow list, name rules, run-record judgements).
CLI: `uni orphans [--json|--csv] [--days N]` (rows as text, the summary and timing on stderr). GUI: tools menu "Остатки без программы"
(`views.orphans` in `ui/app.js`, commands `orphans_find`, `orphans_cancel`, `orphans_export` in `src-tauri/src/main.rs`).
Debug and ignored real-machine test: `cargo test -p uni-core --test real_system -- --ignored --nocapture real_system_orphans` (counts only, no names).

## How a pass runs
1. **Places are read once** (five reader threads under `std::thread::scope`, the main thread reads programs, run records, shortcuts, processes):
   `who::feed` (services, tasks, Run/RunOnce/policy Run, Startup, WMI, IFEO, Winlogon, AppInit, App Paths, handlers), `references::collect_all`
   (firewall, file-type and protocol handlers with `DefaultIcon`, COM servers, event sources, without the caps of the per-program finder),
   `msi` (component key paths, `Installer\Folders`, SharedDLLs, product codes), the vendor-key walk (depth 6, 300,000 keys, string values),
   environment variables of the user, other profiles' loaded hives (read only), and the Uninstall keys (any entry, listed or hidden).
2. **Every text becomes tokens**: a text that names a root (in any spelling) is cut at the root and the first component after it is the key in
   `Index` (class `Installed`, `Live` or `Vendor`, with its source). Matching is lexical and permissive: prefixes are cut at spaces (at most 16 per
   component and 32 occurrences per text, counted in the facts), so a doubtful match only removes a row, never adds one.
3. **Root forms** (`RootForms`): the canonical path of each root, the raw known-folder path, the process environment values (not in a sandbox), the
   registry `ProgramFilesDir` values, the 8.3 form (`GetShortPathNameW`) and the legacy junction aliases (`All Users`, `Application Data`,
   `Local Settings`, `Documents and Settings`; the profile-based ones always, the `<sys>\...` ones outside a sandbox). 28 forms on the owner's M1.
4. **Candidates** are directory entries at depth 1 of each root. A name that is not valid Unicode is counted in `unchecked` (`badName`).
5. **Exclusions in order** (the first that applies is `Excluded.reason`; the report keeps up to 2,000 excluded rows and counts the rest per reason):
   - `link` reparse point, Offline or Recall attribute (a cloud placeholder is never opened), a non-canonical name;
   - `protected` `safety::protected_reason` (including Scoop and Chocolatey roots, which 3i already put into `Folders.protected_roots`), a root
     itself, `%LOCALAPPDATA%\Package Cache` (3j treats it as protected on its own; making it protected product-wide is a separate change), the data dir
     and the folder of the running exe;
   - `known` the allow list `rules::KNOWN_*` by root kind and lowercase name;
   - `windows` owner TrustedInstaller, or the owner cannot be read (fail closed);
   - `owned` `Anchors::covering` (a listed program's folder; a container with a listed program inside is owned whole; drive roots and protected
     roots are dropped as anchors). A Scoop app is a listed program, so its folder anchors;
   - `installed` an Installed-class hit: MSI component, `Installer\Folders`, SharedDLLs, an Uninstall key's location, uninstall string, icon or modify
     path; a GUID-named folder whose GUID is an Uninstall key name, an MSI product code or a dependency provider or dependent;
   - `referenced` a Live or Vendor hit whose token probe is not dead;
   - `running` a process image lies inside;
   - `ranExists` (run records MuiCache, Compatibility Assistant, Layers, UserAssist): step 1 a record inside the folder whose exe exists (long and
     8.3 spelling); step 2 a record whose existing exe has a path component equal to the folder's squashed name, or one starting the other with at
     least 4 characters, or an exact non-generic child name (`<app>-updater` is judged as `<app>`);
   - `recent` the light walk meets an entry, or the folder itself, with max(mtime, ctime) within N days; a walk cut by the cap (200,000 entries),
     the deadline, an error or a placeholder counts as recent. The walk stops at the first fresh entry, never descends a reparse point and checks
     the cancel flag every 1,000 entries.
6. **Probes**: a reference token is probed component by component through `look()` (no `..`, no device names, no UNC, never across a link). Dead
   only on NotFound; access denied, a sharing violation, an invalid name or a link on the way is unknown, which counts as live. The token is tried
   whole, then cut at spaces from the right.

## Groups (`OrphanGroup`, in this order)
- **A `gone`**, "Похоже, программа удалена": a run record has a non-generic path component exactly equal to the folder's squashed name, its exe
  and its parent folder are NotFound on a fixed drive that is present, and the name has no strong hint. A record whose exe basename equals the
  basename of any existing run record (the program moved) or whose path has another component equal to a listed program's name or install leaf is
  demoted to C with a note (`generic_exe` skips `unins*`, `setup`, `update`, `helper`, `launcher` and similar names for this test, and `stem` mirrors
  .NET, so `.claude` has an empty stem).
  A gone record whose path has a version folder (`1.2.3`, `v1.2`, `app-1.2.3`, at least three components deep) is demoted too when the
  folder above it is not surely gone: the program updated itself into a new version folder (OneDrive on M2, 2026-12-12).
- **C `hint`**, "Похоже, относятся к установленным программам": strong (squashed equality of at least 4 characters with a program or publisher,
  or equality with the basename of a top-level exe of a listed program, from 3 characters) or weak (token subset, the same first word of at least
  4 letters, a prefix of at least 4; shown as «возможно»).
- **D `empty`**: no files.
- **B2 `binaries`**: nothing refers to it but an `.exe` or `.dll` is inside (a portable program never run here looks like this).
- **B `none`**: everything else.

B and B2 stay a count in the GUI (`SHOW_NONE_GROUP = false`, Q2) until the ship condition passes on a held-out machine; the CLI keeps them.
Facts on every row: size, files, newest write, exe and dll count, uninstallers directly inside, `saves` (a child named `Saved`, or the root is
LocalLow: pill «СОХРАНЕНИЯ?»), `shared` (machine-wide root and other profiles exist: pill «ОБЩАЯ ПАПКА»), the run-record paths that are gone, the
hint. No second level inside a vendor folder is looked at.

## Complete or not
A place that cannot be read whole makes the report incomplete and is named in `incomplete`: `uninstall`, `msi`, `services`, `tasks`, `wmi`,
`packages`, `references`, `runs`, `vendor`, `deadline` (60 s per pass, Q10) and `cancel`. An incomplete report hides groups A, B and B2 (a strip says
which places were not read); C and D, which claim nothing, stay. Denied subkeys, tasks hidden from a standard user, processes whose image cannot
be read, placeholders, cut walks and non-Unicode names stay as `unchecked` lines (the who-references model) and `otherProfiles` is a count: they do
not make the report incomplete. A cancelled pass returns nothing to the view; a second `orphans_find` while one runs waits for its result
(single flight in `OrphanSlot`).

## GUI
Tools menu, "Остатки без программы". The first open of a session starts the search, leaving and returning keeps the result, "Проверить снова" runs a
new one, "Отмена" stops it and shows nothing. Groups are collapsible (C and D closed by default); under "Не показаны" the excluded folders per
reason are listed up to 200 each. Every name and path goes through `vis()`. Harness shots `orphans`, `orphansopen`, `orphansbusy`, `orphansnone`,
`orphansinc`, `orphansun`, `orphansbidi`, self-test `orphanssb` (docs/ui.md).
Export: `ops::export_orphans` writes `<data dir>\reports\orphans-<createdMs>.json` (the only write the feature makes, only on the user's click).

## CSV (`uni orphans --csv`)
Columns are the owner's script's (`docs/measure/orphans.ps1`), so one `analyze` step reads both; columns the product does not know stay empty, the root
is a code (PF, PF86, LP, PD, RO, LO, LL), the stage is the exclusion stage or `9-report`, the facts and phases follow as `meta` rows. Control and bidi characters are removed and a leading `= + - @` gets `'` (no formula runs in Excel; test `csv_cells`).

## Allow list sources (`rules::KNOWN_*`)
Seeded from the owner's machine M1 (2026-12-11, 7 weeks old, training only) plus the script's findings; each later entry gets its machine and date
here. M2 (about 5 months) and M3 (about 1 year, held out) add entries only after their labelling.

## Measured on M1 (2026-12-12, read only, release `uni orphans --csv`)
28 folders: gone 11, hint 5, empty 4, binaries 0, none 8; 318 excluded (Link 9, Protected 14, Known 61, Windows 1, Owned 46, Installed 18,
Referenced 19, Running 1, RanExists 66, Recent 83). 1.5 s in the product (wall about 2 s); the debug test took 3.2 s (phases: roots 3 ms, places 925,
index 353, programs 252, judge 1,421, ran 39, walk 209). Complete. Facts: 28 root forms, 56,438 texts, 35,998 root hits, 650 index keys, 0 prefix cuts,
0 occurrence cuts, 817 run records (445 existing, 279 gone), 465 programs, 272 GUIDs. Unchecked: 1 key, 164 processes (elevated), 7 who places; 2 other
profiles. Against the script's CSV on the same machine: group A 11 of 11 (the same set); the differences are the allow-list additions, the `Zed` and
`music-transfer` fixes (see docs/bugs-scan.md), the protected `Package Cache`, `Local\Programs` not being a candidate itself and weak hints.
Labelled truth on M1 (my labels): A 11 of 11 true; B 4 of 13 true (31%), 4 of 8 on the seed list (50%).

## Measured on M2, M3 and M4 (2026-12-12, the owner's runs of release `uni orphans --csv`, labels mine)
| Machine | Time | A gone | C hint | D empty | B2 binaries | B none | A true | B and B2 true (P) |
|---|---|---|---|---|---|---|---|---|
| M2 (a 2-month-old profile) | 1.4 s | 8 | 6 | 2 | 2 | 21 | 8 of 8 | 5 of 23 (22%) |
| M3 (about 10 months) | 2.5 s | 6 | 11 | 3 | 3 | 28 | 5 of 6 | 9 of 31 (29%) |
| M4 (fresh: every folder changed within 30 days) | 1.7 s | 0 | 0 | 0 | 0 | 0 | - | - |
- Group A: the one wrong row was `Local\onedrive` on M3: OneDrive updated itself and its old version folder was gone; fixed by the version-folder
  demotion above. Pooled labelled A rows: M1 11, M2 8, M3 5 true and 1 fixed = 25, short of the 30 that would drop «Похоже».
- Groups B and B2 fail the ship condition by far (22% and 29% against 75%): the wrong rows are caches and shared runtimes (NuGet 533 MB, Electron,
  EasyAntiCheat, BattlEye, Java adapters, AMD installer logs), portable programs (Ghidra, Rufus) and unknown studio folders; the true ones are mostly
  game saves in LocalLow. B and B2 stay a count (`SHOW_NONE_GROUP = false`).
- Labels are by folder and path names only; which games and programs are really installed there was not checked.

## Ship condition and the measuring protocol
P = (O + S) / (O + S + L + W + U); unknown counts as wrong. Labels: O gone and not needed, S gone but holds saves or settings, L belongs to an
installed or used program (portable included), W Windows, a driver, a runtime or a shared component, U unknown.
1. **Group A**: no L or W on M2 or M3 and at most one U per 10 A rows; the word «Похоже» stays until the pooled labelled A rows reach 30 with no L or
   W (Q9).
2. **Groups B and B2**: on M3, P at least 75% with at least 10 rows; with fewer rows they stay a count. Fallback: ship A, C, D and the line "ещё N
   папок без доказательств".
3. **Time**: at most 10 s on M1 and 20 s on M3; the 60 s deadline never fires.
Protocol: Phase 1 the owner runs `docs/measure/orphans.ps1` (PowerShell 5.1, read only, never overwrites; `-out C:\temp\orphans-pc2.csv`, about a
minute; `-days`, `-walkAll`, `-noVendor`, `-maxSeconds`) on M2 and M3 and labels `cand` rows in Excel; Phase 2 after the build the owner runs
`uni orphans --csv > orphans-pc2-uni.csv` on M2 and labels the new rows, every L, W or U in A and every W anywhere becomes a rule fix or an allow-list
entry; Phase 3 the rules are frozen and the owner runs the product once on M3, which decides the ship condition and is not used to change rules
before the decision. The tables go here.
The removal stage (later, the owner's word): A and B at least 95% on M2 and M3 with pooled A rows of at least 30; every L and W row turned into a
rule; removal only as a hand-off to the existing forced removal (`force::check`, quarantine, restore), never a new delete path.

## Tests
- `crates/core/tests/orphans.rs` (8): every rule puts its folder where it belongs (`sandbox::seed_orphans` makes one folder per rule), a running
  process excludes its folder, the search writes nothing and the report round-trips as JSON, days decide what is recent, a cancelled search says so,
  an unreadable place makes the report incomplete, the CSV has the script's columns and escapes formulas, only the known roots are read (source scan).
- Unit tests in `orphans.rs`, `orphans/index.rs`, `orphans/disk.rs`, `orphans/rules.rs`; `who::feed` and `references::collect_all` have their own
  (no disk touched, no caps); `tests/who.rs` has a golden test (`who_find_unchanged_on_seed_who`, fixture `tests/fixtures/who-golden.json`) that
  guards `who::find` after the sink refactor.
- No lab scenario in stage 1: the pass reads only. The removal stage needs `orphans-handoff`.

## Shortcuts
See docs/shortcuts-scan.md, group "orphans" (16 entries). The main ones: depth 1 only, the seven roots of the current user, no cache between
passes, 60 s deadline, B and B2 withheld until the ship condition.
