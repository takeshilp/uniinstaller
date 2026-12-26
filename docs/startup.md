# Startup manager (roadmap 3c)

What Windows starts by itself, a switch for each entry with a journal, and deletion of broken entries. Code: `crates/core/src/startup.rs`, `crates/core/src/ops/broken.rs`,
`crates/core/src/startup/history.rs`, the startup commands in `src-tauri/src/main.rs` and `src-tauri/src/diagnostics.rs`,
`ui/app.js` and `ui/startup-history.js`. The read-only CLI is `uni startup [--journal]`.

## Places read (kinds)
- `Run`: `HKCU` and `HKLM` `...\CurrentVersion\Run`, the 32-bit `HKLM` `Wow6432Node\...\Run` (approved key `Run32`). `RunOnce` and the policy `Run` keys are their own kinds and report only.
- `Folder`: the user and the common Startup folders (files, `.lnk` targets read; a reparse point is report only). The first `MAX_STARTUP` files of a folder.
- `Package`: `HKCU\Software\Classes\Local Settings\...\AppModel\SystemAppData\<family>\<TaskId>` subkeys that have a `State` DWORD (1 off, 2 on, 3 and 4 policy). Report only.
- `Task`: scheduled tasks with a logon or boot trigger; `Service`: automatic services (start 2, delayed or not), including trigger-start ones.
- Ids: `value:<key>|<name>`, `path:<file>`, `pkgtask:<family>|<task>`, `task:<path>`, `service:<name>`. A hive or place that cannot be read goes to `unread` (a note, not an error).

## StartupApproved (measured on the owner's machine)
A 12-byte `REG_BINARY` under `...\Explorer\StartupApproved\{Run, Run32, StartupFolder}` (HKCU, and HKLM for machine places). Byte 0: `02` on, `03` off, `06` and `07` shown only
(bit 2, unmeasured, never switched). Bytes 1 to 3 are zero; bytes 4 to 11 are a FILETIME (the time of the change). Anything else is `Unknown`: read, never written.
Disable writes `03 00 00 00` plus the FILETIME; enable writes `02` plus eleven zeros. The parent key is created when it is missing; values are never deleted. A value that
does not exist means on. A fresh Windows has no `StartupApproved` key at all until Task Manager writes one (lab run 2026-12-10): reading a missing key or value means on, with no block, and the first switch creates the key with its parents (64-bit view; `Run32` is a subkey of `StartupApproved`, not `Wow6432Node`). Undo writes the on bytes and leaves a key we created. Task Manager reads the same values.

