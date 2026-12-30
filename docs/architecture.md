# Architecture

The data model (operations, plans, candidates, items and their fields, with the downgrade notes) is in `docs/data-model.md`.

## Crates and modules
`crates/core` (`uni_core`): `model` (serde types), `env` (Env, Folders, sandbox), `paths` (normalisation, canonical form, file id,
walk, move/restore), `safety` (protected paths, registry shapes, tiers), `registry` (view-aware access, capture, restore),
`inventory` (list apps: `list_programs` registry only, `list_apps` programs plus packages, hidden entries, entry state), `command` (UninstallString to Launch), `native` (run uninstaller, process tree), `shortcuts` (.lnk),
`manager` (package managers, docs/package-managers.md: roots, `scoop`, `choco`, `winget` readers, `places`, `command`/`can_run`; `ops/manager_run.rs` runs the tools, `native::run_tool` captures their output), `scan` (evidence, candidates, plan), `startup` (the startup manager, docs/startup.md: places, StartupApproved, journal; `ops/broken.rs` is its delete operation), `ops` (journalled flow), `elevation` (token facts, the `runas` launch), `store` (the protected store, docs/elevation.md), `helper` (the elevated helper: named-pipe protocol, server and client, docs/helper.md), `kv` (Valve KeyValues parser for the Steam files, hostile input) and `launcher` (launcher games, Steam first: detection, state, places, docs/launchers.md), `sandbox`, `batch` (batch uninstall: the queue and its record, docs/batch.md), `trace` (install tracing: snapshots, diff, journals), `force` (forced removal by path), `msi` (Windows Installer registrations: the manifest and the shared-component rule, docs/msi.md), `inno` (Inno Setup uninstall logs read by `begin` as evidence: the bounded parser, the trust tiers, docs/inno.md), `msix` (Store and MSIX packages as a second program source: identities, the package read, the sandbox stand-in, docs/store-apps.md), `icon` (program icons for the GUI: DisplayIcon or uninstaller exe read as data, 64 px PNG), `who` (report-only: what references one file or folder, docs/who-references.md), `sysobj` (Windows services and scheduled tasks: readers, Service Control Manager and Task Scheduler calls, sandbox stand-ins), `finder` (uninstall by window, read only: process and window reads, the mapping of a process or a dropped path to a listed program, a package, Steam or a forced removal, docs/window-pick.md), `references` (references into a folder or to a file: firewall rules, handlers, COM servers, event sources, docs/references.md; it also judges a handler's `shell` key for removal, docs/handlers.md). `crates/cli`: `uni` (library `uni_cli` plus the binary): the read commands and, since roadmap 3r, the acting commands (`flow`, `select`, `seen`, `exit`, `term`, docs/cli.md); `store::stores`, `ops::route` and `helper::launch` in the core are shared with `src-tauri`. `crates/lab`: `uni-lab`, the lab-only driver (never shipped, see docs/lab.md). `src-tauri`: Tauri commands; `finder.rs` (the finder state, its commands and the drop target) and `picker.rs` (the overlay picker threads), docs/window-pick.md.

## GUI shell
`ui/` is plain HTML, CSS and JS with no build step: `app.js` (state, `set()`/`render()`, views, the keyboard block), `strings.js` (all Russian text, error and status maps), `styles.css` (tokens, themes, forced colors), `index.html` (sidebar, title bar, live regions). `src-tauri` holds only commands over `uni-core`, the updater and dialog plugins, `tauri-plugin-window-state` (size, position, maximized) and the window shell (`transparent` window; `apply_backdrop` sets the Mica backdrop with an own `DwmSetWindowAttribute` call on build 22621 or newer and `app_info.backdrop` reports the real result; the `window_theme` command sets the dark flag and the window-layer colour; the minimum size is clamped to the work area). Design rules, themes and checks: docs/ui.md "UI style".

## Pipeline
`describe` parses the uninstall command; `begin` records the pre-uninstall snapshot; `run_native` runs the vendor uninstaller and waits for
the whole process tree (`ShellExecuteExW` plus Toolhelp polling; nothing is ever killed); `scan_leftovers` (live preconditions: entry not
present, reboot done) builds the plan; `apply` revalidates every item right before acting, journals it (the manifest is saved before each action; a failed, changed or deferred outcome at once;
ordinary successes and refusals ride on the next save, which `recover_in_progress` makes safe after a crash; every outcome once after the loop and once at the end; a
quarantine slot named by any record is never reused), moves files into quarantine by handle (checked by file id) or
deletes registry items after a structured backup; `restore` puts everything back without overwriting.
Speed (roadmap 12, docs/research-results.md section 12): the reads of a scan that do not depend on the other programs (scheduled tasks, references into the folder, shortcuts and their targets, the Windows Installer
registrations of an operation with a manifest) start on their own threads as soon as the request knows its program (`scan::prefetch`, called by `ops::preview` and `ops::scan_leftovers` before `others`, and at the entry
of `scan_links` for every other caller) and are joined where the scan needs them; the package read, `anchors_of` (chunks on threads, joined in order), the task reader (4 workers) and the Windows Installer registrations
(8 threads, joined in order) are faster; `batch::prepare` reads the program list once per call. The snapshot rule is unchanged: everything is read inside one request, nothing is kept across requests,
`scan_leftovers` starts its prefetch only after the live-entry check (the uninstaller has finished), and `apply` reads live.
Per-item restore (`ops::restore_items(op_id, [{id, atMs}])`): the GUI sends the ids as it showed them with each record's `at_ms`, and the call is refused whole (`RESTORE_CHANGED`) when any stored `at_ms` differs
(`apply` makes `at_ms` strictly grow when it replaces a record, so a changed record cannot keep its stamp). Before anything is touched: every chosen item must be in the operation and have a backup (`RESTORE_UNKNOWN`; one already `Restored` is skipped), and each
chosen item whose container (a folder for a path, a key for a key, a value or a revert) is an open item of the operation that is absent now must be chosen too, transitively (`RESTORE_NEEDS`, the ids follow the text);
a container that exists is never pulled and never merged into. Then one intent save marks all chosen items (`restore` cleared, `restore_ms` = now) and only then are they acted on, in `restore_rank` order (paths shallow
first, then keys shallow first, then values and reverts, then services and tasks; ties by record index descending). An outcome other than `Restored` is saved at once; `Restored` outcomes ride on the final save.
After a key is restored, open value and key items inside it that now equal their backup are settled as `Restored` ("came back with its key") by comparison only. `Restored` is final: both `restore` (all open items,
unbound: lab, tests, `Request::Restore`) and `restore_items` skip it. A restore that never saved its outcome (a crash) is "interrupted": `restore_ms` set, `restore` None, a backup listed. `recover_interrupted` (read only, in
`restore_locked` and in `purge_loaded`) settles a path item as `Restored` ("restored before an interruption") only when its payload is gone and the object at the original path has the file id the plan's candidate recorded;
anything else stays interrupted and is acted on again when chosen. `ops::restore_links(op, ids)` (read only, for the GUI dialog and the same rule enforced above) answers `needs` (enforced) and `uses` (a hint: a chosen service or
task whose program file lies in a path item that stays removed). Everything about it, the GUI included: docs/restore.md.
The GUI never sends a plan back to Rust (ids and file indices would lose precision in JS); it sends candidate ids.

## Storage
[Manual snapshots](snapshots.md) use a separate `snapshots` directory in the active data store. The four
`snapshot_*` commands never use operation manifests, restore links, selection tickets or the helper.

[Named program views](program-views.md) are predicates in `ui/filters.js`. Their only storage is the
current WebView profile. [Diagnostics](diagnostics.md) independently reads snapshot coverage and combined
history in the core. The three `diagnostic_*` commands keep one aggregate in memory until the user
chooses a local directory, requests another preview or leaves the tool.

The [secondary quarantine module](volume-quarantine.md) handles fixed NTFS drives outside the store volume.
It journals a slot in the same manifest, flushes each move's outcome immediately and keeps the payload on its own drive.
The following layout describes the primary store.
`%LOCALAPPDATA%\uniinstaller-data` (sandbox `<root>\data`) holds `operations\op-<ms>\manifest.json` and `q\<n>_<name>`
quarantine payloads. Exports in `plans\` and `reports\` omit registry payloads and previous revert data. Operation IDs match `^op-[0-9]{1,20}$`.

`paths::write_record` publishes mutable manifests, settings, batch records, traces, startup changes and upgrade records.
It expands the [long spelling of a short parent](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getlongpathnamew),
pins the directory, exclusively creates a sibling, checks both handle paths, flushes the bytes and renames by handle.
A failed rename cleans up that same temporary file. Only a mutable record can request replacement.
If the ordinary rename returns access denied, the [extended rename flags](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information)
let a shared reader finish on the previous bytes. The writer never requests a read-only attribute override.
New reports, new batches, quarantine moves and restores keep their no-replacement rules.
`operations\op-<ms>\lock` (created empty on first use) is the per-operation lock across processes (`ops::lock_op`): `OP_LOCK` of this process first, then an exclusive handle on that file
(no sharing, a reparse point is not followed, released by the OS when the process dies). Every entry point that loads and saves an existing manifest takes it before the load: `run_native`, `record_native`,
`scan_leftovers`, `apply`, `apply_seen`, `close_and_retry`, `remind_after_reboot`, `purge`, `restore`, `restore_items` and each operation of the retention sweep. Another window or helper holding it makes the caller retry
every 50 ms for 2 s and then fail with `OP_BUSY`; the sweep skips a busy operation. `begin`, `begin_forced`, `run_launch` and `trace::install` create a new operation and keep the plain `OP_LOCK`.
History is a list of summaries (`OpSummary`: id, date, program name, status, item count, forced, restart marker). Every manifest is still read in full, so an unreadable one is shown as `Broken`
(5.4 ms for a 3 MB manifest, well under 0.1 ms for a typical one; a light parse is 3x faster but would list some unreadable manifests as normal rows). The GUI reads one operation in full when it is opened
(`load_op`, from the store that holds it, no rights needed); the restart banner loads only the operations whose restart marker is set.
The [0.18 reader](performance.md#history) decodes ordinary manifests in a bounded pool and serializes large decodes.
Read cancellation is separate from all operation locks, confirmations and journal commits.
Journal cost (`apply`, 300 candidates, 3,500 Windows Installer paths, a save is the whole pretty-printed manifest with `sync_all` and a rename; measured 2026-12-03, release build):
two saves per acted item took 2.8 s and 661 MB written (1 in 30 candidates a registry key), one save per acted item (now) 1.3 s and 330 MB; the floor is one fsynced save, 2.7 ms.
Restore cost (`ops::restore_items`, 300 items in one operation, a 313 KB manifest, release build, `restore_cost_of_300_items`): 291 ms for the call; every outcome is `Restored`, so it is two saves (the intent save and the final one).
The quarantine folder `q` is deleted by a purge, by hand or by the start-up sweep after the period in the settings, 90 days by default (docs/backups.md). `Retained` (what the sweep did, for the start-up notice) is transient, never stored.
`settings.json` and `settings.lock` sit next to `operations\` in each store (`settings.rs`, docs/backups.md "Settings file"): the backups switch and period, written under the lock (tmp, `sync_all`, rename), read with one hard link, at most 64 KB, a link not followed; the sweep merges the two stores' files to the safer value. An older build ignores both.
An elevated process uses `<ProgramData>\uniinstaller\<user SID>` instead (sandbox: `<root>\pstore`), created with an exact admin-only DACL; same layout inside. See docs/elevation.md.
`traces\tr-<ms>.json` (sandbox: `<root>\data\traces`): one install trace journal each, ids `^tr-[0-9]{1,20}$`. Line 1 is
`uniinstaller-trace <version> sha256:<hex>`. The rest is compact JSON and the hash covers exactly those bytes. The writer publishes both parts together.
`trace::load` rejects a bad header, a newer header or schema, a checksum mismatch, invalid JSON and an id that differs from the file name. `trace::find_for` reads journals only where `ops::store_guard` allows (an elevated process: the protected store) and marks a journal whose kept previous value does not hash to its `before` as `Distrust::Altered` (docs/tracing.md).
Journals are never deleted; the newest journal linked to a program supersedes older ones.
`batches\b-<ms>.json` (sandbox `<root>\data\batches`) holds one record per [batch](batch.md), IDs `^b-[0-9]{1,20}$`,
in the store of the process that ran it. Records are never purged. See [recovery and reporting](batch-recovery.md).

## Program icons
- `icon::source(app, env)`: the DisplayIcon file and index (`path[,index]`, negative = resource id) when it is a local existing file, else (Windows Installer programs) the `ProductIcon` of `Installer\Products\<squished product code>` (`msi::squish`, `Env.installer_products`: the machine's key, or the user's for a per-user program; the same local-file checks), else the uninstaller when it is an `.exe`
  outside the Windows folder (never msiexec, rundll32 or another system binary); otherwise None and the GUI keeps the letter tile. UNC values are skipped so the list never
  touches a network share. `inventory::icon_path` is not changed (scan, force and trace use it).
- `icon::extract(path, index)`: `SHDefExtractIconW` (64 px, loads the file as data, never runs it, no COM) then `GetIconInfo` + `GetDIBits` to BGRA, alpha from the AND mask
  for legacy icons without alpha, RGBA PNG through the `png` crate; every GDI handle is freed.
- GUI: `list_apps` remembers the apps by id (`IconSlot`), the new command `app_icon(id)` returns a PNG data URL (session cache by file and index); the JS queue fetches
  4 at a time in page order after each render, an error or None keeps the letter. The CSP was unchanged (`img-src 'self' data:` already allowed it). History rows keep the letter.
- Measured on the owner's machine, 2026-11-19 (`real_system_icons`, debug build, one thread): 282 programs (94 visible), 103 icons (75 visible), 179 letters, 89 distinct
  sources, 1.4 s. Every entry with a DisplayIcon got an icon. Discord (`Update.exe`) and rustup (`rustup.exe`) have no icon resources at all, so they keep the letter.

`InstalledApp.package` (`PackageInfo`, `msix:<family>` ids), `Launch.package_full_name` and the new `HiddenReason` values: docs/store-apps.md. All additive (`serde(default, skip_serializing_if)`), no schema bump; downgrade: an older build drops the two fields at its next save and lists an operation with a new hidden kind as `Broken`; do not open, rescan, restore or purge a package operation in an older build.

See docs/safety.md and docs/hidden-programs.md.

## Services and tasks
`Target::Service { name }` (id `service:<lower name>`) and `Target::Task { path }` (id `task:<lower path>`), `Ident::Service { node, running }` (the whole service key; `running` is display-only and ignored by `ops::same_ident`) and `Ident::Task { xml, actions, enabled }`, `Group::Services` (appended after Revert, subject to D1 and separate system confirmation), `BlockCode::Unsupported`, and `Env.tasks` (the sandbox's stand-in for the Task Scheduler; `None` on the real system). All additive: the schema stays 2, a manifest without a service or task is byte-identical, and an older build (0.2.0, hidden-apps, force, icons) lists an operation whose plan holds one as `Broken`. Do not rescan or restore such an operation in an older build. See docs/services.md.

`Operation.links` (`Vec<String>`, `serde(default, skip_serializing_if = "Vec::is_empty")`, JSON `links`): the shortcut paths into the program's folder at `begin`, at most 50, for usage traces (docs/usage-traces.md). A manifest without shortcuts stays byte-identical, there is no schema bump; downgrade: an older build ignores the field and drops it at its next save, so a rescan there finds no trace by a recorded shortcut. `Operation.aumids` (`Vec<LinkAumid { id, exe }>`, JSON `aumids`, `serde(default, skip_serializing_if = "Vec::is_empty")`, additive, no schema bump): the application IDs the program's own shortcuts and taskbar pins carried at `begin`, at most 20 (docs/usage-traces.md, "By AUMID"); `Operation.links` is now also recorded for a program whose folder comes from the uninstaller and the icon (`own_folder_raw`). A manifest without IDs stays byte-identical; an older build ignores the field and drops it at its next save, and blocks the new candidates at apply (a tile, notification or class key is `ProtectedRegistry` there, a FeatureUsage value falls to the RegValue fallback), so a downgrade then upgrade only loses IDs and fails closed. `Group::Traces` (JSON `traces`) holds the usage values (`Target::RegValue`, `Ident::Value`) and, since 13a, the ID and path-tree keys (`Target::RegKey`, `Ident::Key`; docs/usage-traces.md); the model also carries `Target::FirewallRule { id }`, `Ident::Rule { text }` and `Group::Firewall` (JSON `firewallRule`, `rule`, `firewall`), for a firewall rule of the program's folder (the rule's registry value name is its id, `Ident::Rule.text` the rule string as stored; docs/firewall.md); an older build lists an operation that holds one as `Broken`; do not open, rescan or restore it there.

See docs/tracing.md.

See docs/safety.md.

See docs/force.md.

See docs/lab.md.

## Shared install logs
`shared.rs` (roadmap 3l, report only, docs/shared-logs.md): the closed file format and its parser, the store `<data_dir>\shared-logs`, exact matching to a program, the report rows (`view`, `for_app`, `for_op`) and the export (`export_preview`, `export_write`). It reads the plan only to drop rows the scan already offers, adds no group, evidence or operation field, and writes only its own store. CLI: `crates/cli/src/shared_log.rs`; GUI: `sharedCard` and the export dialog.

## Installed together
`installed_with.rs` reads the trace journals (`trace::journal_ids`, `load`, `consistent`, `trust`) and the program list and answers `InstalledWith` (transient types in `model.rs`, nothing stored): the programs whose Uninstall entry the same traced installer run created, minus drivers, runtimes, Microsoft, the same publisher and the like. Two read-only Tauri commands, `installed_with` and `installed_with_after`; choosing the suggestions goes through the existing batch confirmation. See docs/installed-with.md.

## Startup manager
Read (`startup::list`) and switch (`startup::set`, journal `<store>\startup\sc-<ms>.json`) in `startup.rs`; deleting broken entries is an ordinary Operation with a synthetic app `startup:<ms>` and `op.startup`
(`ops/broken.rs`, recognised by the id prefix). Machine entries go through three additive helper requests; Tauri routes with the pure `startup_route`. The tab is the second of three. See docs/startup.md.

## Leftovers with no program
`orphans.rs` with `orphans/index.rs`, `disk.rs` and `rules.rs` (read only, transient types, nothing stored; the JSON export is the only write, on the user's click). One pass reads every place once (`who::feed`, `references::collect_all`, `msi`, the vendor keys, the Uninstall keys, other profiles' loaded hives), indexes the texts that name a root by the first component after it, then judges each depth-1 folder with ordered exclusions and sorts what is left into groups. The GUI keeps one report, a cancel flag and a single-flight slot (`OrphanSlot` in `src-tauri`). See docs/orphans.md.

## Registry mentions
The read-only walk in `mentions.rs` covers HKCU, the user's classes, HKLM\SOFTWARE and two machine keys with up to eight workers.
`Env.mention_roots` defines the roots. Registry links are skipped. `Operation.path_forms` holds the long and 8.3 folder
spellings captured at `begin`. Old manifests can omit this field.

- On the system, the window uses the keyed `mentions_find` and `mentions_cancel` slot. `uni mentions <op>|--app <id> [--json|--csv]`
  can also show the read-only prediction from `mentions/places.rs`. The report stays transient.
- In a seeded sandbox `mentions/review.rs` loads raw hits alongside reference prefetch. Section K5 follows the targeted
  sections and adds ordinary registry and trace candidates. `Plan.mentionIds` selects this presentation in the window.
  The same live rules run again before apply. The normal journal holds the original bytes for removal or list editing.
  Restore checks the backup shape and scope independently of the current plan.

See [Registry mentions](mentions.md) and [the remaining decisions](mentions-next.md).

## Known shortcuts
The list is in docs/shortcuts.md.
