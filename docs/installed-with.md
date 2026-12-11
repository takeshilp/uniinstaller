# Installed together (roadmap 3k)

Programs that the same traced installer run installed, offered next to the program being removed ("Установлено тем же установщиком"). Read only: the
suggestions are never pre-ticked, and choosing them hands off to the existing batch confirmation. Code: `crates/core/src/installed_with.rs`; commands
`installed_with` and `installed_with_after` in `src-tauri/src/main.rs`; GUI in `ui/app.js` (`iw*`), strings `iw*` in `ui/strings.js`.

## Scope (what it is, and what it is not)
- Evidence is the trace journal only (docs/tracing.md): the Uninstall keys one installer run created. It is exact: no threshold, nothing to tune.
- A journal exists only for an install the user ran through Uniinstaller's "trace install" flow. Installs made any other way give no suggestions: that
  is the honest scope. No block is shown when there is nothing to suggest.
- Nothing is stored: no `Operation` field, no new file, no schema change. The result is computed live from the journals and never saved.
- The time-based rule ("installed within N minutes") was measured and rejected; see the last section.

## The rule (`installed_with::journal_mates`)
For a target program (its `sources`, its publisher):
1. Only where `ops::store_guard(env)` allows, as `trace::find_for` does: an elevated process reads journals only from the protected store.
2. Every journal, newest first (`trace::journal_ids`). `trace::load` must succeed (a damaged file is skipped) and `trace::consistent(j)` must hold (every kept
   previous value hashes to its recorded `before`; otherwise the journal is ignored, as in `Distrust::Altered`).
3. `NoProgram` journals are skipped. A `Linked` journal whose linked app is the live target must still `trace::trust` against it (version, folder, uninstall
   command), when the target is still installed. After its uninstall the journal's own record is the evidence. `SeveralPrograms` journals (a bundle that
   created several visible entries, unused until 3k) are the main source.
