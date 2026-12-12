# Architecture

## Crates and modules
`crates/core` (`uni_core`): `model` (serde types), `env` (Env, Folders, sandbox), `paths` (normalisation, canonical form, file id,
walk, move/restore), `safety` (protected paths, registry shapes, tiers), `registry` (view-aware access, capture, restore),
`inventory` (list apps: `list_programs` registry only, `list_apps` programs plus packages, hidden entries, entry state), `command` (UninstallString to Launch), `native` (run uninstaller, process tree), `shortcuts` (.lnk),
`manager` (package managers, docs/package-managers.md: roots, `scoop`, `choco`, `winget` readers, `places`, `command`/`can_run`; `ops/manager_run.rs` runs the tools, `native::run_tool` captures their output), `scan` (evidence, candidates, plan), `startup` (the startup manager, docs/startup.md: places, StartupApproved, journal; `ops/broken.rs` is its delete operation), `ops` (journalled flow), `elevation` (token facts, the `runas` launch), `store` (the protected store, docs/elevation.md), `helper` (the elevated helper: named-pipe protocol, server and client, docs/elevation.md), `kv` (Valve KeyValues parser for the Steam files, hostile input) and `launcher` (launcher games, Steam first: detection, state, places, docs/launchers.md), `sandbox`, `batch` (batch uninstall: the queue and its record, docs/batch.md), `trace` (install tracing: snapshots, diff, journals), `force` (forced removal by path), `msi` (Windows Installer registrations: the manifest and the shared-component rule, docs/msi.md), `inno` (Inno Setup uninstall logs read by `begin` as evidence: the bounded parser, the trust tiers, docs/inno.md), `msix` (Store and MSIX packages as a second program source: identities, the package read, the sandbox stand-in, docs/store-apps.md), `icon` (program icons for the GUI: DisplayIcon or uninstaller exe read as data, 64 px PNG), `who` (report-only: what references one file or folder, docs/who-references.md), `sysobj` (Windows services and scheduled tasks: readers, Service Control Manager and Task Scheduler calls, sandbox stand-ins), `finder` (uninstall by window, read only: process and window reads, the mapping of a process or a dropped path to a listed program, a package, Steam or a forced removal, docs/window-pick.md), `references` (references into a folder or to a file: firewall rules, handlers, COM servers, event sources, docs/references.md; it also judges a handler's `shell` key for removal, docs/handlers.md). `crates/cli`: `uni` (library `uni_cli` plus the binary): the read commands and, since roadmap 3r, the acting commands (`flow`, `select`, `seen`, `exit`, `term`, docs/cli.md); `store::stores`, `ops::route` and `helper::launch` in the core are shared with `src-tauri`. `crates/lab`: `uni-lab`, the lab-only driver (never shipped, see docs/lab.md). `src-tauri`: Tauri commands; `finder.rs` (the finder state, its commands and the drop target) and `picker.rs` (the overlay picker threads), docs/window-pick.md.

## GUI shell
`ui/` is plain HTML, CSS and JS with no build step: `app.js` (state, `set()`/`render()`, views, the keyboard block), `strings.js` (all Russian text, error and status maps), `styles.css` (tokens, themes, forced colors), `index.html` (sidebar, title bar, live regions). `src-tauri` holds only commands over `uni-core`, the updater and dialog plugins, `tauri-plugin-window-state` (size, position, maximized) and the window shell (`transparent` window; `apply_backdrop` sets the Mica backdrop with an own `DwmSetWindowAttribute` call on build 22621 or newer and `app_info.backdrop` reports the real result; the `window_theme` command sets the dark flag and the window-layer colour; the minimum size is clamped to the work area). Design rules, themes and checks: docs/ui.md "UI style".

## Pipeline
`describe` parses the uninstall command; `begin` records the pre-uninstall snapshot; `run_native` runs the vendor uninstaller and waits for
the whole process tree (`ShellExecuteExW` plus Toolhelp polling; nothing is ever killed); `scan_leftovers` (live preconditions: entry not
present, reboot done) builds the plan; `apply` revalidates every item right before acting, journals it (the manifest is saved before each action; a failed, changed or deferred outcome at once;
successes and refusals ride on the next save, which `recover_in_progress` makes safe after a crash; every outcome once after the loop and once at the end; a
quarantine slot named by any record is never reused), moves files into quarantine by handle (checked by file id) or
deletes registry items after a structured backup; `restore` puts everything back without overwriting.
Speed (roadmap 12, docs/research.md section 12): the reads of a scan that do not depend on the other programs (scheduled tasks, references into the folder, shortcuts and their targets, the Windows Installer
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
`%LOCALAPPDATA%\uniinstaller-data` (sandbox: `<root>\data`): `operations\op-<ms>\manifest.json` (+ `.tmp`, synced then renamed) and `q\<n>_<name>`
quarantine payloads; `plans\` and `reports\` exports (registry payloads and a revert's previous data stripped). Op ids match `^op-[0-9]{1,20}$`.
`operations\op-<ms>\lock` (created empty on first use) is the per-operation lock across processes (`ops::lock_op`): `OP_LOCK` of this process first, then an exclusive handle on that file
(no sharing, a reparse point is not followed, released by the OS when the process dies). Every entry point that loads and saves an existing manifest takes it before the load: `run_native`, `record_native`,
`scan_leftovers`, `apply`, `apply_seen`, `close_and_retry`, `remind_after_reboot`, `purge`, `restore`, `restore_items` and each operation of the retention sweep. Another window or helper holding it makes the caller retry
every 50 ms for 2 s and then fail with `OP_BUSY`; the sweep skips a busy operation. `begin`, `begin_forced`, `run_launch` and `trace::install` create a new operation and keep the plain `OP_LOCK`.
History is a list of summaries (`OpSummary`: id, date, program name, status, item count, forced, restart marker). Every manifest is still read in full, so an unreadable one is shown as `Broken`
(5.4 ms for a 3 MB manifest, well under 0.1 ms for a typical one; a light parse is 3x faster but would list some unreadable manifests as normal rows). The GUI reads one operation in full when it is opened
(`load_op`, from the store that holds it, no rights needed); the restart banner loads only the operations whose restart marker is set.
Journal cost (`apply`, 300 candidates, 3,500 Windows Installer paths, a save is the whole pretty-printed manifest with `sync_all` and a rename; measured 2026-12-03, release build):
two saves per acted item took 2.8 s and 661 MB written (1 in 30 candidates a registry key), one save per acted item (now) 1.3 s and 330 MB; the floor is one fsynced save, 2.7 ms.
Restore cost (`ops::restore_items`, 300 items in one operation, a 313 KB manifest, release build, `restore_cost_of_300_items`): 291 ms for the call; every outcome is `Restored`, so it is two saves (the intent save and the final one).
The quarantine folder `q` is deleted by a purge, by hand or by the start-up sweep after the period in the settings, 90 days by default (docs/backups.md). `Retained` (what the sweep did, for the start-up notice) is transient, never stored.
`settings.json` and `settings.lock` sit next to `operations\` in each store (`settings.rs`, docs/backups.md "Settings file"): the backups switch and period, written under the lock (tmp, `sync_all`, rename), read with one hard link, at most 64 KB, a link not followed; the sweep merges the two stores' files to the safer value. An older build ignores both.
An elevated process uses `<ProgramData>\uniinstaller\<user SID>` instead (sandbox: `<root>\pstore`), created with an exact admin-only DACL; same layout inside. See docs/elevation.md.
`traces\tr-<ms>.json` (sandbox: `<root>\data\traces`): one install trace journal each, ids `^tr-[0-9]{1,20}$`. Line 1 is
`uniinstaller-trace <version> sha256:<hex>`, the rest is compact JSON and the hash covers exactly those bytes; written to `.tmp`, synced, renamed.
`trace::load` rejects a bad header, a newer header or schema, a checksum mismatch, invalid JSON and an id that differs from the file name. `trace::find_for` reads journals only where `ops::store_guard` allows (an elevated process: the protected store) and marks a journal whose kept previous value does not hash to its `before` as `Distrust::Altered` (docs/tracing.md).
Journals are never deleted; the newest journal linked to a program supersedes older ones.
`batches\b-<ms>.json` (sandbox: `<root>\data\batches`): one batch uninstall record each, ids `^b-[0-9]{1,20}$`, in the store of the process that ran it, never purged. See docs/batch.md.

## Data model
Rust sends codes (EvidenceCode, BlockCode, ItemStatus, OpStatus, Group); `ui/strings.js` maps them to Russian. Candidate ids are
`target_key(target)`: `path:<norm>`, `key:<hive><view>:<lower path>`, `value:<same>|<lower name>`, stable across rescans.
Schema 2 (stage 2) adds `Target::RegRevert { key, name, previous }` (ids `revert:<hive><view>:<lower path>|<lower name>`), `Group::Revert`,
`ItemStatus::Reverted`, `EvidenceCode::{TraceCreated, TraceModified}`, `Plan.trace` and `AppDetails.trace` (`TraceUse`, `serde(default)`), and the
trace types `Print`, `Change`, `TraceChange`, `TraceJournal`, `TraceLink`, `TraceSummary`, `Distrust`. Schema-1 manifests (0.1.x) still load and restore
(a test keeps a real 0.1.1 manifest as a fixture); a manifest with a newer schema is refused. Downgrade: 0.1.x lists a schema-2 manifest that uses
the new variants as `Broken`. `Distrust::Altered` is additive; an older build lists an operation whose plan says `altered` as `Broken`.
`Candidate.needs_rights` (JSON `needsRights`, `serde(default, skip_serializing_if = Not::not)`, so plans of older builds read `false` and a plan without one is byte-identical) is set by `scan::make` for an unblocked path row outside the user's profile that `paths::delete_denied` finds undeletable for the scanning process (docs/elevation.md). The helper's requests carry ids and picked paths only, never a `Candidate` or a `Plan`, so the field is not in a pipe type.
Look-alike removal (docs/lookalike-names.md, switched off) adds `Group::Lookalike` and `EvidenceCode::Lookalike`, appended last with no `serde(other)`, SCHEMA stays 2: an older build lists an operation that holds one `Broken` (no real-system plan has one while `OFFER` is false). `Plan.lookalikes` (docs/lookalike-names.md) is the same kind of additive report-only field (`serde(default, skip_serializing_if = "Vec::is_empty")`, its rule enum has `serde(other) Unknown`): older builds ignore it, other plans stay byte-identical. `Plan.saves` now also lists a non-Steam program's Documents places (docs/launchers.md).
Launcher games (docs/launchers.md) add `Launch.launcher` (`LauncherGame`), `NativeRun.launcher_gone_ms` and `Plan.saves`, all `serde(default, skip_serializing_if)`: other programs' manifests stay byte-identical and `SCHEMA` stays 2. Downgrade: an older build ignores the fields and drops them at its next save; it then reads the emptied Steam key as `Present` ("still installed"), which fails closed.
`InstalledApp.hidden` (`HiddenReason`, `serde(default, skip_serializing_if = "Option::is_none")`) marks an entry Apps & Features hides; visible
programs serialize byte-identically, so there is no schema bump and 0.2.0 ignores the field.
`InstalledApp.shared_component` (`serde(default, skip_serializing_if = "std::ops::Not::not")`, JSON `sharedComponent`, docs/safety.md) is the name-based "looks like a shared component" hint: absent when false, so manifests, batch records and `uni list|show --json` of other programs stay byte-identical; the shared-log export does not embed `InstalledApp`, its format is unchanged; an older build ignores the field.
`Operation.forced` (`Forced { picked, folder, search_names }`, `serde(default, skip_serializing_if = "Option::is_none")`) marks a forced removal; normal manifests stay
byte-identical, there is no schema bump and no new `OpStatus` (0.2.0 and the hidden-apps build ignore the field, list the operation as a normal one and can restore it).
Downgrade: 0.2.0 lists a forced operation as a normal one and can restore it, but a rescan there treats the folder as corroborated (the found uninstaller sits in it)
Provisioned packages (docs/provisioned.md): `PROVISION_SCHEMA = 4` (after `MANAGER_SCHEMA = 3`), synthetic app id `provision:<family>`, `Operation.provision: Option<Provision>` (`Provision`, `ProvOutcome`, `ProvFacts`; no SID or account name is stored, only a count and `nobody`/`unknown` flags), `PackageInfo.provisioned: Option<ProvisionedInfo>` and `HiddenReason::ProvisionedOnly` (appended); the transients `ProvisionFacts`, `CanReturn` and `ProvisionOptions`; `OpSummary.provision`. Downgrade: an older build refuses schema 4 and lists the operation as `Broken`, never saving over it; a real-system provision operation exists only in the protected store (an elevated GUI or the helper), so builds that never read that store never see one. Code: `ops/provision.rs` (the operation, statuses, reconcile, `provision.lock`), `msix/provisioned.rs` (the read side and the write side with the sandbox stand-in `Env.provisioned`), `ops::load_generic` (every non-provision flow refuses a provision operation with `PROV_OP`).
and preselects shortcuts and Run values; do not rescan forced operations in an older version.
`Operation.msi` (`MsiManifest`) and `EvidenceCode::MsiComponent`: docs/msi.md. `Operation.inno` (`InnoManifest { appId, paths }`, additive, no schema bump) and `EvidenceCode::InnoLog`: docs/inno.md (`inno.rs`; `scan_links` takes the manifest after the MSI one).
`Operation.backup_deleted` (`Option<u64>`, JSON `backupDeleted`) marks an operation whose backup was deleted (`ops::purge`, docs/backups.md) and `ItemRecord.size` (`Option<u64>`) is the scan size of a quarantined payload; both are additive (`serde(default, skip_serializing_if)`), no schema bump, older builds ignore them. `Operation.backup_bytes` is transient: the GUI sets it after loading, like `protected`, and it is never stored. `Operation.restore_point` (`Option<RestorePoint>`, JSON `restorePoint`: outcome, seq, atMs, askedMs, code, endCode, comCode, reused) records the Windows restore point asked for before the uninstall (docs/restore-point.md); additive like the two above, display only, an older build drops it when it next saves the manifest; `PointOutcome` has `#[serde(other)] Unknown` so a later outcome still loads.
`Operation.continue_after_reboot` (`Option<u64>`, `serde(default, skip_serializing_if = "Option::is_none")`, JSON `continueAfterReboot`): when the operation started waiting for a restart. `run_native`
sets it when the uninstaller asked for one (`PendingReboot` with no items); "Повторить после перезагрузки" sets it on an operation with a `Locked` or `AccessDenied` item. Normal manifests stay byte-identical, there is
no schema bump, older builds ignore it. The transient `Holder`, `HolderKind`, `HolderBlock`, `ItemHolders` and `Closed` are answers of `ops::lock_holders` and `ops::close_and_retry`; they are never stored (docs/locked.md).
`Plan.other_users` (`OtherProfile`, `OtherItem`, `ProfileAccess`; `serde(default, skip_serializing_if = "Vec::is_empty")`) holds other users' report-only findings and `Hive::Hku` (`HKEY_USERS`, read only) exists for them; no schema bump, older builds ignore the field (docs/profiles.md).
`Plan.references` (`References`, `Reference`, `Unchecked`, `RefKind` with `serde(other)`; `serde(default, skip_serializing_if = "Option::is_none")`) holds report-only references into the program's folder; no schema bump, older builds ignore the field (docs/references.md).
`Block.path` (`Option<PathBuf>`, `serde(default, skip_serializing_if = "Option::is_none")`) names the one file of a "still there" block (usage traces, firewall rules, handler commands) and `Verify.rescan_may_find` (`u32`, JSON `rescanMayFind`, skipped when 0) counts the rows an apply freed (`ops::rescan_may_find`, docs/handlers.md "Rescan hint"); both additive, no schema bump, older builds ignore them and old manifests stay byte-identical.
`Group::Handlers` (JSON `handlers`, appended last) holds the dangling `shell` keys of file types (`Target::RegKey`, `Ident::Key`, no new evidence code; docs/handlers.md). No schema bump; manifests without such a candidate stay byte-identical. Downgrade: an older build lists an operation whose plan holds a handler candidate as `Broken` (as for services); do not open, rescan or restore it there.
`ItemRecord.restore_ms` (`Option<u64>`, `serde(default, skip_serializing_if = "Option::is_none")`, JSON `restoreMs`): when the last restore of the item started; a manifest never restored stays byte-identical, there is no schema bump
and `SCHEMA` stays 2. Downgrade: an older build drops the field at its next save, so an interrupted restore is no longer marked there and its retention does not know the state (it may purge such an operation after 90 days);
harmless, because the item is either back (a restore compares first or says "was not moved") or its payload is still in `q`. `SeenItem { id, atMs }` (the request) and `RestoreLinks { needs, uses }` with `Link { from, to }` (the answer
of `restore_links`) are transient and never stored.
Statuses: ItemStatus InProgress, Removed, NotFound, Changed, Blocked, AccessDenied, Locked, Failed, Reverted; RestoreStatus Restored, Conflict,
Missing, Failed; OpStatus Running, AwaitingReview, Completed, CompletedWithWarnings, PendingReboot, PartiallyCompleted, Failed, Restored,
PartiallyRestored (`ops::overall_status`, a pure ordered rule list; InProgress counts as a problem). PendingReboot also covers an operation with the restart marker and a
`Locked` or `AccessDenied` item left; there is no per-item PendingReboot.
A mixed operation (some items restored, others still removed) is `PartiallyRestored` with the detail "some items were restored; the others are still removed" (`ops::SOME_RESTORED`, shown in Russian); the rule comes after the restart-marker
rule and before the apply rules. `PartiallyRestored` with "some items could not be restored" is unchanged and means that every item with a backup has an outcome. `ops::restore_done(op)` (every item with a backup has a `restore`
outcome, whatever it is) replaces the old "status is Restored or PartiallyRestored" test: it gates `close_and_retry` and `remind_after_reboot(on)` (docs/locked.md) and the GUI's locks strip and `loadLocks`. Downgrade: an older build lists
a mixed operation as `PartiallyRestored` with the English detail, and its "Восстановить всё" runs every item again (a restored path says "was not moved", or `Missing` if the user deleted it since).

Registry restore (`ops::restore_registry`, `registry::restore_value`) compares before it writes, so "restore all" is honest about what it did:
- A key that already equals its backup is `Restored` with no write; when the item's status is not `Removed` (apply ended `AccessDenied`, `Failed`...) the detail is
  "was not removed" (`ops::NOT_REMOVED`; the GUI shows "не удалялось"). Before this, a key that cannot be written without rights ended `Failed`.
- A key that exists with other or partial contents is merged (existing values are kept) and compared again: `Restored`, or `Conflict` "the key has other contents now".
- A value is written only into an existing key, and only when it is absent (`ValueRestore`: `Written`, `Equal`, `Differs`, `KeyGone`): an equal one is `Restored`, a
  different one is a `Conflict`, and a value whose key is gone (a Run key a later uninstall removed) is a `Conflict` "the key no longer exists; not recreated". The key is
  not recreated. HKU is refused first, then the key is opened read-only, and `KEY_SET_VALUE` is opened only to write.
- A handler shell whose file type is gone is a `Conflict` too (docs/handlers.md). A key whose parent is gone is still recreated with its parents (`registry::restore_node`;
  shortcut in `ops.rs`).

## Program icons
- `icon::source(app, env)`: the DisplayIcon file and index (`path[,index]`, negative = resource id) when it is a local existing file, else the uninstaller when it is an `.exe`
  outside the Windows folder (never msiexec, rundll32 or another system binary); otherwise None and the GUI keeps the letter tile. UNC values are skipped so the list never
  touches a network share. `inventory::icon_path` is not changed (scan, force and trace use it).
- `icon::extract(path, index)`: `SHDefExtractIconW` (64 px, loads the file as data, never runs it, no COM) then `GetIconInfo` + `GetDIBits` to BGRA, alpha from the AND mask
  for legacy icons without alpha, RGBA PNG through the `png` crate; every GDI handle is freed.
- GUI: `list_apps` remembers the apps by id (`IconSlot`), the new command `app_icon(id)` returns a PNG data URL (session cache by file and index); the JS queue fetches
  4 at a time in page order after each render, an error or None keeps the letter. The CSP was unchanged (`img-src 'self' data:` already allowed it). History rows keep the letter.
- Measured on the owner's machine, 2026-11-19 (`real_system_icons`, debug build, one thread): 282 programs (94 visible), 103 icons (75 visible), 179 letters, 89 distinct
  sources, 1.4 s. Every entry with a DisplayIcon got an icon. Discord (`Update.exe`) and rustup (`rustup.exe`) have no icon resources at all, so they keep the letter.

`InstalledApp.package` (`PackageInfo`, `msix:<family>` ids), `Launch.package_full_name` and the new `HiddenReason` values: docs/store-apps.md. All additive (`serde(default, skip_serializing_if)`), no schema bump; downgrade: an older build drops the two fields at its next save and lists an operation with a new hidden kind as `Broken`; do not open, rescan, restore or purge a package operation in an older build.

See docs/safety.md.

## Services and tasks
`Target::Service { name }` (id `service:<lower name>`) and `Target::Task { path }` (id `task:<lower path>`), `Ident::Service { node, running }` (the whole service key; `running` is display-only and ignored by `ops::same_ident`) and `Ident::Task { xml, actions, enabled }`, `Group::Services` (appended after Revert, never preselected), `BlockCode::Unsupported`, and `Env.tasks` (the sandbox's stand-in for the Task Scheduler; `None` on the real system). All additive: the schema stays 2, a manifest without a service or task is byte-identical, and an older build (0.2.0, hidden-apps, force, icons) lists an operation whose plan holds one as `Broken`. Do not rescan or restore such an operation in an older build. See docs/services.md.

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
`mentions.rs` (read only, transient report types in the module, nothing stored): after an uninstall the review walks HKCU, the user's classes, HKLM\SOFTWARE and two single machine keys on four threads for the program's folder spellings, drops what the plan or the reference records already offer and what a targeted section reads, and groups the rest (`program`, `installer`, `windows`, `other`). Roots come from `Env.mention_roots` (`RootKind`); links are never followed. `Operation.path_forms` (`PathForms { of, forms, cut }`, additive, `skip_serializing_if` none, no schema bump; older builds ignore and drop it) keeps the long/8.3 spellings of the folder recorded at `begin`. The GUI card is fed by `mentions_find`/`mentions_cancel` (a keyed single-flight slot in `src-tauri/src/mention_slot.rs`); `uni mentions <op>|--app <id> [--json|--csv]` prints the same report. See docs/mentions.md.

## Known shortcuts
The list is in docs/shortcuts.md.
