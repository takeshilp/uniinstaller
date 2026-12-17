# Look-alike folders (roadmap 13: report, and removal of two rules)

Folders in the AppData and ProgramData roots whose names are a deterministic variant of a listed program's name, found by four fixed rules, shown on the review as a card
"Папки с похожим именем. Мы их не трогаем — проверьте сами" and listed by `uni lookalikes`. The rules `suffix` and `noPublisher` are **report only**: such a row is never a candidate, never removed, moved or restored, and no
score, anchor, evidence or hard block of the scan changes. Rows of `otherVendor` and `squashed` are **offered for removal since 0.11** (`lookalike::OFFER = true`, Weak, pre-checked like every unblocked row since D1, section "Removal (S2b)" at the end of this file). The code is `crates/core/src/lookalike.rs`;
`Plan.lookalikes` (`Vec<Lookalike { path, rule, userData }>`, `serde(default, skip_serializing_if = "Vec::is_empty")`) carries the rows.

## Why
The exact-name rule (`<root>\<name>` and `<root>\<publisher>\<name>`) misses folders that belong to a program under another spelling. Measured on the owner's machine (read only,
2026-12-12, 102 listed registry programs): 13 rows, all 13 judged true by the owner's agent (they hold the program's own cache, settings or logs); two hold data (Chrome's
`User Data`, South of Midnight's `Saved\SaveSystem`). Real leftovers of removed programs are the same shape: that is why it is a report on the review.
The first machine justified a report. Measurements on other machines and the owner’s decision below narrowed the removal offer to two rules.

## Who gets rows
Registry programs only. Not a forced removal, not a Store or MSIX package (common names such as "Photos"), not a program whose publisher is Microsoft (`scan::is_microsoft`), not a
Scoop or Chocolatey program (`manager::is_manager_id`). The names are `name_variants`, the publishers `publisher_variants`. **Every name, remainder and folder name must have at
least 4 letters and digits** (`squash_name`: lower case, letters and digits of every script) and must not start with `.` or hold `+` or `#` (`.minecraft`; `Notepad++` and `C#`
name other products, so such names compare exactly only, and exactly is the scan's own rule).

## The four rules (`lookalike::matches`, pure functions of names; the first that fits names the row)
| Rule | Shape | Example (measured) |
|---|---|---|
| `squashed` | `<root>\<leaf>` or `<root>\<publisher>\<leaf>`: the leaf is not an exact match and its squashed form equals the program's | `Local\NoHesiLauncher` for "No Hesi Launcher", `Local\SouthOfMidnight` |
| `noPublisher` | the name starts with the first word of a publisher (3 letters or more) and a space; the rest `r` is the extra name. A one-word `r` only under the publisher's folder (`<root>\<p>\<r>`), a longer `r` also at `<root>\<r>`. `r` must not be made of generic words (`GENERIC_REST`: launcher, client, software, service, ... and Russian диск, браузер, клиент, ...) and **no other listed program may have `r` as a whole word of its name** (the sibling guard: "Firefox Developer Edition" keeps `Mozilla\Firefox` out of "Mozilla Firefox"'s rows, "Adobe Acrobat Reader" keeps `Adobe\Acrobat` out of "Adobe Acrobat") | `Roaming\G HUB` for "Logitech G HUB", `Local\Google\Chrome` for "Google Chrome" |
| `otherVendor` | `<root>\<parent>\<leaf>`: the leaf equals or squash-equals the name, the parent is not a publisher variant (that is the exact rule), not in `NOT_A_VENDOR` (microsoft, windows, packages, programs, temp, tmp, common files, crashdumps, virtualstore and the tool managers uv, pip, pipx, npm, npm-cache, pnpm, pnpm-store, yarn, nvm, fnm, volta, conda, .conda, jetbrains, nuget, pypoetry, hatch, deno, bun) and not in the allow list of `orphans::rules` for that root | `ProgramData\ASUS\ROG Live Service`, `Local\Moonshot\Kimi`, `Roaming\Virtual Desktop, Inc\Virtual Desktop Streamer`, `LocalLow\Funselektor\over the hill` |
| `suffix` | depth 1: the leaf minus a trailing `-updater` and/or `-desktop` (at least one) squash-equals the name | `Local\obsidian-updater`, `Roaming\kimi-desktop`, `Local\kimi-desktop-updater` |

## The listing and what is dropped
`lookalike::listing` reads the four roots (Roaming, Local, LocalLow, ProgramData) two levels deep with `FindFirstFileEx` (`orphans::disk::list_dir`): folders only, no reparse
point (a junction is never listed and never entered), names that are not Unicode skipped. It **fails closed**: a root that cannot be read or holds more than 20,000 entries gives no
rows; a folder that cannot be read or holds more than 20,000 children gives none below it. About 15 ms warm (266 top folders, 5,612 children). It starts in `scan::prefetch` (only for a
program that gets rows) and is joined at the end of the scan.

`lookalike::find` drops a row when its path is, holds or lies inside: any path candidate the scan produced, the confirmed install folder; when `Anchors::covering` names it (another
program's install folder, file or settings folder); or when it lies inside another program's install folder or settings folder (`anchors.dirs`, `anchors.data_dirs`). Sorted by path,
at most 50. `userData` is a shallow read of one level (never a walk: `Google\Chrome` holds hundreds of thousands of files): the folder's own name or one of its direct children is in
`DATA_DIR_NAMES` (`User Data`, `Profiles`, `saves`, ...). `Anchors` and `anchors_of` are untouched, so none of the nine `anchors_of` callers sees a change.

## GUI
`lookalikeCard` in `ui/app.js` (`#lookalikes`), before the saves card: the path, the rule in words (`S.lookalikeRule`: `squashed` "имя без пробелов и знаков", `noPublisher` "имя без
названия издателя", `otherVendor` "в папке другого производителя", `suffix` "папка обновлений или настольной версии", anything else "похожее имя"), the data warning in the same row
("похоже на ваши данные (профили, сохранения)") and one "Показать в папке" button; no checkbox. Harness: the shots `lookalikereviewsb` (light, dark, glass) and the self-test
`lookalikesb` (10 checks).

## `uni lookalikes [--json|--csv]` and the measuring protocol
Read only. For every listed registry program it runs `ops::preview` and prints the rows of `Plan.lookalikes`; the CSV has `app,name,publisher,path,rule,userData,label,note,offer,userDataLikely,entries` (the last three are S2b's; cells
cleaned by `orphans::csv_cell`: control and bidi characters removed, a leading `= + - @` quoted). It is the product's own code, so what the owner labels is exactly what a removal would
offer (a PowerShell copy of the rules, like `docs/measure/orphans.ps1`, could drift). The run takes about a minute (one preview per program).

**Protocol.** On each machine: `uni lookalikes --csv > lookalikes.csv`, then fill `label` for each row: `true` (the folder is this program's own or its leftover), `false` (another
program's or the user's), `data` (true, but it holds the user's data: profiles, saves, documents), `unsure`. M2 = the second machine's run, M3 = the third. After M2 the rules are fixed
(a false row means a rule or a list changes, with a test); M3 runs with the rules frozen and decides.

## Measured (2026-12-12, owner's machine, release build, 102 programs, 13 rows, 61 s)
| Rule | Rows | Label |
|---|---|---|
| `squashed` | 2 | `Local\NoHesiLauncher` true; `Local\SouthOfMidnight` true, **data** (`Saved\Config`, `Saved\Logs`, `Saved\SaveSystem`; `userData` is not set: the child is `Saved`, which `DATA_DIR_NAMES` does not know) |
| `noPublisher` | 2 | `Roaming\G HUB` true; `Local\Google\Chrome` true, **data** (`User Data`, `userData` set) |
| `otherVendor` | 6 | `ProgramData\ASUS\Armoury Crate Service`, `Local\ASUS\Armoury Crate Service`, `ProgramData\ASUS\ROG Live Service`, `Local\Moonshot\Kimi`, `LocalLow\Funselektor\over the hill` (a Unity player log, no saves), `Roaming\Virtual Desktop, Inc\Virtual Desktop Streamer`: all true |
| `suffix` | 3 | `Local\obsidian-updater`, `Local\kimi-desktop-updater`, `Roaming\kimi-desktop`: all true |

13 true, 0 false, 2 of them data. The decoys of the first survey no longer appear: `Roaming\uv\python` for "Python" (tool-manager parent), `Software` for "AMD Software" (generic rest).
Real dump (`real_system_preview_dump`, 102 programs, previews and reviews): 19 `LOOKALIKE` lines (10 programs: the preview, and the review where the program has a launch) and 14 `SAVES` lines, every candidate line byte-identical to the build before.

**Cost** (release, warm, 4,271 entries listed): the listing 16 ms (34 ms the first time) on the prefetch thread; the rules and the drop checks 1.1 ms per program on the scan's thread
(`lookalike::tests::real_cost`, ignored, read only: 102 programs in 112-122 ms). Preview medians of `real_system_preview_timing`, base and this build alternating, 135 rows: 535 and 601 ms
(base), 600 and 570 ms (new); p90 814 and 816, 1,381 and 809 ms. The difference is inside the spread of the base build against itself, so the ship condition "not slower by more than
10 ms" is met by the direct measure (about 1-2 ms on the scan's thread) and not provable by the medians on a machine this noisy.

## Tests
- Unit (`lookalike.rs`): `rules_find_the_measured_folders` (12 rows of the measured shapes), `rules_leave_the_decoys_alone` (the sibling guard, tool managers, `Temp`, `Programs`, `Microsoft`,
  `Packages`, `.minecraft`, `Notepad++`, generic rests in two scripts, a 3-letter name, a Cyrillic name whose Latin part equals a folder, the program's own exact place),
  `a_known_vendor_folder_is_not_a_vendor`, `rows_drop_what_the_scan_knows`, `listing_is_two_levels_and_fails_closed`, `csv_cells_are_sanitised`.
- Sandbox (`tests/scan.rs`): `lookalike_folders_are_reported_per_rule_and_change_no_candidate` (one folder per rule, the decoys, another program's settings folder, `userData`,
  candidates equal with and without the folders, a junction at a rule's place, a Microsoft program, a forced removal and a package get none, no `lookalikes` in the JSON when empty),
  `your_files_are_reported_for_every_program_and_never_offered` (the "your files" card, docs/launchers.md).
- `scan::prefetch_equals_scan_without_it` covers the listing started in `prefetch`.

## Measured on four more machines (2026-12-12, `uni lookalikes --csv`, labels by the dispatcher from names and paths)
| Machine | Rows | True | False |
|---|---|---|---|
| M2 | 10 | 10 | 0 |
| M3 | 28 | 27 | 1: "Copilot" (publisher "Корпорация Майкрософт") -> `Local\csdevkit\copilot`, the VS Code C# Dev Kit's folder; the Microsoft exclusion knew only English (fixed: `scan::is_microsoft_any`) |
| M4 | 2 | 2 | 0 |
| M5 | 50 | 50 | 0 |

Pooled with the owner's machine (M1, 13/13), per rule: `otherVendor` 61 rows, 60 true (98%); `squashed` 22/22; `suffix` 12/12; `noPublisher` 8/8. The removal gate below
(at least 20 rows and 90% per rule) is met by `otherVendor` and `squashed`, not yet by `suffix` and `noPublisher`. Notes for the removal design: one game listed twice (PEAK,
two entries, one folder) must block its folder as shared; `ProgramData\Epic\EpicGamesLauncher` holds the manifests of installed Epic games; many rows hold user data
(browser profiles, saves). Every row belongs to an installed program: precision on the leftovers of removed programs is not measured.

**Re-measurement with the offer columns (0.9.1, 2026-12-13).** M3 again: 27 rows, all true (the localized Microsoft row is gone); `offer` weak 19 (4 with
`UserDataLikely`), report 5, blocked 3 (an unreadable ProgramData folder `Unverifiable`, a Steam folder `SharedWithOtherApp`, a 10,000-entry browser folder `TooLarge`). M2 again:
10 rows, all true; weak 7 (4 warned), report 2, blocked 1 (`TooLarge`). M1: weak 5, report 5, blocked 2. **No offered row belongs to another program.** The data condition is still
not proven: the CSV cannot show what an offered folder holds, and some unwarned offered rows are of a kind that often holds user data: Unity `LocalLow\<vendor>\<game>` folders
(2, 3 and 20 entries; Unity saves there under any file name, which `data_marks` does not see), a VPN client's server configurations (81 entries) and a game's `Roaming` folder.
**The owner's decision (2026-12-13):** turn `OFFER` on, and first warn on **every** offered row under `LocalLow` (`lookalike::likely_data`: the root is LocalLow, or
`data_marks`). With that, the two Unity rows carry `UserDataLikely` (-35, the data warning in words); the VPN folder and the `Roaming` game folder do not (no save mark there), they
stay Weak and ticked like every unblocked row (D1), and their removal goes to the quarantine and can be restored.

**A sixth machine (M6, 0.9.1, 2026-12-13).** 15 rows, all true; weak 11, report 4, blocked 0. No offered row belongs to another program. 0.9.1 warned four of them (a game's saves, OBS settings, two games' folders); two `LocalLow` rows were unwarned (`miHoYo\Genshin Impact` and `ZeekerssRBLX\Lethal Company`, the latter holds the game's saves) and are warned since 0.11 by the `LocalLow` rule above. Pooled over six machines, `otherVendor` and `squashed` stay at 100% true on every re-measured machine.

**A seventh machine (M7, 0.9.1, 2026-12-13).** 18 rows, all true; weak 13 (7 with the data warning), report 2, blocked 3 (Epic's `ProgramData` and `Local` folders as siblings of the Prerequisites entry, `Roaming\ModrinthApp` over 10,000 entries). No offered row belongs to another program. Two `LocalLow` rows unwarned in 0.9.1 (Petit Planet, Pyromaniac) are warned since 0.11. `Local\Yandex\YandexBrowser` (8,457 entries, the browser profile) is offered Weak with the data warning, so under D1 it is pre-ticked once the browser is uninstalled; the 10,000-entry `TooLarge` block is what stopped the same folder on M3. **The owner's decision (2026-12-14):** keep it so; a browser profile is pre-ticked like every unblocked row (D1), with the data warning.

## Removal (S2b, switched on in 0.11)
**The switch.** `lookalike::OFFER` is `true` (it was `false` until the owner's decision of 2026-12-13). `offering(env)` is `OFFER || env.sandbox || ON`; `ON` is set only by `lookalike::allow_in_guest()` (`uni-lab`, after its guest check, like the
firewall switch) and `lookalike::measure_only()` (read-only callers: `uni lookalikes`, the second pass of the real dump). A test greps `src-tauri/src/*.rs` and `crates/cli/src/flow.rs`
and fails if either calls them. With the switch off a real plan has no look-alike candidate, the report rows are what they were, and the real dump is byte-equal to the build before
(measured, below). Since the switch is on, `offering` is true everywhere and `allow_in_guest`/`measure_only` change nothing; they stay for a switch turned off again.

**What may be offered.** Only the rules `otherVendor` and `squashed` (the two that met 20 rows and 90%). `suffix` and `noPublisher` stay report only. The offered row is a new group
`Group::Lookalike` with the evidence `EvidenceCode::Lookalike` (`detail` = the rule's JSON name), both appended last to their enums, **no `serde(other)`**, SCHEMA stays 2: an older build
that opens such an operation lists it `Broken` (no real-system plan has one while the switch is off). The weight `W_LOOKALIKE = 15` is below `REVIEW_AT` (a `const` assert), so the
unblocked row is Weak (-35 more with `UserDataLikely`). It follows [the usual selection rules](safety.md).
`scan::heuristic` ignores the evidence, so it never lifts a far `TraceCreated`. In
`scan_pre`, after the other sections, `take_offered` moves the offered rows out of the report into candidates: a row inside another removable row is dropped (`nested` in the CSV),
at most `OFFER_ROWS = 20` per plan (the rest `over-limit`; blocked rows count). Look-alike candidates never take part in `holds_found` or the nested drop of the other groups.

**The judgement** (`lookalike::problem`, run by `eval_path` at scan and again at apply; the first that fits blocks, and a block no longer stops the walk: a blocked row is walked too, within the same `LOOKALIKE_WALK_MAX` budget, so it has an identity, a size and the data warning, which a row the user lifts by hand needs; a lift never reaches a `NonCanonicalPath` or `OtherVolume` row, docs/safety.md "Lifting a block by hand"):
not offering -> Unsupported; the target is not a folder, or a link (`look_link` Unknown -> Unverifiable); not `eligible` (a forced removal, Microsoft, a package, a manager program);
not at depth 1 or 2 under Roaming, Local, LocalLow or ProgramData; a ProgramData row only when the program has an HKLM source ("a folder shared by every user of a program installed
for one user"); the name must still be `Squashed` or `OtherVendor` against `Subject::new(app, &[])` (a forged row of another rule fails); then, against the **anchor side**
`Anchors.names` (the other programs' names, wider than the candidate side): equal to another program's name (also its `-updater` and `-desktop` forms), a parent that is a tool prefix
of one (4 letters or more), a sibling token contained in another program's name, a remainder, or a folder holding a child named like another program: `SharedWithOtherApp`; inside any
`anchors.dirs`, `derived_dirs` or `data_dirs`: `SharedWithOtherApp`; the install folder is, holds or lies in it: `OutsideAllowedZone`; Epic's `Data\Manifests\*.item` inside (the
install records of other games): `SharedWithOtherApp`. Every read is bounded and **fails closed**: a link, a read error or too many entries is `Unverifiable`, never "fine".

**The walk and the data warning.** `eval_path` walks an offered folder with a budget of `LOOKALIKE_WALK_MAX = 10,000` entries (over it: TooLarge, "more than 10000 entries (a folder
named like the program)"). `likely_data` sets `UserDataLikely` for every offered row under `LocalLow` (the owner's decision, above), and otherwise
`data_marks` (bounded) sets it when it finds a folder `saved`, `savesystem`, `saveslots`, `savedata` or `savedgames`, or a file
`steam_autocloud.vdf` (a read error counts as data). That is the correction to the old gate: its data condition ("no `data` row outside `userData`") is **not measured on M2 to M5**
(their labels carry no `data` column), and `squashed` **fails it on M1** (`SouthOfMidnight` holds `Saved\SaveSystem` and `userData` did not mark it); `UserDataLikely` now marks it, which is
why the offered row can warn.

**Pre-ticked like every unblocked row (D1).** The row is Weak, so it shows the rule and the
data warning in words instead of "слабое совпадение". The CLI: `--confirm-lookalike` is accepted and ignored (no longer needed), and `--select default` includes the row like any other (`docs/cli.md`).

**Apply and restore.** Apply judges again from the stored row (the sibling registered after the scan blocks it); a changed folder is `Changed`; a tampered row (depth 3, Program Files)
is `Blocked`. The folder goes to the quarantine like any other path and is restored whole; **restore ignores the anchors** (`tests/lookalike.rs`).

**`uni lookalikes --csv`** adds three columns after `note`: `offer` (`report`, `weak`, `blocked:<code>:<detail>`, `over-limit`, `nested`), `userDataLikely` and `entries` (walked entries, to size the
budget). The command calls `measure_only()`, so it shows what a removal would offer without a sandbox. The real dump (`UNI_PREVIEW_OFFER=1`) writes a second file `<dump>.offer` after
`measure_only()`; the first pass is the byte-equal check.

**Before the switch went on** (done 2026-12-13): `uni lookalikes --csv` re-run on M2 and M3 with the new columns: no `weak` row is another program's; the
`data` column was replaced by the owner's choice of the `LocalLow` warning. Lab scenario `lookalike` (rule 46; see docs/lab-scenarios.md) proves the real flow in the guest.

**Tests.** Unit (`lookalike.rs`): `anchor_side_is_strictly_wider`, `problem_refuses_other_places`, `problem_sees_the_other_programs`, `problem_reads_fail_closed`, `epic_records_block`,
`data_marks_find_unreal_and_steam_saves`, `every_locallow_row_warns_of_user_data`, `nested_rows_keep_the_outer_and_the_plan_keeps_twenty`, `measure_only_is_not_called_by_acting_code`; `scan::heuristic_ignores_lookalike`.
Sandbox (`tests/lookalike.rs`, 5): apply and restore round trip (hidden attribute kept), apply judges again after a sibling is registered, a changed folder, tampered rows, restore
ignores anchors, and `the_switch_decides_what_the_real_system_offers` (on: a real-system plan offers both rows, ticked by D1; off: they stay in the report and a forged row
is Unsupported). The off-path assertions of the unit tests run only while `OFFER` is false. `tests/scan.rs`: the test above was **renamed and its comparison narrowed on purpose**
(`lookalike_folders_are_reported_per_rule_and_change_no_other_candidate`: it reads the rows through `lookalike::rows`, because the sandbox offers, and compares the candidates
without the look-alike group); no safety rule or threshold was changed. CLI: `a_lookalike_folder_needs_its_own_confirmation_and_is_never_default`. Harness: scenes `lookalikecandsb`
(11 checks) and `lookalikecands` (shots).

## Shortcuts
Each is a `// shortcut:` comment in `lookalike.rs` and a line in docs/shortcuts-scan.md. `suffix` and `noPublisher` are report only. Folders only (no registry key by look-alike name). Two levels only.
Registry programs only. Suffixes `-updater` and `-desktop` only. The generic-word and tool-manager lists come from one machine. `userData` knows the names of `DATA_DIR_NAMES` only
(Unreal's `Saved` is not one; upgrade: add it for this report when the labels show it matters). The sibling guard compares whole words of at least three letters (`orphans::rules::tokens`).
