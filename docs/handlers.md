# Removable file-type command shells (stage 6, handlers)

## What it is
The first kind of the stage 5 references that the scan may offer for removal (docs/references.md lists them, report only). After an uninstall, a file
type's `shell` key can still hold "Open", "Edit" and context-menu commands that run a file of the program that is gone. The scan now offers that
whole `shell` key as one candidate, in the group `Handlers` ("Связи с файлами" in the GUI), never preselected. Apply deletes it with a registry backup,
restore puts it back. Variant H, built here: **HKCU only**. HKLM shells (variant F) are not built, see "Next".

Code: `safety::handler_base` and `handler_shell` (the shape), `references::shell_problem` (the rules), section K2 of `scan.rs` (the seeds),
`ops::restore_handler` and `ops::assoc_changed`. Tests: `crates/core/tests/handlers.rs`, `tests/references.rs`, `tests/scan.rs`,
`safety.rs::handler_shapes`.

## The honest value
**What the user sees change.** A file type's `shell` key holds its "Open", "Edit" and context-menu commands. After an uninstall that left the key
behind, opening a file of that type shows the error "Windows cannot find <program>.exe". After this stage removes the key, Windows instead asks "How
do you want to open this file?". That is visible only when something still sends files to that type: an extension's default value or the user's
choice (UserChoice). Protocol links and "Open with" entries were not measured.

**What does not change.** The file type's own key (ProgID), the extension keys, "Open with" lists and UserChoice stay, so the type keeps its name and
icon entry. Shells of programs that are no longer listed are out of reach (5 dangling HKCU shells of unlisted programs were counted by the critic).
Explorer may show the old menu until it reloads its cache (a notification is sent after apply and restore outside the sandbox; not verified).

**Now, on the owner's machine (2026-12-03).** 91 dangling shells (90 HKLM, 1 HKCU) in 2 still-installed programs. None is visible: no extension
default and no UserChoice names any of them. Removing them changes nothing on screen; it is registry hygiene. Variant H offers the 1 HKCU shell.

**After future uninstalls** (an upper bound: it assumes every uninstaller leaves its shells, which many do not). The 332 handler records lie in 326
shells, and 322 would be offered with the shapes below (28 programs). Of these, 194 are HKCU (190 ProgIDs, 4 `Applications\<exe>`, 18 programs) and 128
HKLM (127 ProgIDs, 1 `Applications\<exe>`). About 23 are visible (15 HKCU, 8 HKLM; 13 programs).

**Variants.** H (built): HKCU only, 194 of 322 shells (60%) and 15 of 23 visible ones (65%); no elevated deletion, no rights UI, no lab run. F
(not built): adds the 128 HKLM shells (8 visible) and today's 90; needs an elevated deletion path (risk HIGH) and one lab run.

