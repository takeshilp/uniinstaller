# Removable file-type command shells (stage 6, handlers)

## What it is
The first kind of the stage 5 references that the scan may offer for removal (docs/references.md lists them, report only). After an uninstall, a file
type's `shell` key can still hold "Open", "Edit" and context-menu commands that run a file of the program that is gone. The scan now offers that
whole `shell` key as one candidate, in the group `Handlers` ("Связи с файлами" in the GUI), preselected like every unblocked row (D1). Apply deletes it with a registry backup,
restore puts it back. Built in two steps: variant H (HKCU shells, 2026-12-03) and variant F (HKLM shells too, 2026-12-04, branch
`claude/handlers-hklm`). An HKLM shell needs administrator rights: it goes through the protected store and the helper like any other machine-wide item.

Code: `safety::handler_base` and `handler_shell` (the shape), `references::shell_problem`, `verbs_check`, `owner_block`, `windows_component` and
`machine_text_block` (the rules), section K2 of `scan.rs` (the seeds), `expand.rs` (machine-wide text), `ops::restore_handler` and `ops::assoc_changed`.
Tests: `crates/core/tests/handlers.rs`, `tests/references.rs`, `tests/scan.rs`, `safety.rs::handler_shapes`.

## The honest value
**What the user sees change.** A file type's `shell` key holds its "Open", "Edit" and context-menu commands. After an uninstall that left the key
behind, opening a file of that type shows the error "Windows cannot find <program>.exe". After this stage removes the key, Windows instead asks "How
do you want to open this file?". That is visible only when something still sends files to that type: an extension's default value or the user's
choice (UserChoice). Protocol links and "Open with" entries were not measured.

**What does not change.** The file type's own key (ProgID), the extension keys, "Open with" lists and UserChoice stay, so the type keeps its name and
icon entry. Shells of programs that are no longer listed are out of reach (5 dangling HKCU shells of unlisted programs were counted by the critic).
Explorer may show the old menu until it reloads its cache (a notification is sent after apply and restore outside the sandbox; not verified).

**Now, on the owner's machine (2026-12-03).** 91 dangling shells (90 HKLM, 1 HKCU) in 2 still-installed programs. None is visible: no extension
default and no UserChoice names any of them. Removing them changes nothing on screen; it is registry hygiene. Variant H offered the 1 HKCU shell.
Variant F (2026-12-04) reports all 90 HKLM shells, all in one program (Visual Studio): 14 are offered (Review 45, not selected, no block) and 76 are
`Blocked` `Unsupported` because their verb has a `ddeexec` subkey ("a menu entry runs through a COM handler or a submenu"). The planner's probe
(2026-12-03) said all 90 pass every rule; it had not looked at subkeys below `command`'s sibling level. The blocked ones stay report only.

**After future uninstalls** (an upper bound: it assumes every uninstaller leaves its shells, which many do not). The 332 handler records lie in 326
shells, and 322 would be offered with the shapes below (28 programs). Of these, 194 are HKCU (190 ProgIDs, 4 `Applications\<exe>`, 18 programs) and 128
HKLM (127 ProgIDs, 1 `Applications\<exe>`). About 23 are visible (15 HKCU, 8 HKLM; 13 programs).

**Variants.** H (built first): HKCU only, 194 of 322 shells (60%) and 15 of 23 visible ones (65%); no elevated deletion, no rights UI, no lab run. F
(built second): adds the 128 HKLM shells (8 visible) and today's 90, of which 14 are offered; the elevated deletion goes through the existing
helper (no new request), the GUI marks rows that need rights, and the lab scenario `nsis-machine-svc` ran once.

