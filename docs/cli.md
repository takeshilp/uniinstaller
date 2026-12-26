# Uninstall from the command line (roadmap 3r)

`uni.exe` (crate `uni-cli`, also a library `uni_cli`) can uninstall, review, apply, restore and close-and-retry. The older commands (`list`, `show`, `plan`, `history`
without `--out`, `startup`, `browser`, `orphans`, `mentions`, `provisioned`, `refs`, `sig`, `sandbox-*`) stay read only and keep exit codes 0 and 1. Owner's decision
2026-12-12: allowed, with the same plan binding as the window. The CLI is a second client of the same core: it adds no removal logic, only a way to carry the
window's confirmations in a file and a console.

The [0.17 recovery summary](recovery.md#identity-and-outcomes) is shared by the two history JSON forms, the window
and the exported report. A store read error is a separate `unavailable` entry. The history token format is unchanged.

## Commands

`uni --version` writes one line, `uni X.Y.Z`, and exits 0 without opening either store or contacting the helper.
In 0.15.0 the version was followed by the usage text. The [package check](lab.md#published-packages) handles both formats.

Use the exact ID returned by `uni list --hidden` for `uni show` and `uni plan`.
[Side-by-side frameworks](store-frameworks.md) have read-only IDs containing a full package name. A family alone can be ambiguous.

| Command | What it does |
|---|---|
| `prepare <id>... [--managers] [--out f] [--json]` | shows commands, [requirements and uncertainty](batch-recovery.md#preview). `--out` writes the token file. |
| `batch <batch-id> [--json]` | reads a [version 1 summary](batch-recovery.md#read-only-report) with current evidence. Exit 0 on a readable report and 1 on error. No scan or resume. |
| `uninstall <id>... [--seen f] [--quiet] [--managers] [--hidden-ok] [--no-keep-data] [--restore-point] [--elevate] [--json]` | runs the programs' own uninstallers as the batch queue; stops at the review, never applies |
| `review <op> [--out f] [--elevate] [--json]` | rescans the operation, prints the plan (numbered rows, `*` = preselected), `--out` writes the token (op id and `planMs`) |
| `apply <op> --seen f [--select default\|N,M] [--unblock N,M] [--retry] [--confirm-system] [--confirm-reverts] [--confirm-no-copy] [--elevate] [--json]` | removes the selected rows (`ops::apply_lifting`; `--unblock` also removes blocked rows, see below) |
| `history <op> --out f` | writes the token of a finished operation (its restorable items with their `atMs`); `history` and `history <op>` without `--out` still print JSON |
| `restore <op> --seen f [--select default\|N,M] [--elevate] [--json]` | restores the selected items (`ops::restore_items`, bound per item) |
| `holders <op> [--out f]` / `close-retry <op> --seen f` | who holds a locked file; close exactly those holders and retry |

`<id>` is the app id of `uni list`. `--select default` is the preselected rows; `N,M` are row numbers of the printed plan. `--json` puts the result on stdout, the human
text goes to stderr, so stdout is JSON only.

## Two modes, and what `--seen` proves
- **Interactive** (stdin is a console): the command shows what it will do and asks `[y/N]` for each thing the window asks for (the uninstall command, a hidden program,
  system rows, reverts, restore). No token file is needed; the process holds the tokens in memory.
- **Non-interactive** (a script, a pipe, a scheduled task): every acting command needs `--seen <file>` made by the showing step before it (`prepare --out`, `review --out`,
  `history --out`, `holders --out`). A write command with no console and no `--seen` exits 2.

The token file proves that **nothing changed since it was shown** (the same program, command and plan), not that a person read it. A script that pipes `review --out` straight
into `apply --seen` gets the window's guarantee against a changed plan and none against a careless caller; the owner's choice. The dangerous rows keep explicit flags:
`--confirm-system` (system and shared rows) and `--confirm-reverts` (registry value reverts), `--hidden-ok` (hidden programs, `SystemComponent` or `NoRemove`), `--no-keep-data` (do not keep a Store app's data).

### The token file
`{"kind":"uni-seen","version":1,"of":"prepare|review|history|holders", ...}`, `deny_unknown_fields`, at most 1 MB (read through `take(MAX+1)`, an over-sized file is refused
unread: an elevated console never parses more of a user-written file). It carries tokens only; the lists, the order and the statuses that decide what is acted on always come from
the store or a live read.

Regenerate a `prepare` token made before the 0.21 changes. A runnable row must include the approved program identity.
The version 1 envelope and `review`, `history` and `holders` bindings are unchanged. A batch report cannot be used as a token.

| Showing step | Token | Binding at the acting step |
|---|---|---|
| `prepare` | app ID, identity digest, launch, exclusion, route, hidden kind | the live `batch::prepare` must give the same entry (`EntryToken::matches`, `Launch::same_run`), else exit 2 (`LIST_CHANGED` / `CHANGED`) |
| `review` | op id and `planMs` | `apply_seen` refuses with `PLAN_CHANGED` unless the stored plan's `created_ms` is `planMs`; a later review makes the older token stale |
| `history` | op id and per item `(id, atMs)` | `restore_items` refuses with `RESTORE_CHANGED` / `RESTORE_UNKNOWN` / `RESTORE_NEEDS`; the rows come from the stored op |
| `holders` | op id and the holders shown | `close-retry` reads the holders again and refuses unless they equal the token's |

## Selection and refusals (`select.rs`)
`--select default` is the rows the plan preselected (D1: every row without a block, forced removals included) minus the rows the command cannot or may not act on yet: a row that
needs rights this process lacks, and a row that needs a confirmation flag that is not given (below). Anything else is chosen by number. A look-alike folder
(docs/lookalike-names.md) is an ordinary row now: it is in the default choice, and `--confirm-lookalike` is accepted and ignored ("no longer needed") so old scripts run.
Rows are the plan's. Refused with exit 2 and nothing changed: a blocked row that is not in `--unblock`, a row that needs rights the process lacks, a system or shared row without `--confirm-system`, a
revert without `--confirm-reverts`, a legacy row deleted without a copy (another local NTFS drive, `Candidate.noCopy`, docs/no-copy.md) without
`--confirm-no-copy`. A "together" group (docs/installed-with.md) is expanded to its members. `needs_rights` mirrors `needsRights` in `ui/app.js`
(`// shortcut:` in `select.rs`).
**Sandbox registry review.** For an integrated plan, `review` names any incomplete search and describes the individual
Environment entries to remove. Such an edit is a registry row and keeps the normal `--seen` binding. It needs no
`--confirm-reverts` flag. A traced change still needs that confirmation, including a value named `Path`.
The plain `history` listing merges the user and protected stores, newest first. `history <op>` and `mentions <op>`
locate the manifest in those same stores, including after an uninstall through the helper. A duplicate id is an error.
They never start a helper or create a missing store. The `protected` field on a history result comes from the store
that held the operation. The permission rules for writes are unchanged.

The plan flags an unconfirmed publisher link on an untied vendor value. Select it explicitly by row number.
A real machine keeps the separate read-only `mentions` report
and the existing rights rules. See `docs/mentions.md`.

`uni mentions <op> --csv` keeps the same columns and adds metadata rows. `opId` and `planMs` identify the walk,
`rows` counts its results, and `review` is 1 only when a second read finds the same unapplied system review after a native
uninstall. A preview or seed always gets 0. Check the separate completion flags as well.
[The offline worksheet](mentions-next.md) reads these fields without starting the application.

**Rights rows.** A row needs rights when its target does (service, task, firewall rule, HKLM and policy registry) or when the scan marked the path row `needsRights`
(this process could not open the path for deleting, outside the user's profile; docs/elevation.md, "Rows that need rights"): `select::needs_rights_row`. Without rights
(`rights_missing`: not the sandbox, not elevated, a user-store operation) such a row is not in `--select default`, and an explicit choice of it is refused (exit 2).
- **Advice follows the store** (`select::rights_advice`). For a user-store operation `--elevate` changes nothing (it is changed by this process whatever the flag says), so the
  text is "this operation was started without administrator rights and cannot change this row; remove the rest by path with rights in the window"; a protected operation
  (or no operation yet) gets "add --elevate". Used in the refusal of `apply` and in the notes of `review` and `apply`. This also corrects the same advice for HKLM rows.
- **Skipped rows keep exit 3.** When `apply` runs with no `--select` or `--select default` (not `--retry`), each preselected, unblocked row that the rights rule or a missing
  confirmation flag (`--confirm-system` for services and tasks, `--confirm-reverts`, `--confirm-no-copy`) leaves out
  prints "row N skipped: needs administrator rights; <advice>" (or "row N skipped: it is a service or a task; add --confirm-system") on stderr, and the command ends with at least 3 (attention, "an item skipped"). Before this change a
  preselected folder under Program Files was tried, failed with `AccessDenied` and ended with 3, while an HKLM row was dropped silently with exit 0; both now end with 3.
  This changes a public exit code for HKLM rows: note it in the release notes. The same holds for the console flow after `uninstall`.
- `--retry` skips an item whose plan row has `needsRights` as it skips a rights target.

## `--unblock N,M` (lifting a block, docs/safety.md "Lifting a block by hand")
- Adds the rows N,M to the choice (a Chocolatey record is expanded to its members) and asks the core to lift their blocks: `ops::apply_lifting` in this process, `Apply.unblock` through
  the helper. It is never part of the default choice. Only rows that are blocked in the plan go into the lift list; a row that is not blocked is just added.
- A blocked row chosen without the flag: exit 2, "row N is blocked (<codes>): add --unblock N to remove it anyway".
- A row `safety::can_lift` refuses (a `NonCanonicalPath` or `OtherVolume` block): exit 2, "row N cannot be removed: <reason>"; the core refuses them again at apply, and also Uniinstaller's own files and,
  in a sandbox, anything outside its root (the item ends `Blocked`).
- The other guards stay for a lifted row: rights, `--confirm-system`, `--confirm-reverts`, `--confirm-no-copy`.
- **The token binds the lift.** The rows of `--unblock` are numbers in the plan that the token's `planMs` names, exactly like `--select`; the stored plan must still be that plan
  (`PLAN_CHANGED`, exit 2, after any rescan) and the core compares the live blocks with the shown ones. `--retry` takes no `--unblock` (usage error, exit 64): the record of a lifted item
  carries the lift for the same plan (`ItemRecord.unblockedMs`).
- The console `apply` (no `--seen`) asks once more for lifted rows ("N blocked item(s) (size) will be removed anyway ... [y/N]") and once for no-copy rows.
- **Plan table (`review`, `plan`, console).** Every block of a row is printed (`BLOCKED (Code: detail; ...); remove anyway with --unblock N` or `cannot be removed: <reason>`), plus the marks
  `no copy: ...` and `user data: ...` (from `UserDataLikely`). `--json` carries the same facts (`blocks`, `noCopy`, `evidence`).
- Exit codes: refusals are 2, a bad list is 64; the result codes are the apply's (`DONE`, `ATTENTION`).

## `uni shared-log` (roadmap 3l, report only)
`uni shared-log check <file> [--app <id>] [--json] | export <trace-id> <file> [--force] [--include-marked] | import <file> --app <id> [--replace] | list [--json] | remove <id>`: a friend's install log as a report, never a removal; it reads the data folder only and needs no token. Details in docs/shared-logs.md.

## Measuring command `lookalikes` (read only)
`uni lookalikes [--json|--csv]` runs the preview scan (`ops::preview`) of every listed registry program (hidden entries not included) and prints the look-alike folders of each
(`Plan.lookalikes`, docs/lookalike-names.md): the CSV has the columns `app,name,publisher,path,rule,userData,label,note,offer,userDataLikely,entries` (`offer` is `report`, `weak`, `blocked:<code>:<detail>`, `over-limit` or `nested`: what a removal would do with the row; the command calls `lookalike::measure_only()`, read only) (`label` is the owner's: `true`, `false`, `data`,
`unsure`; every cell is cleaned like `uni orphans --csv`). One preview per program, so it takes about as long as `batch::prepare` plus 100 previews (a minute or two in a release
build). It is the measuring protocol's input; it never changes anything.

## Packages and `KEEP_CANT`
A Store package is removed through the helper like in the window. `--no-keep-data` is the explicit choice for a package whose data cannot be kept; without it a
`PKG_KEEP_FAILED` stops the queue with exit 3 (the batch queue stops with `BatchStop::Failed`, it is not a per-item skip: `batch::run` skips only for the quiet-running and manager
errors, and its GUI behaviour is shared).

## Routing and rights
`store::stores(base)` gives the own store and the other one (the protected store). `ops::route` decides per operation: `Own`, `Other` (open locally) or `Helper`. The window and
the CLI share `store::stores`, `ops::route` and `helper::launch(exe, own, version)` (the version is passed by the caller: the core's own `CARGO_PKG_VERSION` is not the app's).
- A release `uni.exe` started elevated (an administrator console) works on the protected store directly; `--elevate` is then a no-op.
- `--elevate` from a normal console: `uni.exe` starts `uniinstaller.exe --helper` from **its own folder** (the app's installed exe, found with `helper_exe`: a plain file, not a
  reparse point) through `elevation::run_elevated`, the same UAC prompt as the window, and talks to it over the pipe. A helper of another version is refused
  (`accept_version`; exit 6, "reinstall or update"). A declined prompt is exit 6.
- `--elevate` from a portable copy (a `portable` marker beside `uni.exe`, docs/portable.md) in a folder other accounts can change, on FAT/exFAT or on a share is refused before any prompt: exit 6, "--elevate is not available here: other accounts may change this program's folder ... copy the folder into your profile" (`flow::LOCATION_TEXT`).
- A protected operation without rights is exit 6 ("add --elevate").
- Debug builds never elevate (`run_elevated` refuses); in the sandbox (`UNIINSTALLER_SANDBOX`) `--elevate` spawns a non-elevated `uniinstaller.exe --helper --sandbox`, like the window.
- **SYSTEM and session 0**: write commands are refused (exit 6). The window's guarantees (a user's HKCU, a store per user, a UAC prompt) do not hold there, and no deployment-tool
  mode was designed (`// shortcut:` in `flow.rs`, `service_account`). Read commands still work.

## Exit codes
| Code | Meaning |
|---|---|
| 0 | done |
| 1 | error |
| 2 | refused, nothing changed: stale or foreign token, missing confirmation, blocked row, hidden program without `--hidden-ok` |
| 3 | attention: completed with warnings, partly done, failed, the program is still installed, an item skipped, data cannot be kept |
| 4 | a restart is needed |
| 5 | busy: another process holds the operation or the queue |
| 6 | rights or account: helper needed, `--elevate` unavailable or declined, SYSTEM or session 0 |
| 7 | the uninstaller is still running, or the wait was stopped (first Ctrl+C: nothing is killed, the operation stays `Running`; the second press ends the process) |
| 64 | usage: an unknown command or flag, a bad `--select` |

`exit.rs` maps the core's fixed refusal texts to codes (`from_text`) and `OpStatus` / `BatchStop` to codes (`of_status`, `of_stop`, exhaustive: a new status does not compile
until it has a code). With several programs the process exit is the worst of them (`worst`).

## Concurrency
The batch queue takes `batches\queue.lock` of its store (cross-process, no wait): a second `uni uninstall` or a window's batch gets `RUNNING` (exit 5) and its record is marked
`Interrupted`. `batch::interrupted` returns nothing while another process holds the lock, so a running CLI queue is not offered as "interrupted" by a window. Per-operation locks
are the existing `ops::lock_op` (`OP_BUSY`, exit 5). `native::other_instance` is now by folder: `uniinstaller.exe` and `uni.exe` of the same folder count, so the retention sweep and
the updater (`update_install`) see a CLI run. A session mutex also excludes other batch and single GUI native clients across stores.
`uni batch` reads the result even while the writer is active. Its exit code describes reading the report, regardless of the removal outcome.

## Safety rules that did not move
The debug guard of `ops.rs`, `Env::from_sandbox_var`, `uni-lab`'s guest check, the helper's `--sandbox` rule and "debug builds never elevate" are unchanged. Agents never run `uni
uninstall|review|apply|restore|close-retry` against the real system: a release `uni.exe` on the host is the real system. Destructive tests use the sandbox seed or the lab.

## Threat model lines
- The token file is user-writable input to a possibly elevated process: size-capped, `deny_unknown_fields`, tokens only, every decision re-derived from the store.
- A swapped `uniinstaller.exe` next to `uni.exe` is the same trust as the installed app folder (a per-user install is writable by the user: the helper's existing shortcut about
  the client exe, docs/elevation.md).
- The restore point (`--restore-point`) is the window's (docs/restore-point.md), through the helper when the process has no rights.

## Tests
`crates/cli/tests/flow.rs` (the whole flow with tokens, stale apply and restore, a script without a showing step, foreign/edited/oversize tokens, a changed uninstall command,
hidden programs, the debug guard, confirmations and `--select`, the interactive flow with a scripted `ask`, `KEEP_CANT`, holders and close-retry binding, the restore point),
`tests/helper_route.rs` (the flow through an in-process `helper::serve`, a protected op without rights, another-version helper, restore point through the helper, a lift through the helper), `flow.rs` also `--unblock` (the flag, a row no lift passes, a stale token, the console questions), the default skip with exit 3 and an all-no-copy restore, unit tests in
`exit`, `seen`, `select`, `flow`, `lib` (`version_is_the_windows`: `crates/cli/Cargo.toml` equals `src-tauri/Cargo.toml`). Core: `route_table`, `start_mode_table`,
`accept_version_refuses_another_version`, `queue_lock_refuses_a_second_run_and_hides_unfinished_records`, `other_instance_table`.
The ignored `tests/spawn.rs` runs the real `uni.exe` spawning the sibling `uniinstaller.exe --helper --sandbox`; by hand, sandbox only:
`cargo build -p uniinstaller -p uni-cli && cargo test -p uni-cli --test spawn -- --ignored --nocapture`.

## Lab (rule 42, scenario `cli-flow`)
The shipped release `uni.exe` (`lab/build.ps1` builds it with `-p uni-cli`) runs in the elevated guest with stdin from an empty file (nothing is a console): `prepare --out` ->
`uninstall --seen --quiet` -> `review --out` -> a second review -> `apply` with the first (stale) token (exit 2, system unchanged) -> `review --out` -> `apply --seen` -> `history --out` ->
`restore --seen`. `lab/guest/cli.ps1` drives it, analyzer rule 42 judges exit codes, the Uninstall key, the unchanged system after the stale apply, the removal and the restore of the
desktop link, and the final status `restored`. Run 20261212-200814: **PASS** (3 items removed, the stale token refused with exit 2).
The NSIS installer carries `uni.exe` through `src-tauri/tauri.release.json` (docs/development.md "Release").

## Not covered
The `--elevate` route from a non-elevated release `uni.exe` (a real UAC prompt) is not automated: the guest is elevated. Owner's manual check in docs/manual-checks.md. The Ctrl+C
handler and the interactive prompts are covered by scripted-`ask` tests, not by a real console.

## Shortcuts
1. No SYSTEM / session 0 mode (above). 2. `select.rs` mirrors the window's `needsRights` for targets (a path row is marked by the scan's probe); upgrade: one shared function in the core. 3. The queue lock is per store and the single-program
GUI uninstall takes no lock (docs/batch.md). 4. `--select` takes row numbers of a plan that the same token binds; there are no row ids that survive a rescan. 5. One program set per
`uninstall`; no resume of an interrupted CLI queue (a window offers it, the CLI does not).

## Secondary quarantine and legacy D2

In [0.19](volume-quarantine.md) the plan shows which items stay on their original fixed NTFS drive.
The CLI prints a count and size for this part of the selection. The same seen-plan and item stamps
apply. `--confirm-no-copy` never bypasses a volume check or authorizes a fallback in a new operation.
History and restore include secondary slots. A retry reconciles an interrupted move before acting.
Reconnect a missing drive under the original letter and check the operation again.
Raw JSON from a plan or operation can include private paths, identifiers, volume and slot bindings.
Keep it local. A `--seen` token still supplies IDs and stamps, never a storage destination.

The following behavior is for operations created under D2.

- `review` and `plan` mark a no-copy row ("no copy: another drive, deleted for good and cannot be restored; needs --confirm-no-copy"); `--json` carries `noCopy`. The console flow asks once
  more for them ("N item(s) lie on another drive and are deleted without a copy ... Delete them?").
- `--retry` also takes an item left `InProgress` under its tomb (an interrupted folder delete) and finishes it; an item `PARTLY_DELETED` is left out (scan again).
- `uni history` prints "N item(s) were deleted without a backup and cannot be restored"; `uni restore` of an operation with only such items exits 2 with that line.
- Release note: a default `apply` on a program with services, tasks, reverts or no-copy rows now ends with exit 3 (they are skipped with a reason), because `--select default` now follows the preselection.