## Why handlers first
| kind | records | dangling now | programs | notes |
|---|---|---|---|---|
| handler | 332 | 91 | 2 | 91 shells, 1 verb (`open`) each; all pass every rule below; 0 mixed, 0 with commands in the other Classes root, 0 shared, 0 visible |
| firewall | 88 | 12 | 3 | 63 of 88 share their `Name` with another rule (5 with another program's rule); 21 carry `EmbedCtxt` (a rule group) |
| com / eventSource | 46 / 7 | 0 | 0 | |

- Value: more records (91 against 12 now, 322 against 88 after uninstalls), although mostly invisible.
- Risk: a shell is a plain registry key. Apply (`registry::delete_key`), backup (`Ident::Key`), revalidation (`same_ident`) and restore
  (`registry::restore_node` plus compare) already exist and are lab-proven on HKLM keys. HKCU needs no rights.
- The firewall needs a new primitive and has open questions: `INetFwRule` has no rule id, so `INetFwRules::Remove(name)` is ambiguous (63 of 88 names
  are shared, 5 across programs); whether the service picks up a registry delete is unverified; a restore through `Rules.Add` cannot keep the id; every
  rule is HKLM, so administrator only. It stays report only and is the next kind.

## The unit and what stays
**Unit.** The `shell` key of one file type in one Classes root, `<root>\<base>\shell`. `<root>` is a root of `env.classes` with `hive == Hkcu`
(`Software\Classes` in the 64-bit view; the sandbox has one HKCU root `<tag>\Classes`). `<base>` is either one name that is not empty, does not start
with `.` and is not one of `clsid`, `wow6432node`, `applications`, `systemfileassociations`, `*`, `directory`, `folder`, `drive`,
`allfilesystemobjects`, `desktopbackground`, `unknown` (compared in lower case), or `Applications\<name>` with a non-empty name.

`SystemFileAssociations\*`, `Directory\Background`, extension keys and the shared Windows bases are never a shape. Their shells hold Windows verbs
and values (`Directory\shell` = `none`, `Unknown\shell` = `openas` on the owner's machine), and 0 dangling shells were measured there.

**Never deleted:** the ProgID or `Applications\<name>` key itself, extension keys, `OpenWithProgids`, `DefaultIcon`, `shellex`, `URL Protocol`,
UserChoice. Deleting the whole shell (every verb and the shell's default verb name) leaves no verb of that type behind to become the default.

## Shape (`safety.rs`)
`handler_base(env, key) -> Option<(root index, lower-case base)>` accepts exactly the unit above, in the 64-bit view of the HKCU roots of
`env.classes`. `registry_blocks` returns no block for such a `RegKey`; everything else falls through to the old logic, so every other key, value and
revert under Classes keeps its block (real system `ProtectedRegistry`, sandbox `OutsideAllowedZone`). `handler_shell(env, command_key)` is the key minus
its last two components (`\<verb>\command`), when that is a shape. The test `handler_shapes` asserts the allowed names, every blocked name with the
code it had before, the HKLM roots, the 32-bit views, an empty component and values and reverts.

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

Nothing is run, loaded or resolved; only paths inside `d` are probed, never through their last link.

## Scoring, apply and restore
**Evidence, tier, group.** The existing `refers` helper: `RefersToInstallDir` +30 ("a file-type command runs <file>"), `InstallDirCorroborated` +35,
`TargetMissing` +15: 80 Safe when corroborated, 45 Review otherwise. No new evidence code. `Group::Handlers` is appended after `Services` (JSON
`handlers`) and `default_selected` never ticks it.

**Apply.** `ops::apply_locked` is unchanged: `target_exists`, `evaluate` (rules recomputed), `same_ident` (the whole captured shell must be unchanged:
compare-and-set), the journal `reg_backup = Ident::Key`, `registry::delete_key`. `Ident::Key` compares values and subkeys recursively, not ACLs or
class names. Afterwards one association-changed notification goes out (below).

**Restore** (`ops::restore_handler`, after the `registry_blocks` check), for a handler shell only:
1. The parent `<root>\<base>` is gone: `Conflict` "the file type was removed; not recreated". Nothing is written: restore never creates what apply did
   not delete.
2. Else, if the item's status is `Removed` and the shell exists: an equal capture gives `Restored`; anything else gives `Conflict` "the file type has
   other commands now; left untouched", and nothing is written.
3. Else the existing `restore_registry` (merge, never overwrite, then compare). This covers a delete that failed or was cut halfway: `RegDeleteTree` is
   not atomic, so such an item is `Failed`, `AccessDenied` or `InProgress` with its backup and a partial key; the merge puts the missing verbs back.

**Explorer.** After `apply_locked` and `restore`, when `!env.sandbox` and the operation has an item whose target is a handler shell,
`SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None)` is called once. The sandbox and tests never call it: it reaches the real desktop.
Whether Explorer needs it is not verified.

## Rights, the helper and untrusted input
Variant H deletes only in the user's own hive, which needs no rights. An elevated helper works on the same user's hive (it requires the same SID). The
helper protocol, plan binding (`created_ms`) and store rules are unchanged: the helper's own scan is the only source of candidates, `Apply` carries ids
only, and ids the stored plan does not hold are ignored.

HKCU text can be written by any process of the same user. It can add blocks (rule 2). Through a fake HKCU Uninstall entry it can choose `d`, even a
folder inside another program's folder: `referenced_in` does not count a program whose folder holds `d`, and `dir_problem` refuses only protected roots
and another app's exact folder. In variant H that lets it delete only HKCU shells whose every command runs a gone file in `d`; the same process could
delete them itself. In variant F an elevated apply could then also delete such HKLM shells; they are already broken, are backed up in the protected store
and can be restored. Rule 1 refuses Windows Installer descriptors, whose missing file does not mean "dangling". An elevated scan still reads HKCU
(docs/elevation.md).

## Data model, downgrade and the other flows
`Target::RegKey`, `Ident::Key` and the existing evidence codes; only `Group::Handlers` is new. No schema bump; manifests without a handler candidate stay
byte-identical. Downgrade: an older build lists an operation whose plan holds a handler candidate as `Broken` (as for services); do not open, rescan or
restore it there. `Plan.references` is unchanged.
- Batch: no change; it only runs uninstallers, each operation's review offers shells as usual.
- Forced removal with a folder: offered, never preselected (forced plans preselect nothing). A file-only forced target has no confirmed folder, so it
  gets none (test `file_only_forced_gets_none`).
- Trace: it does not capture Classes (docs/tracing.md), so no trace candidate lies under Classes.
- Windows Installer manifest rule: paths only. Other users: `HKU` is never a Classes root.

## GUI
`ui/app.js`, `ui/strings.js`. The group `handlers` ("Связи с файлами", icon `\uE7AC`) sits between "Службы и задачи" and "Настройки и данные" in the review
and the result (`GROUPS`); it has no rights strip (variant H needs no rights). `candName` shows the base of a `...\Classes\<base>\shell` key
(`SandboxNotes.note`, `Applications\Sandbox Notes.exe`) instead of the last component `shell`. When the plan holds a `handlers` candidate, the first note
of the card "Ссылки в системе" says they can be removed in the group. `statusDetail` translates the two restore conflicts.

**Manual walk** (sandbox only, the title bar shows the ПЕСОЧНИЦА pill): `sandbox-clean`, `sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set.
1. Sandbox Notes -> "Запустить деинсталлятор" -> "Запустить". The review shows "Связи с файлами" with "2 объекта", "Надёжно", unticked; expanded, two
   unticked rows (`Applications\Sandbox Notes.exe`, `SandboxNotes.note`) with their keys and "балл 80". The card "Ссылки в системе", expanded, starts with the note.
2. Tick the group -> "Удалить выбранное": both are "Убрано" in the result under "Связи с файлами" ("Убрано 6 из 6"); `reg query /s` of the sandbox `Classes` key
   has no `shell` key.
3. "Восстановить всё": both "Восстановлено"; `reg query /s` of the sandbox `Classes` key is identical (29 lines) to the one before the uninstall.

Verified on 2026-12-03 with UI Automation, posted clicks and `PrintWindow` screenshots (`handlers-*.png`, kept outside the repo): all of the above; the dev
window was started through WMI (docs/bugs.md "Black window"). Not seen in the window: the two restore conflict texts (the tests cover the strings'
sources), a blocked handler row, the group in the history view. Known wording gap: the card "Ссылки в системе" still says "Uniinstaller их не удаляет и не меняет";
the shells are removed through the group, not the card, and the card's own rows stay report only.

## Tests
- `safety.rs`: `handler_shapes`, `data_group_never_preselected`.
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
- Lab: not run (variant H needs none: fixtures delete and restore real HKCU keys through the same primitive, and no rights, helper or installer
  behaviour is new). Not verified in the lab: the Explorer notification, and the behaviour of an elevated apply (variant F).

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

## Shortcuts
Each is a `// shortcut:` comment where named.
1. Only handler shells are removable; firewall, COM and event sources stay report only (`references.rs` head).
2. Only HKCU shells (variant H) (`safety.rs` `handler_base`).
3. Shared Windows bases, SystemFileAssociations, `Directory\Background` and extension keys are no shape (`safety.rs` `handler_base`).
4. The unit is one root's whole shell. A shell with another program's verb, or whose file type has other commands in the other root, is blocked whole
   (`references.rs` `shell_problem`; stricter than needed for HKCU).
5. Only dangling commands are offered; leftovers this apply removes need a rescan; file-only forced targets get none; seeds come from capped records
   (`scan.rs` K2).
6. Doc only: the ProgID, extension, OpenWithProgids, DefaultIcon, shellex, `URL Protocol` and UserChoice stay. Without a shell they open nothing.
7. Doc only: the 32-bit view of Classes is no shape (Classes is shared between the views, measured in stage 5).
8. An existing shell of a removed item is left untouched at restore (`ops.rs` `restore_handler`).
9. Compare, then delete by name (`ops.rs` apply).
10. The Explorer notification is not verified (`ops.rs` `assoc_changed`).

## Next
- Variant F (HKLM shells): drop the `hive == Hkcu` filter in `handler_base`, run the lab scenario `nsis-machine-svc` once (it already installs
  `LabSvcTool.File\shell\open\command` and lists it as a gap) with the policy `default+system` ticking unblocked `handlers`; it needs the lab edits
  and administrator rights, and is the owner's choice.
- Then the firewall (a lab run to learn whether the service picks up a registry delete, and how to remove one rule by id), then COM and TypeLib.