## Why handlers first
| kind | records | dangling now | programs | notes |
|---|---|---|---|---|
| handler | 332 | 91 | 2 | 91 shells, 1 verb (`open`) each; the planner thought all pass every rule below, the product found 76 of the 90 HKLM ones blocked (a `ddeexec` subkey); 0 mixed, 0 with commands in the other Classes root, 0 shared, 0 visible |
| firewall | 88 | 12 | 3 | 63 of 88 share their `Name` with another rule (5 with another program's rule); 21 carry `EmbedCtxt` (a rule group) |
| com / eventSource | 46 / 7 | 0 | 0 | |

- Value: more records (91 against 12 now, 322 against 88 after uninstalls), although mostly invisible.
- Risk: a shell is a plain registry key. Apply (`registry::delete_key`), backup (`Ident::Key`), revalidation (`same_ident`) and restore
  (`registry::restore_node` plus compare) already exist and are lab-proven on HKLM keys. HKCU needs no rights.
- The firewall needs a new primitive and has open questions: `INetFwRule` has no rule id, so `INetFwRules::Remove(name)` is ambiguous (63 of 88 names
  are shared, 5 across programs); whether the service picks up a registry delete is unverified; a restore through `Rules.Add` cannot keep the id; every
  rule is HKLM, so administrator only. It stays report only and is the next kind.

## The unit and what stays
**Unit.** The `shell` key of one file type in one Classes root, `<root>\<base>\shell`. `<root>` is a root of `env.classes`, HKCU or HKLM
(`Software\Classes` in the 64-bit view; the sandbox has one HKCU root `<tag>\Classes` and one HKLM root). `<base>` is either one name that is not empty, does not start
with `.` and is not one of `clsid`, `wow6432node`, `applications`, `systemfileassociations`, `*`, `directory`, `folder`, `drive`,
`allfilesystemobjects`, `desktopbackground`, `unknown` (compared in lower case), or `Applications\<name>` with a non-empty name.

`SystemFileAssociations\*`, `Directory\Background`, extension keys and the shared Windows bases are never a shape. Their shells hold Windows verbs
and values (`Directory\shell` = `none`, `Unknown\shell` = `openas` on the owner's machine), and 0 dangling shells were measured there.

**Never deleted by this stage:** `Applications\<name>`, `OpenWithProgids`, `shellex`, UserChoice. The protocol key, the ProgID key (with `DefaultIcon`
and `URL Protocol`) and the extension key are offered whole by the next stage, docs/protocols.md. Deleting the whole shell (every verb and the shell's default verb name) leaves no verb of that type behind to become the default.

## Shape (`safety.rs`)
`handler_base(env, key) -> Option<(root index, lower-case base)>` accepts exactly the unit above, in the 64-bit view of the roots of `env.classes`
(HKCU and HKLM; the hive filter is gone). `registry_blocks` returns no block for such a `RegKey`; everything else falls through to the old logic, so
every other key, value and revert under Classes keeps its block (real system `ProtectedRegistry`, sandbox `OutsideAllowedZone`).
`handler_shell(env, command_key)` is the key minus its last two components (`\<verb>\command`), when that is a shape. The test `handler_shapes`
asserts the allowed names on both roots, every blocked name with the code it had before, `WOW6432Node`, the 32-bit views, `HKU`, an empty component
and values and reverts.

## Rules (`references::shell_problem`, run at the scan and again at apply)
It is offered (section K2 of `scan.rs`) only with a confirmed folder `d`. Seeds are the reference records of kind `handler` with `missing == true`
(after the nested-program filter of docs/references.md); the candidate is the record key minus its last two components, when that is a shape. It then
passes `evaluate` like every candidate.
1. **Every verb.** The shell has at least one verb (an empty shell is `Unsupported` "no command left"), and each verb:
   - has exactly one subkey, `command`; any other subkey (`DropTarget`, `shell`, ...) is `Unsupported` "a menu entry runs through a COM handler or a
     submenu"; none at all is `Unsupported` "a menu entry has no command line";
   - has none of the values `SubCommands`, `ExtendedSubCommandsKey`, `ExplorerCommandHandler`, `DelegateExecute` (same `Unsupported`);
   - its `command` key has no subkey and no named value, only the default, else `Unsupported` "a command with extra values (a Windows Installer
     descriptor or a COM handler)" (this covers `DelegateExecute` and the REG_MULTI_SZ `command` value of a Windows Installer descriptor, whose verb
     repairs the component instead of failing);
   - the default is text read like the stage 5 reader (`read_string(.., true)`: REG_SZ or REG_EXPAND_SZ, expanded); not text, empty or blank is
     `Unsupported` "a menu entry has no command line";
   - `program_of(text, ..)` with the reader's probe: no path, or a path not inside `d` (`hits`) is `SharedWithOtherApp`; inside `d` and on disk
     (anything but a `symlink_metadata` NotFound) is `AppStillInstalled`; a read error is `Unverifiable` "cannot read <key>: <error>".
2. **The other Classes roots.** The same `<base>\shell` in every other root of `env.classes` is absent, has no verb, or passes rule 1. Else
   `SharedWithOtherApp` "the same file type has other commands in <root>: <detail>"; a read error other than NotFound is `Unverifiable`. This is a safe
   refusal: for an HKCU shell it is stricter than needed (the HKLM verbs that would show again existed before the uninstall).
3. The existing registry rules apply unchanged: `registry_blocks` (shape), `key_holding`, capture (`TooLarge` over 5000 nodes) and `tree_refers`, which
   blocks with `SharedWithOtherApp` when any text value of the shell tree points into another listed app's install or derived folder, including a
   program nested in `d`.
4. No confirmed folder (at apply: the stored plan's `install_dir_status` is not `Confirmed`) is `OutsideAllowedZone` "no confirmed program folder".
5. **HKLM only, the shell's own root only** (the other roots are looked at for commands, not judged by owner):
   - **User-dependent text.** The raw command text must mean the same for every user (`references::machine_text_block`, `expand::expand_agreed`): when it
     names a variable whose system value differs from the process value or is not in the system environment (`%LOCALAPPDATA%`, `%APPDATA%`,
     `%USERPROFILE%`, `%TEMP%`, an `HKCU\Environment` variable...), the shell is `Unsupported` "a machine-wide command uses %X%, whose value depends on
     the user". The command is then expanded as before. Reason: `HKCU\Environment` is writable by the same user, so a spoofed `ProgramFiles` could
     make a live machine-wide command look dangling.
   - **Owner.** Every key of the own-root tree (the shell, each verb, each `command`) is read with `RegGetKeySecurity`; an owner of TrustedInstaller is
     `ProtectedRegistry` "the file type belongs to Windows (owned by TrustedInstaller)", an unreadable owner is `Unverifiable`.
   - **Windows component folder.** A command whose file lies under the Windows folder, or directly under a Program Files root in `Windows *`,
     `Internet Explorer`, `WindowsPowerShell` or `WindowsApps`, is `ProtectedPath` "a command runs <file> in a Windows component folder" (before the
     existing-file test). Reason (measured): 130 of the 140 HKLM shells whose command lies in such a folder are owned by SYSTEM, not TrustedInstaller,
     so the owner check alone would not see them.

Nothing is run, loaded or resolved; only paths inside `d` are probed, never through their last link.

## Scoring, apply and restore
**Evidence, tier, group.** The existing `refers` helper: `RefersToInstallDir` +30 ("a file-type command runs <file>"), `InstallDirCorroborated` +35,
`TargetMissing` +15: 80 Safe when corroborated, 45 Review otherwise. No new evidence code. `Group::Handlers` is appended after `Services` (JSON
`handlers`) and `default_selected` never ticks it.

**Apply.** `ops::apply_locked` is unchanged: `target_exists`, `evaluate` (rules recomputed), `same_ident` (the whole captured shell must be unchanged:
compare-and-set), the journal `reg_backup = Ident::Key`, `registry::delete_key`. `Ident::Key` compares values and subkeys recursively, not ACLs or
class names. Afterwards one association-changed notification goes out (below). An HKLM shell is a protected item: the operation lives in the protected
store and the helper applies it elevated (docs/elevation.md); there is no new helper request.

**Restore** (`ops::restore_handler`, after the `registry_blocks` check), for a handler shell only:
1. The parent `<root>\<base>` is gone: `Conflict` "the file type was removed; not recreated". Nothing is written: restore never creates what apply did
   not delete.
2. Else, if the item's status is `Removed` and the shell exists: an equal capture gives `Restored`; anything else gives `Conflict` "the file type has
   other commands now; left untouched", and nothing is written.
3. Else the shared `restore_registry` (docs/architecture.md, "Restore"): it compares first. A shell that is already as backed up is `Restored` with the
   detail "was not removed" (`ops::NOT_REMOVED`) and nothing is written, so a delete that ended `AccessDenied` (an HKLM shell without rights) is no
   longer a `Failed` restore. A partial or different key is merged (never overwritten) and compared again. This also covers a delete that failed or was
   cut halfway: `RegDeleteTree` is not atomic, so such an item is `Failed`, `AccessDenied` or `InProgress` with its backup and a partial key; the merge
   puts the missing verbs back.

**Per item.** A handler shell is a key item: `ops::restore_items` restores it alone (docs/restore.md). When the file type's key above it is also an item of the operation and absent now, it must be chosen too (`RESTORE_NEEDS`); a file type that exists is never touched. Tests: `restore_one_of_two_shells`, `shell_needs_an_absent_file_type` in `tests/handlers.rs`.

**Explorer.** After `apply_locked` and `restore`, when `!env.sandbox` and the operation has an item whose target is a handler shell,
`SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None)` is called once. The sandbox and tests never call it: it reaches the real desktop.
Whether Explorer needs it is not verified.

## Rights, the helper and untrusted input
An HKCU shell is deleted in the user's own hive and needs no rights; an elevated helper works on the same user's hive (it requires the same SID). An
HKLM shell needs administrator rights (the key is writable by administrators only; measured owners on the owner's machine: Administrators for the 90
dangling ones). Both go through the protocol of docs/elevation.md unchanged: the helper's own scan is the only source of candidates, `Apply` carries ids
only, ids the stored plan does not hold are ignored, plan binding (`created_ms`) and the store rules are as before. The backup of an HKLM shell is made
by the helper and lives in the protected store; an elevated process restores only from there, a user-store operation is read-only to it.

Without rights a user-store operation lists the HKLM rows, marks them in the GUI (below) and leaves them unticked; one that was ticked anyway ends
`AccessDenied` and restores as `Restored` "was not removed".

Untrusted input, corrected. HKLM text is not writable by a standard user, but the text is expanded with variables that are: `HKCU\Environment` can
define `ProgramFiles` or any other name. Rule 5 judges every HKLM command in the system environment only (`expand::expand_agreed`: a variable that
differs from the process value is a block) and the Program Files names are checked against HKLM `CurrentVersion` by the store's `env_mismatch`
(docs/elevation.md). So a spoofed variable can neither hide a live command nor make one look dangling.

HKCU text can be written by any process of the same user. It can add blocks (rule 2). Through a fake HKCU Uninstall entry it can choose `d`, even a
folder inside another program's folder: `referenced_in` does not count a program whose folder holds `d`, and `dir_problem` refuses only protected roots
and another app's exact folder. That lets it get an elevated apply to delete HKLM shells whose every command runs a gone file in `d` (and that pass
rule 5): they are already broken, are backed up in the protected store and can be restored. The extra HKLM rules (owner, Windows component folders,
user-dependent text) keep Windows' own shells out of reach whatever `d` is. Rule 1 refuses Windows Installer descriptors, whose missing file does not
mean "dangling". An elevated scan still reads HKCU (docs/elevation.md).

## Rescan hint (`ops::rescan_may_find`)
K2 offers a shell only when its command's file is gone, and a usage trace or firewall rule whose file is still on disk is Blocked `AppStillInstalled`.
When the apply removes that file (a forced removal always does: the exe is on disk at scan time), those rows become removable, but only a rescan finds
them. So the places that block on one file name it as data (`Block.path`: `usage.rs`, `firewall.rs`, `references.rs` `shell_problem`), and the apply
stores `Verify.rescan_may_find` (`ops::rescan_may_find`, from the paths themselves, never from the text):
- `gone` is every path item of the operation with status `Removed`, all applies together (a retry that moves nothing keeps the count). A path is freed when it
  is inside an entry of `gone` or absent on disk now.
- Counted once each: a plan candidate not yet removed whose blocks are all `AppStillInstalled`, all with a freed `path`; and a handler record (`kind
  Handler`, not `missing`, path freed) per shell, unless a counted candidate is that shell or its protocol or ProgID key.
- An upper bound (K2 needs every command of a shell to dangle; a rescan judges whole protocol keys again), so the window shows no number: an info strip
  (`S.rescanMayFind`) and the rescan button is the primary one, "Готово" the secondary one. A blocked row with no path (Steam, MSI, packages) is never
  counted. `scan_leftovers` sets the count to 0 when it replaces the plan. Nothing is offered without the usual rescan and review.
Tests: `ops.rs` unit tests (`rescan_may_find_*`), `tests/handlers.rs` (`removed_folder_frees_a_handler_and_the_rescan_offers_it`, `data_only_apply_frees_nothing`),
the UI scene `reshintsb`. Shortcut: docs/shortcuts-scan.md "Rescan hint".

## Data model, downgrade and the other flows
`Target::RegKey`, `Ident::Key` and the existing evidence codes; only `Group::Handlers` is new. No schema bump; manifests without a handler candidate stay
byte-identical. Downgrade: an older build lists an operation whose plan holds a handler candidate as `Broken` (as for services); do not open, rescan or
restore it there. `Plan.references` is unchanged.
- Batch: no change; it only runs uninstallers, each operation's review offers shells as usual.
- Forced removal with a folder: offered and ticked like any plan (Q1: forced plans are pre-ticked too). A file-only forced target has no confirmed folder, so it
  gets none (test `file_only_forced_gets_none`).
- Trace: it does not capture Classes (docs/tracing.md), so no trace candidate lies under Classes.
- Windows Installer manifest rule: paths only. Other users: `HKU` is never a Classes root.

## GUI
`ui/app.js`, `ui/strings.js`. The group `handlers` ("Связи с файлами", icon `\uE7AC`) sits between "Службы и задачи" and "Настройки и данные" in the review
and the result (`GROUPS`); rows that need rights are marked (below). `candName` shows the base of a `...\Classes\<base>\shell` key
(`SandboxNotes.note`, `Applications\Sandbox Notes.exe`) instead of the last component `shell`. When the plan holds a `handlers` candidate, the first note
of the card "Ссылки в системе" says they can be removed in the group. `statusDetail` translates the two restore conflicts and the new details.

**Rights hint** (variant F; `needsRights(t)`, `rightsMissing(op)`, `noRightsRow(c, op)` in `ui/app.js`). A candidate needs administrator rights when its
target is an HKLM registry key or value, a service or a task, or a path in an admin-only folder. Without rights (a user-store operation, not the
sandbox) each such row carries the pill "нужны права администратора" (`needsRightsPill`), is unticked and cannot be ticked, the bar counts only the
rows that can run, and the strip `adminNeedAdmin` (with the grant button) or `adminUserOp` (the operation was made without rights, so grant them and
start again) replaces the old services-only strips. The "denied" strip is shown for path items only. In the sandbox nothing is marked and the
selection is unchanged. The result shows "не удалялось" for "was not removed" and "раздела больше нет; заново не создано" for a value whose key is gone.
Screenshots from the mock harness (outside the repo): the preview with the pills, a user-store operation, the result details, sandbox mode: all as
described. **Not verified:** the debug GUI on the owner's real machine (the agent must not start it; a real-machine run is the owner's manual check:
open a program whose uninstaller left an HKLM shell, check that the row shows the pill and that "Выдать права администратора" starts the helper).