## Scopes, routes, rights
- User entries (HKCU Run, the user Startup folder, the user's own tasks) are changed in the app process. Machine entries (HKLM Run and Run32, the common Startup folder, services, other
  principals' tasks) need the helper: `startup_route(scope, elevated, helper_on, retry)` picks local, helper or "offer the rights". A write answered "access denied" returns
  `STARTUP_DENIED`, the page shows "Нужны права" and retries through the helper (`sdenied`, the retry strip).
- Helper requests (additive, `PROTO` stays 1, `deny_unknown_fields`) include `StartupList {}` (machine rows), `StartupSet { id, seen, on }`,
  `StartupUndo { change, seen }` and `BeginStartup { items }` (1 to 200 ids with `seenDelete`).
  The helper recomputes everything itself: it reads the entry, compares `seen`, recomputes the blocks and refuses a user-scope id (`STARTUP_SCOPE`). docs/elevation.md has the threat model.
- Error codes: `STARTUP_CHANGED` (the page's `seen` is stale: nothing written, reload), `STARTUP_SCOPE`, `STARTUP_LOST`, `STARTUP_REFUSED` (report only or blocked, the reason follows the colon),
  `STARTUP_DENIED`.

## Toggle rules
- `seen` binds the entry identity, scope, raw command, file state, source details and exact setting. A changed task principal, trigger,
  service account, delayed flag or approved bytes invalidate the review, even when the visible switch position is unchanged.
- Journal: `<store>\startup\sc-<ms>.json`, a lock per store. The intent (`before`, intended `after`) is saved first, then the write, then the outcome from a re-read; a crash leaves a record
  that the next change settles (the own store's unfinished records are settled, the other store's are judged for display only). `by_us` on an entry names the record that switched it off,
  re-read after the rewrite. Ids never collide inside one millisecond (a loop). `uni startup --journal` lists the records.
- Services only go between start 2 and 3 (the delayed flag is kept) and are enabled again only from our newest `Done` record with the same `ImagePath`. Disabling a service asks first (a dialog).
- Tasks: `Enabled` through the Task Scheduler API; the helper enables only the user's own principal's task or one it disabled. Windows' own Run entries are toggled as in Task Manager when their value is `02` or `03`.
- Blocks: security products (Security Center), `system` entries (a Windows place) are shown but not changed (`report_only` or a block code); `system` hides the row by default ("Показать системные").
- Toggling never stops a running program or service.

## File states
`Present`, `Gone` (a confident path that does not exist), `Unavailable` (UNC, a removable or missing drive, a reparse point on the way, a cloud placeholder), `Unresolved` (only a first-token
guess). Only `Gone` makes an entry "broken" (pill "Битая запись") and deletable.

## Broken entries: delete and restore
`ops::begin_startup(env, &[SeenEntry])` makes an ordinary Operation with a synthetic app `startup:<ms>`, a synthetic native step (exit 0, so nothing offers an uninstaller),
`op.startup = { entries }` (additive; older builds drop it, so the id prefix is the recognition, `STARTUP_LOST` when the list is gone). Candidates carry `TargetMissing` +15 evidence, are Weak
and never preselected; the user ticks them in the dialog. Apply and restore are the existing ones (the registry backup, the quarantine, `RestoreItems`). `revived` refuses an entry whose
file is back (no longer confirmed `Gone`). Services and tasks without a stored password are deletable; tasks with one and own-account services are refused. Entries delete through the helper when the place is a machine one.

## System entries
`system` is a place rule only (`windows_place`): a command inside the Windows folder or a Windows security place. Store packages and Microsoft apps outside Windows stay visible.
Signatures (roadmap 5c, docs/signatures.md): after the list arrives the page asks `startup_sigs(paths)` once and shows a signer line, the pills `БЕЗ ПОДПИСИ`, `ПОДПИСЬ ПОВРЕЖДЕНА`, `ЗАПРЕЩЁННЫЙ СЕРТИФИКАТ` and the unchecked count. A system row whose file is unsigned, badly signed, untrusted or signed by a non-Microsoft certificate stays visible with the system rows hidden (`sysOdd`, a page rule); `uni startup` still keeps `system` by place with `signer: null`. Display only: no signature blocks or permits a switch.

## GUI
Tab order: Программы, Автозагрузка, История. The list is grouped (Реестр, Папка «Автозагрузка», Приложения из Microsoft Store, Задачи при входе и запуске, Службы) with collapsible groups (`h3 > button[aria-expanded]`).
A row: name, pills (Битая запись, Системная, Нужны права, Один раз, Политика, По событию, Для всех, Только просмотр, Защищено, Отключено), the command, the owner program, a switch `button[role=switch]` (report-only rows have none and say why on
the second line). Search (`#sq`), the system filter, the "Удалить битые записи (N)" dialog, a toast with "Вернуть" after a switch. Keys: the list is one roving Tab stop (Up, Down, Home, End,
PageUp, PageDown), Space or Enter on the switch toggles, Left and Right collapse or expand a group, Delete asks to delete a broken entry, Ctrl+F or a letter goes to the search, F5 reloads.
A deleted-entries operation in History still shows the pill "АВТОЗАГРУЗКА" and the entry names.

## Change history (0.22 H-1)

Open **Автозагрузка → Журнал изменений**. Each row shows the time, entry, program, source, scope, outcome, old setting,
new setting (intended for an incomplete write) and live state. F5 reads the journal again. The local view merges both stores,
reads each relevant source once and looks up services by distinct name. A missing original uses only a recognizable
executable name from the record. No command from history is run or used to probe the disk.

Only the unique newest completed change to the same entry can offer Undo. A tie across stores, an incomplete journal,
an interrupted change, a missing or ambiguous entry, protection, an unknown setting or an older record without a binding
prevents that action. The button and the switch notification retain the reviewed record, store and live binding.
They never retarget an entry after refresh. A service change keeps its separate confirmation.

The GUI checks the combined journal order before forwarding a protected request. The helper uses only its own journal
and rechecks machine scope. Under the store lock, the writer re-reads the record and live entry, compares the full binding
and requires the recorded after state. It performs an ordinary inverse switch and records the result. It never writes
the old bytes from history. The directory is pinned before the lock is opened. Redirection or an intent too large for
the 64 KiB record reader stops the operation before the system setting changes.

The [private JSON preview](diagnostics.md#startup-summary) is the only export here. The detailed CLI journal stays local.
See `crates/core/tests/startup_history.rs`, `startup_set_through_the_pipe` and the `startup22sb` and `startupkeyssb` UI fixtures.

## Tests
- `crates/core/tests/startup.rs`: 19 tests plus the ignored `real_system_startup` (read only, `-- --ignored --nocapture`). Every write runs in the sandbox stand-ins: HKCU `uniinstaller-tests\<tag>`
  (the machine places keep the scope Machine), stand-in tasks (triggers, logon type, user, last run, restored from the Xml marker) and services. `uni sandbox-seed` seeds them (`sandbox::seed_startup`).
- `crates/core/tests/helper.rs`: three pipe tests (list, set, begin). `src-tauri`: `startup_route_table`. UI: `startupkeyssb` (36 checks) and the shots `startupsb`, `startupsyssb`, `startuprightssb`,
  `startupdelsb`, `startupsvcsb`, `startuptoastsb`, `startupemptysb`, `startuploadsb`, `startupunreadsb`, `startuppkgsb` (docs/ui-mocks.md).
- Rights-dependent tests state both cases (CI runners are elevated, this machine is not).

## Lab
`startup-toggle` (rule 29, docs/lab-scenarios-managers.md): run 20261210-141423 PASS (the first run 20261210-140929 found the missing `StartupApproved` key and a lab hash bug, both fixed). `uni-lab startup list|set <id> on|off|delete <id>...` calls the core directly as the guest administrator.

## Gates (owner, the agent only reads)
- Task Manager and `06`/`07`: the owner enables and disables SecurityHealth in Task Manager; the agent reads the HKLM approved bytes before and after. If Task Manager writes `06` and `02`, the rule and the shortcut change.
- Package tasks (S10, not built): the owner toggles an enabled package task off and on in Task Manager; the agent reads `State`, `LastDisabledTime`, `UserEnabledStartupOnce`; then a lab round trip with the
  msix test package proves our direct write survives a restart of Explorer. Without both, packaged startup tasks stay report only.
- docs/manual-checks.md lists the checks of Task Manager's "Отключено" and a real UAC grant.

## Recovery
If the protected store is lost, a service's start type is restored from the journal text printed by `uni startup --journal` with `sc config <name> start= delayed-auto` (or `demand` to undo).

## Shortcuts
Listed in docs/shortcuts-system.md ("Startup manager"); each has a `// shortcut:` line at the top of `startup.rs` or at its place.
