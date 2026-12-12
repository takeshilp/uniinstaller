# Batch uninstall

Several programs are ticked in the list, confirmed once, and their own uninstallers run one after another. Leftovers are reviewed per
program afterwards, with the existing review and result screens. Core: `crates/core/src/batch.rs`; GUI: `src-tauri/src/main.rs`, `ui/app.js`.

## What it does and does not do
- Each program stays its own `Operation`: journal, history, restore, review, plan binding, helper route, locked files and services are unchanged.
  Nothing changed in `Operation`, the manifests, the helper pipe protocol, `scan`, `apply` or `restore`: no schema bump.
- The batch itself never scans or applies. The user opens each program's leftovers and confirms them as for a single program.
- `batch::prepare` describes the ticked programs; `batch::run` is the queue loop; `batches\b-<ms>.json` is a small record kept only to show and
  continue an interrupted queue.

## Decisions (with the alternatives that were compared)
- **D1. One review per program, after the whole queue.** "Проверить остатки" in the summary calls `afterNative`, `scanOp`, then the review; the scan
  runs when the user opens it (lazy), so it sees the final state: all batch uninstallers have run and earlier reviews have applied their removals.
  Rejected: (a) one combined review over all operations (a new screen, a multi-operation apply with N plan bindings, per-operation rights strips,
  holder slots, modals: large, and it duplicates UI that safety depends on; the supposed gain, shared-file rules computed after all uninstalls, comes
  from *when* the scan runs, not from the layout); (b) uninstall A, review A, uninstall B (not unattended, and A's scan still sees B installed);
  (c) scan everything automatically at the end (a plan goes stale after an earlier review's apply, with misleading sizes).
- **D2. Shared files between selected programs: the existing rule, unchanged.** `ops::others` is the live `list_apps(env, true)` minus the target;
  it is read at scan time and again at apply time. While another selected program is still installed (its uninstaller failed, was cancelled,
  skipped or not started), its anchors (install folder, uninstaller, icon, derived folder, name-derived settings folders and keys, Uninstall entry,
  registry text pointing into its folder) block the target's overlapping candidates with `SharedWithOtherApp`. Once its Uninstall entry is gone it
  is no longer "another app", so a later scan of the target can offer what they shared (the version-free settings of "Editor 1" and "Editor 2"; a
  plugin folder inside a host's folder, Review 45, not preselected). Both reviews can show the same item; the second apply ends `NotFound`
  ("уже удалено"). Test `shared_files_follow_the_live_list`: Sandbox Suite and Sandbox Shared Tool; the `Shared Tool` folder is Blocked while
  Shared Tool is installed, and offered unticked, without the block, once its entry is gone.
- **D3. A batch record, no field on `Operation`.** Rejected: `Operation.batch` (the helper `Begin` request would gain a field, every
  `Operation { .. }` literal changes, and queued-but-not-started programs would still need a home); no persistence (a crash, a closed window or an
  uninstaller that restarts Windows would forget the queue). The record is UI metadata: the helper never reads it and it never starts anything
  without a fresh confirmation.
- **D4. The runner lives in core with injected `begin` and `native` closures.** The stop rules are what makes the queue safe, so they are tested with
  real processes; src-tauri only plugs in the routing (local or through the helper). Rejected: a JS loop calling `uninstall` per program (the stop
  rules would be untestable and the confirmed commands would round-trip through JS).
- **D5. Never parallel.** `OP_LOCK` already serialises `run_native` and `run_launch`. Overlap is possible only when a wait ends while the uninstaller
  still runs (timeout, or the user stopped waiting), so the queue stops after such a run. In batch mode "Не ждать дальше" reads "Не ждать и
  остановить очередь"; "Остановить после этой программы" is a graceful flag.
- **D6. Confirmation binding.** The confirmation screen shows each program's `Launch` from `prepare`; Tauri keeps that list (`BatchSlot`), and
  `batch_run` receives only ids, accepted only if they equal the shown runnable ids in order (`batch::confirmed`, the pattern of
  `ops::confirmed_holders`). Right before each `begin` the live `describe(..).launch` must equal the confirmed one, else the item is skipped
  (an earlier uninstaller may have rewritten or removed a later entry, for example a bundle removing its components); after `begin`, `op.launch`
  must still be equal (closes a few-millisecond race). The single-program flow has no such comparison, so this is stricter.
- **D7. Order = the order of ticking** (insertion order of the JS `Set`), shown as numbered badges while picking; on the confirmation screen each program has up/down buttons and Alt+Up/Down (2026-12-04). `confirmed` accepts only the exact shown order, so every move asks `prepare` again with the new order and the screen shows what it returned; no core change. No dependency analysis (shortcut 7).
- **D8. Crash or restart never auto-resumes** (that would start uninstallers without a fresh confirmation). On the next start a record without
  `endedMs` shows a banner; "Показать" opens the summary; "Продолжить с оставшимися" re-prepares the never-started programs and shows a new
  confirmation.
- **D9. Rights.** The route is chosen once at the start (`helper.connected()`). Connected: every `begin` goes through the helper (`Request::Begin`),
  the uninstaller runs unelevated in the GUI (`ops::run_launch`), the result returns with `Request::Native`. A connection lost mid-queue never falls
  back to the user store: `begin` fails and the item is skipped with the helper text, or the native step fails and the queue stops `Failed`. The
  elevated-store rule is enforced by `ops::guard` / `store_guard` inside the existing calls and by `batch::create`.
- **D10. Quiet queue (roadmap 3e, docs/quiet.md).** The confirmation has the box "Удалять без окон деинсталляторов, где это возможно" (off by default, not
  remembered); `Batch.quiet` records it. A quiet item with a stored quiet command runs it (`opts.quiet`), the others show their window, in the user's order. `Launch::same_run`
  binds the quiet command too for a quiet queue (a normal queue ignores `kind` and `quiet`: the elevated helper and the unelevated GUI may detect differently). The helper route
  runs `ops::run_launch_op`, which handles `opts.quiet`.

## Queue rules (`batch::run`, per item, in order)
| Situation | Item in the record | Queue |
|---|---|---|
| "stop after this program" or "do not wait" was pressed before this item | untouched | stop, `User` |
| live `describe` fails (entry gone or unreadable) | `skipped = GONE` | continue |
| live launch differs from the confirmed one | `skipped = CHANGED` | continue |
| `begin` errors (hidden without confirmation, Uniinstaller itself, helper missing) | `skipped = <error text>` | continue |
| `op.launch` differs from the confirmed one after `begin` | `opId` set, `skipped = CHANGED`, nothing run | continue |
| "do not wait" pressed while this item was being prepared | `opId` set, no status, nothing run | stop, `User` |
| quiet item whose program runs (image inside its folder) | `skipped = QUIET_RUNNING:<names>`, checked before `begin`: no operation is created | continue |
| native step returns `QUIET_RUNNING:<names>` (it started in between) | `opId`, `skipped` set | continue |
| native step returns `Err` (helper lost, save failed) | `opId`, no status | stop, `Failed{error}` |
| launch error (missing exe, UAC declined) | `status` Failed | continue |
| finished, program still installed (cancelled in its own UI, 1602, any failure) | `status` Failed | continue |
| exit 3010 (a restart is needed) | `status` as computed | continue |
| exit 1641 (it started a restart) | `status` | stop, `Restart`; `endedMs` stays None |
| wait timed out or "do not wait" | `status` (Running or AwaitingReview) | stop, `StillRunning` |
| success | `status` AwaitingReview | continue |

Excluded before the queue (confirmation screen, never in the record): no uninstall command, an unparsable command, Uniinstaller itself
(`ops::is_self`, shared with `begin`), an id that is no longer listed. Store and MSIX packages are queue items like any program
(docs/store-apps.md): a blocked one (framework, part of Windows, owned by a program, being serviced) is excluded with its `PKG_*` code, the others carry
the package's full name in the `Launch` the confirmation binds, so a version change between confirmation and start skips the item (`CHANGED`).
A package is not "run": the native step is `ops::run_native`, which dispatches a package operation to `remove_package` (local route) or, through the helper,
to `Request::RemovePackage { op_id, keep_data }` (`Request::Native` refuses a package, `main.rs` `batch_run`). `keep_data` is one setting for the whole
queue (checked by default; the confirmation has "Сохранять данные приложений Store в резервной копии" and the warning when cleared). An app that runs
when its turn comes is skipped with `PKG_RUNNING:<names>` (the summary says "приложение было запущено"), the queue goes on. A removal whose wait was
stopped or timed out stops the queue like any `StillRunning`; its package operation stays unsettled until reconcile. Test: `batch_with_packages`
(`tests/msix_ops.rs`: exclusions, bound full name, running skip, removal with kept data).

## Package managers (roadmap 3i, docs/package-managers.md)
`prepare(env, ids, managers)` reads the registry program list once per call (`inventory::registry_programs`, taken by `ops::describe_with` for every registry id; a failed read makes every registry id `GONE`, as before) instead of once per id (135 ids: 2.5 s before, about 1 s after, the rest is the package reads of Store ids); it is never kept across calls and `run` still reads each program live before it starts it. It sets `via_manager` per entry: a manager-only row (`scoop:`, `choco:`) always, a Chocolatey-mapped registry row only when the box (`managers`) is ticked and `can_run` allows it here; a manager-only entry that cannot run is excluded with its code. `create` stores `via_manager` only when the launch has a manager part, and `Batch.managers`. The `native` closure of `batch::run` takes `(&BatchItem, &Operation)`. `MANAGER_*`, `UPGRADE_*` and `QUIET_RUNNING` from the native step are item skips. Manager rows are not listed among the windowed programs of the quiet confirmation.

## The record
`<own data_dir>\batches\b-<ms>.json` (sandbox: `<root>\data\batches`; an elevated GUI: the protected store). Ids `^b-[0-9]{1,20}$`, pretty JSON,
written to `.tmp`, synced, renamed (the same six lines as `ops::save`; not refactored). Types `Batch`, `BatchItem`, `BatchStop`, `BatchEntry`
(`model.rs`). `BatchItem.status` is the operation's status right after its uninstaller ran; the operation moves on with its review. Records are
never purged. `batch::create` runs `ops::guard` first (debug builds refuse outside the sandbox, an elevated process refuses the user store);
`interrupted` and `close` run `store_guard`.

## Crash and restart
A kill leaves a record with `endedMs` None whose items before the kill point have an `opId` or `skipped` (test
`crash_points_leave_an_interrupted_record` checks what is on disk before each item). `batch::interrupted` lists them, `batch::close` marks one
`Interrupted`. Closing the app while an uninstaller runs leaves that operation without a recorded run, exactly as in the single flow (the
elevation shortcut 15 class); the summary shows such an item as "прервана во время работы деинсталлятора".

## GUI (`src-tauri/src/main.rs`, `ui/app.js`, `ui/strings.js`, all text in Russian)
- Commands: `batch_prepare` (read-only; keeps what it returned in `BatchSlot.shown`), `batch_run` (confirmed ids only, one blocking call; routes
  `begin` and the native step through the helper when `helper.connected()` at the start, else locally), `batch_stop_after`, `batch_interrupted`
  (own store only; empty while a queue runs), `batch_close`. Events: `batch-progress` (the record and the current index), `native-progress` as before.
- **Restore point** (docs/restore-point.md): the confirmation screen has the same box as the single card (a queue of packages only gets none; a mixed queue gets a muted line that the point does not bring Store apps back). One point is made for the whole queue before `batch_run` (description `Uniinstaller: <first name> +<n-1>`) and attached to every operation the queue begins (`PointSlot` locally, the helper `Session` on the helper route; a sliding 30-minute window, dropped when an unlisted id is begun). The batch record and the confirmation binding are unchanged.
  `update_install` is refused while `BatchSlot.running` (between two programs `OP_LOCK` is free, so `is_busy()` alone is not enough).
- Selection mode: "Выбрать несколько" turns rows into `<label>` + checkbox (no `data-act` on the label, or one click fires twice); a program without
  an uninstall command is disabled. The order is the tick order (a JS `Set`), shown by a number on each ticked row; the confirmation can reorder it. Bar: count, "Отмена", "Удалить выбранные: n".
- Confirmation screen (`views.batch`, phase `confirm`): every program numbered, with its exact command; excluded ones (no command, Uniinstaller
  itself, an unparsable command, gone) unnumbered with the reason; strips (how it runs, shared files, per-machine programs without rights); a
  confirmation checkbox when a hidden component is in the list, and "Запустить деинсталляторы" stays disabled until it is ticked.
- Running screen: the existing running view with "Не ждать и остановить очередь" and "Остановить после этой программы", plus the queue card.
- Summary (phase `done`): one row per program (skipped with the reason, the live status pill of its operation, "прервана во время работы
  деинсталлятора" when a run was never recorded, or "не запускалась"); "Проверить остатки" (status awaiting review) or "Открыть" per program;
  "Продолжить с оставшимися" re-prepares the never-started ones and shows a new confirmation. The outcome, review and result screens of a batch
  operation show "К списку пакета" and return here. The summary uses the live operation status only for items whose run was recorded.
- Banner on start for a record without `endedMs`: "Показать" opens the summary, "Закрыть" closes the record (`batch_close`).

## Entry from "installed together" (roadmap 3k, docs/installed-with.md)
Two GUI entry points call `batch_prepare` unchanged: the single confirmation, when a program the same traced installer run installed is ticked (ids: the target
first, then the ticked rows, so D6 and D7 hold as for any queue), and the result of an operation outside a batch (the ticked rows only). `batch.rs`, the
record and the queue rules did not change. The block never appears on a batch confirmation or a batch result.

## Tests and what each proves (`crates/core/tests/batch.rs`, plus unit tests in `batch.rs`)
- `prepare_lists_commands_and_exclusions`: order kept, duplicate dropped, commands equal `describe`, the four exclusion reasons, `begin` on
  Uniinstaller's own folder still refuses (pins the `is_self` extraction), only excluded entries give `NOTHING` and write no record.
- `queue_runs_in_order_past_failures`: a launch error, 1602, 3010, an orphan and a normal program: statuses, no overlap (each run starts after the
  previous one ended), the record on disk equals the returned one, every operation is in History.
- `still_running_stops_the_queue`: a timed-out run stops the queue; the next program is untouched.
- `stop_after_and_restart`: (a) the graceful flag, (b) exit 1641 leaves the record open and listed as interrupted, (c) "do not wait" during
  preparation begins but never runs.
- `changed_or_gone_is_skipped`: a rewritten command and a deleted entry are skipped; a command that changes between `describe` and `begin` runs
  nothing.
- `begin_and_native_errors`: a hidden program without the confirmation is skipped; a failing native step stops with `Failed`.
- `crash_points_leave_an_interrupted_record`: disk state before each item, `interrupted`, `close`, a file whose content names another id, an
  invalid id.
- `shared_files_follow_the_live_list`: D2.
- `confirmed_table`, `stop_after_run_table`, `batch_id_validation` (unit); `debug_guard_refuses_system_env` also covers `batch::create`.
- Quiet (docs/quiet.md): `quiet_queue_mixes_quiet_and_window_items` (the quiet and the window item of one queue, `native.quiet` per item, the record's `quiet`),
  `quiet_command_changed_is_skipped`, `normal_queue_ignores_quiet_differences`, `running_program_is_skipped_in_quiet_queue` (no operation created),
  `quiet_running_from_the_native_step_is_a_skip_not_a_failure`.
- The lab scenario `batch-quiet` runs the queue with real installers (written 2026-12-11; see docs/lab-scenarios.md for its run). The per-operation flow is lab-proven; the queue logic is proven with real processes.

## Manual walk (sandbox only, ПЕСОЧНИЦА pill; drive with UI Automation, PrintWindow screenshots)
`sandbox-seed`, `npm run tauri dev` with `UNIINSTALLER_SANDBOX` set, plus a slow stand-in for the stop walks:
`reg add "HKCU\Software\uniinstaller-tests\sandbox\Uninstall\SandboxSlow" /v DisplayName /d "Sandbox Slow" /f` and `... /v UninstallString /d "C:\Windows\System32\cmd.exe /c ping -n 30 127.0.0.1" /f`.
Verified on 2026-11-25:
- Selection: four programs ticked in order, the hidden "Sandbox System Component" checkbox disabled, the bar "Удалить выбранные: 4".
- A. Shared Tool, Orphan, Notes (Broken ticked too): the confirmation lists Broken as "Не будет запущена: исполняемый файл не найден" (the seed's
  command does not resolve, so it never reaches the queue; the core test uses a real exe with junk content for the launch-error case). Run: Shared
  Tool ОШИБКА (stays installed), Orphan and Notes ЖДЁТ ПРОВЕРКИ. "Проверить остатки" on Notes, "Удалить выбранное", the result with "К списку
  пакета", the summary with Notes ГОТОВО. "Открыть" on Shared Tool: the outcome screen "Программа всё ещё установлена" with the back link.
- B. Slow then Suite: "Удаление 1 из 2: Sandbox Slow" with the queue card and both buttons; after "Остановить после этой программы" the button is
  disabled and the note shows; when Slow ends the queue stops, Suite "не запускалась"; "Продолжить с оставшимися" shows a confirmation with Suite only.
- C. "Не ждать и остановить очередь" during Slow: the summary says the uninstaller may still run, Slow ИДЁТ, Suite "не запускалась".
- D. The window closed (and, a second time, the process killed) during Slow, then a restart with the same variable: the banner "Пакетное удаление
  прервано: не запускались 1 программа."; "Показать": the summary with the interrupted text and Slow "прервана во время работы деинсталлятора"
  (a first version showed the live ИДЁТ pill there and was fixed); "Продолжить с оставшимися": a confirmation with Suite; after that the record is
  closed and the next start shows no banner; "Закрыть" on the banner closes a record too.
- E. Helper (a non-elevated sandbox child): a batch of Notes and Suite; both operations are in `<root>\pstore\operations`, the record in
  `<root>\data\batches`, History shows both with "АДМИНИСТРАТОР"; Notes reviewed from the summary and applied through the helper (Готово, 4 of 4).
- F. Notes hidden (`SystemComponent=1`, both views): the confirmation shows the hidden pill and the checkbox; "Запустить деинсталляторы" is disabled
  until it is ticked; then both ran (ЖДЁТ ПРОВЕРКИ).
- Not done: the optional read-only look at the real system's selection and confirmation screens. A `tauri dev` start now and then gives a blank
  window (the WebView2 crash of `docs/bugs-ui.md`, "Black window"); closing it and starting again worked.

## Preview dump
`real_system_preview_dump` (100 programs, 2315 lines) before and after the core change: byte-identical (`cmp`). The scan code is untouched.

## The CLI queue (roadmap 3r, docs/cli.md)
`uni uninstall` runs the same `batch::prepare/create/run`. `run` takes `batches\queue.lock` of the store with no wait (`ops::hold_lock_file_for(.., Duration::ZERO)`): a second queue, from a window or from another `uni`, gets `RUNNING` and its record is marked `Interrupted`; `interrupted` returns nothing while another process holds the lock, so a live queue never looks interrupted to a second window. The CLI has no resume of an interrupted queue.

## Shortcuts (each is a `// shortcut:` comment at the named place)
1. `batch.rs` header: a quiet queue (docs/quiet.md) runs only the programs that have a command without windows; the others show their window, in the user's
   order. Upgrade: a per-vendor table of more silent switches. (Upgraded from "uninstallers always run with their own UI".)
2. `stop_after_run`: the queue continues after a failure, a cancel, a launch error (including a declined UAC prompt) and exit 3010; an uninstaller
   that refuses to run while a restart is pending fails its own item. Upgrade: stop on 3010 if users report that.
3. `run`, before the native step: hand-offs outside the process tree (a service, a task, an orphan the 150 ms polling missed) are not waited for,
   so the next uninstaller may overlap them; a Windows Installer 1618 is that item's failure, not retried (a quiet MSI first waits for the installer mutex,
   docs/quiet.md); the lab scenario `batch-quiet` has one MSI. Upgrade: a settle wait or a retry, plus a lab scenario with two MSI products back to back.
4. `run`, the pre-native stop check: "do not wait" pressed while the next program is being prepared leaves its operation begun but never run
   (Running, no native run) in History. Upgrade: a discard for never-run operations.
5. `path()`: records live in the store of the GUI process that ran the batch and are never purged; an elevated GUI and a GUI without rights do not
   see each other's records.
6. `interrupted()`: any record without `endedMs` at start counts as interrupted, so a batch running in a second window looks interrupted to the
   first when no lock file exists; with the queue lock (3r) a queue another process still runs is not listed. The single-program GUI uninstall takes no queue lock, so one of those next to a queue is not excluded. Upgrade: take the lock there too.
7. `app.js`, pick: no dependency or bundle analysis (the order is the user's: tick order, then up/down on the confirmation). Upgrade: an order hint (hosts after their plugins), if users remove a host first by mistake.
8. `app.js`, summary: leftovers that two batch programs shared are offered by both reviews once both are gone, and the second apply reports them
   already gone. Upgrade: a combined review, if that confuses users.

## Not done
A combined review screen; an automatic "next program" after each review; a batch pill or grouping in History (needs `Operation.batch` and a helper
`Begin` field); a maximum batch size. (Silent uninstallers: done in 3e, docs/quiet.md; the lab batch scenario `batch-quiet` is written.)

Launcher games (docs/launchers.md): a Steam game in the queue waits on its library, not on processes; a cancel in Steam's dialog is not seen (the wait ends on
"Не ждать дальше" or the timeout, and then the batch stops `StillRunning` as usual); a launcher run records no exit code, so it never stops the queue with `Restart`.