**Manual walk** (sandbox only, the title bar shows the ПЕСОЧНИЦА pill): `sandbox-clean`, `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set.
1. Sandbox Notes -> "Запустить деинсталлятор" -> "Запустить". The review shows "Связи с файлами" with "2 объекта", "Надёжно", unticked; expanded, two
   unticked rows (`Applications\Sandbox Notes.exe`, `SandboxNotes.note`) with their keys and "балл 80". The card "Ссылки в системе", expanded, starts with the note.
2. Tick the group -> "Удалить выбранное": both are "Убрано" in the result under "Связи с файлами" ("Убрано 6 из 6"); `reg query /s` of the sandbox `Classes` key
   has no `shell` key.
3. "Восстановить всё": both "Восстановлено"; `reg query /s` of the sandbox `Classes` key is identical (29 lines) to the one before the uninstall.

Verified on 2026-12-03 with UI Automation, posted clicks and `PrintWindow` screenshots (`handlers-*.png`, kept outside the repo): all of the above; the dev
window was started through WMI (docs/bugs-ui.md "Black window"). Not seen in the window: the two restore conflict texts (the tests cover the strings'
sources), a blocked handler row, the group in the history view. The card text "Ссылки в системе" was corrected to say that nothing is removed in the card and that dangling shells are offered in the group "Связи с файлами" (2f7dbec).

## Tests
- `safety.rs`: `handler_shapes` (both roots), `data_group_never_preselected`.
- `references.rs` unit tables: `owner_decision`, `windows_component_table`, `machine_text_block_table`; `expand.rs` (7 tests, among them agreement with
  `ExpandEnvironmentStringsW`); `tests/handlers.rs::owner_is_read` (a real key created in a sandbox hive is owned by the current user, not blocked).
- `tests/handlers.rs` (sandbox, HKCU test keys): `dangling_shells_are_offered`, `rule_one_sees_a_present_file`, `mixed_shell_is_blocked`,
  `unsupported_verbs` (7 cases: a COM verb without a command, `SubCommands`, a `DropTarget` subkey, a REG_DWORD command, an empty command, a REG_MULTI_SZ
  `command` value, `DelegateExecute`), `expand_sz_command_is_read`, `present_file_is_blocked`, `other_root_with_other_commands_blocks`,
  `nested_program_blocks`, `apply_revalidates` (a returned exe, a changed command, no confirmed folder, a made-up id), `apply_and_restore_roundtrip`,
  `restore_leaves_an_existing_shell`, `restore_after_a_partial_delete` (`Failed` and `InProgress`), `restore_does_not_recreate_the_file_type`,
  `file_only_forced_gets_none`.
- `tests/references.rs::only_dangling_handler_shells_become_candidates`: the only candidates under a reference root are the two shells; the firewall,
  CLSID-32 and EventLog stand-ins are equal after the scan, the apply (with fake ids) and the restore; `classes[0]` is equal after the scan and the
  restore.
- `tests/scan.rs::sandbox_notes_plan`: 17 candidates, the two shells at 80 Safe, not selected.
- `tests/real_system.rs::real_system_references` (read only): every candidate under a reference root is a `Handlers` shell seeded by a `missing` record;
  prints `handler shells: <n> offered, <n> blocked, <n> programs`.
- `tests/ops.rs` (restore): `restore_of_an_item_that_was_never_removed_is_not_a_failure` (a deny-write ACL on a key), `restore_merges_a_partial_key`,
  `restore_of_a_run_value`.
- Lab: variant H needed none. Variant F: `nsis-machine-svc` (HKLM, the real helper, an administrator-only store), see docs/lab.md: run 20261204-140212 (`nsis-machine-svc`, `force-service`, `nsis-user`, `crash-resume`): all four PASS. `nsis-machine-svc`: the shell
  `key:hklm64:software\classes\labsvctool.file\shell` is offered in the group `handlers` (Safe 80, no block, not selected) and removed by `default+system`
  through the helper, then restored; details in docs/lab.md.
  Not verified in the lab: the Explorer notification.

## Measurements
Planner's read-only probe (2026-12-03, release, not elevated, 105 visible programs): the table in "Why handlers first"; judging a shell 0.09 ms,
capturing it 0.09 ms. The existing `SharedWithOtherApp` key rule (`tree_refers`) took 1.24 s for the 91 shells because
`Anchors::referenced_in` rebuilt the other apps' folder list for every value (about 2 ms a call); slice 1 builds the list once per scan and apply
(`Ctx::theirs`, `Anchors::theirs`, `points_into`).

The product, same machine, same day, debug build for the dump and release for the rest:
- Slice 1 (no behaviour change): the preview dump (2,343 lines) was byte-identical before and after; `real_system_preview_timing` median 544 / 527 ms and
  p90 659 / 635 ms before, 525 / 519 ms and 677 / 676 ms after (two runs each; the p90 spread of the runs is about 25 ms).
- Slice 2: the dump gained exactly 1 line (2,344 lines) and lost none: one candidate whose id starts with `key:hkcu64:software\classes\` and ends with
  `\shell`, Safe 80, not selected, no block, in 1 program whose references list 9 missing records. `real_system_references`: 332 handler records (91
  missing) in 28 programs; `handler shells: 1 offered, 0 blocked, 1 programs`. `real_system_preview_timing` median 510 / 519 ms, p90 651 / 632 ms.

Variant F, 2026-12-04, same machine, release build unless noted:
- Environment (`real_system_expansion`): the system environment block read without a token has 29 variables after `expand.rs` drops `USERPROFILE`
  (the Default profile) and `USERNAME` (SYSTEM), 31 raw. Equal to the process value: SystemRoot, windir, SystemDrive, ProgramData, ALLUSERSPROFILE,
  PUBLIC, the six Program Files names, COMPUTERNAME. Not in the block: LOCALAPPDATA, APPDATA, HOMEDRIVE, HOMEPATH. In the block but different:
  TEMP, TMP, Path (and the two dropped).
- HKLM shells with a command: 441 (301 not under Windows folders, 140 under). 130 of the 140 are owned by SYSTEM only. TrustedInstaller-owned: 33 of
  the 301 and 10 of the 140. 90 shells are seeded by missing records: all in the 301 group, none TrustedInstaller-owned, owners all Administrators.
  578 commands carry a variable (14 among the seeded); `expand_agreed` failed on none.
- Services and tasks expanded by their principal (docs/services.md): 0 of 1,054 service texts and 0 of 172 task texts differ in the system environment.
- Preview dump of all visible programs (debug build, 2,342 lines at the start of the work): after slice 1 +3 lines (Discord file churn, unrelated), after
  slice 2 +90 lines, exactly the 90 HKLM shells of one program (`key:hklm64:software\classes\...\shell`): 14 offered (Review 45, not selected, no
  block) and 76 Blocked (`ddeexec` subkey). Nothing is selected.
- `real_system_references`: 332 handler records (91 missing) in 28 programs; `handler shells: 15 offered, 76 blocked, 2 programs`.
  `real_system_preview_timing` (release): median 487 ms, p90 612 ms, max 1,588 ms over 101 programs (before: median 510 ms, p90 651 ms).

## Shortcuts
Each is a `// shortcut:` comment where named.
1. Only handler shells are removable; firewall, COM and event sources stay report only (`references.rs` head).
2. Both hives since variant F; the hive filter is gone from `safety.rs` `handler_base` (no shortcut left there).
3. Shared Windows bases, SystemFileAssociations, `Directory\Background` and extension keys are no shape (`safety.rs` `handler_base`).
4. The unit is one root's whole shell. A shell with another program's verb, or whose file type has other commands in the other root, is blocked whole
   (`references.rs` `shell_problem`; stricter than needed for HKCU).