4. The journal's Created, non-noise registry keys one level below an Uninstall root must include one of the target's sources.
5. Every other such key that still exists and belongs to a listed program (`list_programs(env, true)`, with Chocolatey's mapping attached) is classified:
   a mate, or counted and not suggested.
6. A program two journals name is listed once, with the newest journal. The target itself (same id or an intersecting source) is never its own mate, so a
   reinstalled target is not offered.

Never suggested, only counted (shown behind "Подробнее"; a hidden or runtime-named Microsoft entry counts as `microsoft`): `other` (Uniinstaller itself, a program without a usable uninstall command,
a Steam game, a program a package manager owns: `InstalledApp.manager`), `components` (a hidden entry, or a driver or runtime by name), `microsoft`
(`pub_key == "microsoft"`), `same_publisher`. The installer did create them, but others may depend on components, and the same publisher is usually one
product. The user can still pick any of them in the program list as usual.
- `pub_key`: lowercase, `.` and `,` as spaces, the words `inc corp corporation co ltd llc gmbh limited computer technology technologies software` dropped;
  empty is never "same".
- Component names: Unicode lowercase split on non-alphanumerics, so Cyrillic tokenises too. Words `redistributable runtime sdk directx xna openal physx
  vulkan java webview2 driver drivers`, any word starting `драйвер`, the pair `python` + `launcher`, a key name ending `.Driver`. Must not match (unit
  test `exclusion_names`): Node.js, Git, MSI Afterburner, RivaTuner Statistics Server, SnDDR, Bonjour, Telegram Desktop.

Result types (`model.rs`, transient): `InstalledWith { mates: Vec<Mate>, excluded: Excluded }`, `Mate { appId, name, publisher, version, traceId, createdMs,
installer }`, `Excluded { components, microsoft, samePublisher, other }`.
Entry points: `for_app(env, app_id)` (target installed; Store, Scoop and Chocolatey ids give nothing) and `for_op(env, op_id)` (by `op.app.sources`, stored
before the uninstaller ran; nothing for a forced, package, manager, startup or browser operation).

## GUI
- **The single confirmation** (registry programs, hidden targets included): `openUninstall` asks `installed_with` with a request token (`iwLoad`: `seq`, a
  stale answer is dropped) and the block appears only when there is at least one mate. A `fieldset` "Установлено тем же установщиком", a note, one
  checkbox per mate (unticked on every open, described by "Запись создана той же установкой (журнал от <дата>)"), "Подробнее" with the installer path
  and date of each journal and the counted exclusions. While a row is ticked the go button becomes "Дальше: удалить вместе (n)" and runs
  `batchPrepare([target, ...ticked])`; 3e's quiet box, 3i's route choice, the restore-point box and the hidden confirmation sit in a disabled, greyed
  `fieldset.iwoff` with a note, because the batch confirmation that follows has them itself (target first, then the ticked rows, D6 and D7 of
  docs/batch.md unchanged). Unticking everything restores them.
- **The result** (`views.result`): the same block through `installed_with_after(op.id)`, the button "Удалить выбранные (n)" runs `batchPrepare(ticked)`. Not
  shown inside a batch (`inBatch()`: the hand-off would replace the batch summary), while a restore is interrupted, or for forced, package, startup and
  browser operations.
- No block on the outcome screen (the program is usually still installed there), the card or the batch confirmation.
- Small shared changes made for the block: `renderModal` gives the focus back to the control that had it when a tick rewrites a dialog; `.dialog` got
  `max-height` and `overflow: auto` so a tall dialog stays reachable at the 900x620 window minimum.
- Harness: the mock block `IW-HANDLERS` and the shots `iwdlg`, `iwdlgon`, `iwwhy`, `iwbatch`, `iwresult`, `iwresulton`, the self-test `iwsb` (15 checks:
  the block, the single request, the plain button, the details, the hand-off button and note, greyed options, focus kept, unticking, the batch order and
  its `batch_prepare` ids, a reopened dialog starts unticked, the result block and its hand-off).

## Tests (`crates/core/tests/installed_with.rs`, sandbox; the installer is a `.cmd` the traced flow runs, `trace::begin`, `install`, `finish`)
- `mates_from_one_journal`: seven entries created by one run (two products of different publishers, one of the same publisher, a runtime, a driver, a
  Microsoft tool, a hidden part): the right mate, the counts, the other side's view, a second journal naming the same program (listed once, newest).
- `linked_untrusted_gives_nothing`: a `Linked` journal is used while the program is the same and ignored once its version changed.
- `altered_journal_ignored`, `damaged_file_skipped` (a newer damaged file is skipped, the older one used), `after_uninstall` (`for_op` finds the mate after
  the target's key is gone; a re-created target key is not its own mate; a mate uninstalled meanwhile is not offered), `no_journal_no_block`.
- Unit tests in `installed_with.rs`: `exclusion_names`, `publisher_keys`.
- Not tested: a refusing `store_guard` (needs an elevated process; the rule is the same `ops::store_guard` call as `trace::find_for`, whose guard has its own
  tests), a time budget for hundreds of journals.

## Shortcuts (each is a `// shortcut:` comment in `installed_with.rs`; list in docs/shortcuts-scan.md)
1. Every call parses every journal; an index if users keep hundreds.
2. Only traced installs give mates, and only journals the process may read; a background install monitor (roadmap 3q) would give the same evidence.
3. Exclusions by name words: a driver or runtime named without them ("Realtek USB Audio") is suggested (never pre-ticked); driver-store links or MSI
   UpgradeCode families would fix it.
4. Microsoft is never suggested, even when a traced installer created it (VS Code bundled by another installer).
5. `pub_key` has one suffix list; two spellings beyond it count as different publishers.
6. A mate's key re-created by a later, different install under the same name is not detected (Uninstall key names are product-specific).
7. No block on the outcome, the card, the batch confirmation or a batch result.

## Measured and rejected: the time rule
The first design offered programs "installed within N minutes". It had to meet a ship condition (on each machine, wrong events not more than right ones at the
default window) and it failed, so it does not ship. The measurement is kept here so nobody has to repeat it.
Method: a read-only script (the three Uninstall roots, MSI `InstallProperties`, folder and file creation times, Store packages; it runs nothing it finds)
and an analysis that took, as the install moment of a program, its own folder creation time, else the key's write time when `InstallDate` is the same local
day. Excluded from the pairs: the same publisher, Microsoft, drivers and runtimes by name, Steam games, hidden entries, packages. Quality was counted by
**events** (a connected set of suggested pairs is one install session), labelled by hand.

### Time sources (the first machine, 105 visible entries)
| Source | Present | Precision | What it really is |
|---|---|---|---|
| `InstallDate` | 53 | a day | rewritten by updates (Chrome, Edge, Telegram, VS Code, ShareX, PowerToys); garbage (one vendor wrote `Fri Oct 23 18:01:50 2026`); bogus (Discord: 20260723) |
| Uninstall key last write | 105 | 100 ns | last change of any value: 18 of 79 a day or more away from the folder time |
| Own install folder creation | 63 of 91 | 100 ns | usually the first install; re-created by driver updates; a copy gets the copy time |
| MSI cached package creation | 15 | 100 ns | wrong (VC++ 2008: 2009-07-12; a vendor service before the machine existed) |
| MsiInstaller events 1033/11707 | 110 | 1 s | the 20 MB Application log reaches back only to 2026-11-01; MSI only |
| Store `InstalledDate` | 145 packages | 1 s | moves with every update; sparse packages mirror their Win32 program |
| Trace journals | 0 | exact | which Uninstall keys one installer run created |

### Events per machine
First machine (set up 2026-10-23, 7 weeks; 91 programs, 86 with a moment):
| Window | Right events | Wrong events |
|---|---|---|
| 2 min | 1 (Armoury Crate session: SnDDR with the ASUS parts) | 1 (Revo Uninstaller Pro and Telegram Desktop, 0.8 min) |
| 3 min | 2 (+ MSI Afterburner -> RivaTuner, 3.0 min) | 1 |
| 5 min | 2 | 4 (+ 7-Zip and Chrome, Git and GitHub CLI, Skydimo and Stream Dock AJAZZ) |
| 10 min | 1 right + 1 mixed (Skydimo, Stream Dock join the ASUS event) | 4 (+ Node.js and Elytra Anti-Cheat) |

Second machine (oldest program folder 2026-07-02, about 5 months; 89 visible, 45 with a moment):
| Window | Right | Wrong |
|---|---|---|
| 2 min | 1 (LetsView -> Bonjour, 16 s) | 0 |
| 5 to 10 min | 1 | 3 (+ Node and Python, Obsidian and Figma, Google Play Games and LDPlayer; HDT and Battle.net unknown) |

Third machine (oldest folder 2025-12-18, about a year; 99 visible, 65 with a moment):
| Window | Right | Wrong |
|---|---|---|
| 2 min | 2 (iVCam -> Bonjour, 4 s; Afterburner -> RTSS, 32 s) | 4 (L-Connect and Telegram, 15 s; v2RayTun and Spotify, 1.4 min; Python and Git, 1 min; Go and Node, 25 s) |
| 3 to 5 min | + GRYPHLINK -> AntiCheatExpert, Opera GX -> Yandex buttons (likely) | + PuTTY and MobaXterm |

### Verdict
At the default 2 minutes the third machine has 2 right and 4 wrong events (33% right). No gap threshold separates them: wrong pairs at 15 s and 25 s, right
ones at 4 s to 3 min. A user's own consecutive installs are indistinguishable from a bundle by time alone, so the rule would put a wrong "uninstall this
too" row in front of the user in about half the cases. Re-open only with a signal other than time, for example the installer's parent process, which only a
trace or an install monitor (roadmap 3q) can record. Decided 2026-12-11 (owner delegated, coordinator decided).