5. Only dangling commands are offered; leftovers this apply removes need a rescan (the result screen says so, see "Rescan hint"); file-only forced
   targets get none; seeds come from capped records (`scan.rs` K2).
6. Doc only: the ProgID, extension, OpenWithProgids, DefaultIcon, shellex, `URL Protocol` and UserChoice stay. Without a shell they open nothing.
7. Doc only: the 32-bit view of Classes is no shape (Classes is shared between the views, measured in stage 5).
8. An existing shell of a removed item is left untouched at restore (`ops.rs` `restore_handler`).
9. Compare, then delete by name (`ops.rs` apply).
10. The Explorer notification is not verified (`ops.rs` `assoc_changed`).
11. A shell whose verb has a `ddeexec` subkey is report only (76 of the 90 HKLM shells now); DDE verbs are never judged, see rule 1 (`references.rs`).
12. A key whose parent is gone is recreated with its parents on restore, except handler shells and Run values that refuse (`ops.rs` `restore_registry`).
13. The owner and the user-dependent text are judged for HKLM only, for the shell's own root only; the rest of the tree of another root is judged by
    commands (`references.rs`). The report records still expand `%VAR%` in the process environment (`references.rs` head).
14. The GUI rights hint is a rule on the target kind and the path (`app.js` `needsRights`): admin-only folders under Program Files are not marked.

## Next
- Variant F is done. Run the owner's manual check of the rights hint on the real machine (above).
- Then the firewall (a lab run to learn whether the service picks up a registry delete, and how to remove one rule by id), then COM and TypeLib.
