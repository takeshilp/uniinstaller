# Provisioned packages (roadmap 3a2)

Store packages that Windows installs for every new user ("provisioned for all users"): the read side, the "do not install for new users" operation (deprovision),
its undo (provision again), the helper requests, the GUI, the lab scenario and the shortcuts. Split out of `docs/store-apps.md`, which keeps the current-user removal.

## What it is
`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore` (readable without rights) lists the packages Windows installs at a new user's first sign-in:
`Applications\<full name>` (values `Path`, `Regions`; subkeys are dependency full names), `InboxApplications`, `Deprovisioned\<family>`, plus keys Uniinstaller does not read
(`Staged`, `DeferredRemoval`, `Config`). A bundle has a `_neutral_~_` full name and `AppxMetadata\AppxBundleManifest.xml`; its main package is a sibling folder of
another version. Measured on the owner's machine (2026-12-12, unelevated, read only): 45 entries (37 bundles, 42 Microsoft Corporation, 2 Microsoft Windows
`cw5n1h2txyewy`, 1 third party), 44 installed for the user with the exact provisioned full name, 1 provisioned only (`Microsoft.MicrosoftOfficeHub`), 9 in
`Deprovisioned`; reading all entries took 4.7 ms in PowerShell.

Why an operation: removing a package for the current user (`remove_package`) leaves it provisioned, so every new user still gets it. `DeprovisionPackageForAllUsersAsync(family)`
stops that and keeps the app and the data of every existing user. The files Windows staged stay while any user has the package and may be deleted when nobody has it
(at once, by its cleanup task or by servicing); then nothing can provision it again. That loss is the one irreversible risk of the feature and has its own gate.

## Read side (no rights)
- `msix/provisioned.rs`: `read(env)` parses the key set as untrusted text: `parse_full_name`, `valid_family`, a `Path` that is local, absolute, without `..` and either
  `AppxManifest.xml` in a folder named exactly the full name or `AppxMetadata\AppxBundleManifest.xml` under such a folder. Anything else is dropped and counted
  (`dropped`). Two provisioned versions of one family stay and block as `PROV_AMBIGUOUS`. Families compare case-insensitively everywhere.
- Display facts of a provisioned-only family: a bounded text scan (2 MB) of the manifest; for a bundle the `Type="application"` package whose architecture matches the OS
  (then x86, then neutral) gives the main full name and folder; `DisplayName`, `PublisherDisplayName`, `Logo`, framework and resource flags; `ms-resource:` names through
  `SHLoadIndirectString`, else the package name. See [display names for staged packages](#display-names-for-staged-packages).
- `inventory::list_apps` merges it (only when the package read succeeded): an installed family gets `PackageInfo.provisioned` (`ProvisionedInfo`: full name, manifest, the
  read-side block and warning codes); a family nobody here has becomes a hidden row `HiddenReason::ProvisionedOnly` with id `msix:<family>`; `find_app` falls back to it.
  `describe` of such a row has `launch_error: PROV_ONLY`; `begin` refuses it.
- Read-side blocks (no rights): publisher id `cw5n1h2txyewy` is `PKG_SYSTEM`, a family on `safety::PROVISION_KEEP` is `PROV_ESSENTIAL`. On the owner's machine: 8 blocked,
  37 deprovisionable. `safety::PROVISION_WARN` families (Snipping Tool, Terminal, Notepad, Photos, Xbox identity, HEVC extension) and packages laid down by a Win32 installer
  (`PROV_WARN_WIN32`) only add a line to the dialog (docs/safety.md).
- CLI: `uni provisioned [--json]` (state, family, full name, bundle, staged as readable, block, warning; then the `Deprovisioned` families); `uni list` shows `provisioned` in
  the msix column.
- Env: `Env.provisioned` is the real key (64-bit view) or, in the sandbox, `HKCU\Software\uniinstaller-tests\<tag>\AllUserStore` with the same subkeys. Stand-in values on an
  entry: `Users` (multi-sz) and `UsersUnknown` (who has it), `FailWith`, `Slow`, `RemovesFiles`, `ProvisionFails`; `Unsupported` on the root; staged copies in `StandInStaged\<full>`.
  `uni sandbox-seed` seeds a provisioned-only bundle, a provisioned installed package, an inbox entry, a Windows-publisher entry, a keep-list entry, a warn entry, a needed/needs
  pair, two versions of one family, three hostile entries (bad name, `..` path, a manifest in another folder) and a `Deprovisioned` family.

## The operation
`ops/provision.rs` (a child module of `ops`), API `ops::provision_facts`, `deprovision`, `provision_options`, `reprovision`, `reconcile_provision`, `reconcile_provision_all`.
- **Where it runs.** A provision operation is created only in the protected store (the helper or an elevated GUI) or in the sandbox: `store_rule` refuses with
  `helper::NEEDED` otherwise, before anything is created, and it is checked before the debug guard so tests reach it. The reason is the stored format below.
- **Stored format.** `PROVISION_SCHEMA = 4` (next after `MANAGER_SCHEMA = 3`), synthetic app id `provision:<family>`, `Operation.provision: Option<Provision>`. `ops::load`
  accepts schema <= 4 and refuses 5; an older build refuses 4 and lists the record as `Broken` in History, never saving over it. No SID and no account name is stored: only the
  count of users, `nobody` and `unknown`; the names live in the transient `ProvisionFacts.users` of the reply.
- **Generic flows refuse it.** `ops::load_generic` (every flow that is not provision code: native run, scan, apply, restore, restore items, purge, lock holders, close and retry,
  reboot note, restore point, package reinstall and reconcile) answers `PROV_OP`. The test `generic_flows_refuse_provision_ops` also scans the source for every `pub fn
  ...(env: &Env, op_id` and fails when a new one is not on its list.
- **Deprovision**, in order, a refusal creating nothing: live entry (`PROV_NOT_PROVISIONED`), one version (`PROV_AMBIGUOUS`), Windows' interfaces (`PROV_UNSUPPORTED`), the
  `FindProvisionedPackages` cross-check by family (`PROV_UNSURE`), the full name the user saw (`PKG_CHANGED`), blocks (`PKG_SYSTEM`, `PKG_FRAMEWORK`, `PROV_ESSENTIAL`,
  `PROV_NEEDED:<name>` for a dependency of another provisioned entry, `PKG_OWNED`, `PKG_SERVICING`), a hidden kind other than provisioned-only needs `hidden_ok`, then
  `provision.lock` and a re-read, then the loss gate, then the intent is saved (`Running`), Windows is called, the live state is read back, the status is set.
- **The loss gate, by family.** With rights, `FindPackagesByPackageFamilyName` for all users and `FindUsers` per returned full name. Nobody has it, or the answer is empty or
  failed (unknown, never "someone has it"): `loss_ok` is needed or the answer is `PROV_LOSS_UNCONFIRMED`. The GUI sends `lossOk` only from its own checkbox.
- **Statuses** (`status`, pure, before the generic rules): deprovision outcome 0 and not provisioned afterwards `Completed`; non-zero but not provisioned
  `CompletedWithWarnings`; still provisioned `Failed` (Windows' text, or `PROV_NOT_RUN`); no outcome or timed out `Running` (`PROV_UNKNOWN`); undone and provisioned `Restored`;
  an undo that Windows refused keeps `Completed` with `PROV_REPROVISION_FAILED: <Windows text>`.
- **Undo** (`reprovision`): an already provisioned family is never passed to Provision (it would be a clean re-provision that re-offers the app); the full name actually
  provisioned is recorded and shown when it differs (a Store update changes the folder). It may make Windows install the app again for users who removed it, at their next sign-in
  (owner question 7: allowed, and the undo dialog says so).
- **Reconcile.** `PROV_FLOOR = PROV_TIMEOUT = 15 min`. An intent without an outcome that is no longer provisioned becomes `Completed` (interrupted); still provisioned, not in
  flight, not servicing and past the floor `Failed` with `PROV_NOT_RUN`, which is not final: a later reconcile that finds the family gone turns it into `Completed`, `late`, `PROV_LATE`
  ("Windows did it later; the record cannot prove that we did"). The start-up sweep (`packages_reconcile`) includes the protected store's provision operations.
- **Lock.** `provision.lock` in each store's data folder is held by deprovision, undo and `package::remove_locked` (`PROV_BUSY` after 2 s), so a current-user removal and a
  deprovision never overlap inside Uniinstaller's processes of one store.

## Helper and GUI route
- Additive requests (`PROTO` stays 1, `deny_unknown_fields`): `ProvisionInfo { appId }` -> `Reply::Provision { facts }`, `Deprovision { appId, fullName, hiddenOk, lossOk }`,
  `Reprovision { opId }`; `Reconcile` dispatches by operation kind. `appId` is 1 to 512 characters with the `msix:` prefix; the helper recomputes every block and binds to the full name.
  Threat model: docs/elevation.md.
- Tauri commands `provision_info`, `deprovision`, `reprovision`, `provision_reconcile`, `provision_options`. The pure `prov_route(local, helper_connected)` gives Local (an
  elevated window or the sandbox), Helper, or Needed (`helper::NEEDED`); table test `provision_route_table`.

## GUI (docs/redesign.md styles; strings in `ui/strings.js`)
- List: pill "ДЛЯ ВСЕХ" on an installed provisioned package; the hidden row of a package nobody here has shows "НЕ УСТАНОВЛЕНО У ВАС" (hidden rows appear with "Показать скрытые").
- Card: "Источник: Microsoft Store · ставится новым пользователям", an info strip and the button "Не ставить новым пользователям…" (hidden and replaced by the reason when the read
  side blocks it); a provisioned-only card has no preview and no remove button. "Сведения" adds the provisioned full name and manifest.
- Dialog "Не ставить «…» новым пользователям?": full name, "Новые пользователи этого компьютера не получат приложение.", "У вас и у других пользователей оно останется." (with
  rights "Установлено у: …"), the loss sentence in a warning strip, "Вернуть можно в «Истории», пока Windows хранит файлы.", the warning line of a `PROVISION_WARN` family, the block.
  Without rights: a strip with "Выдать права администратора" (the facts are read again after the grant) and the go button off. Nobody or unknown: the warning "Приложение сейчас не установлено
  ни у кого (или это нельзя проверить)…" and the box "Понимаю: вернуть может быть нельзя", which the go button needs. Focus starts on "Отмена".
- Outcome (one screen for the result and for History): "Новые пользователи не получат «…»" with "Снова ставить новым пользователям" (hidden on a helper-verified `No`:
  "Windows удалила файлы приложения: вернуть его для новых пользователей нельзя."), failure with Windows' text, unknown with "Проверить снова", the late note, the undo dialog with
  "Windows может снова установить приложение тем, кто его удалил, при их следующем входе.", and "Windows поставила другую версию пакета: …" after an undo.
- After a current-user removal of a package that is still provisioned the result screen gets a strip "Windows по-прежнему ставит это приложение новым пользователям." with the same
  dialog (facts read fresh, so the loss block applies); a package that was deprovisioned earlier gets one more line in its removal dialog.
- History: pill "НОВЫМ ПОЛЬЗОВАТЕЛЯМ", no item count; opening it reads `provision_options` once.
- Harness: shots `provcard provonly provblocked provwarn provconfirm provconfirmloss provconfirmunknown provrights provrunning provresult provfailed provunknown provlate provundo
  provundounknown provnotstored provhistory pkgremovedprov pkgremovedeprov`, self-tests `provkeyssb` (card flow: focus, trap, Escape, loss gating, no rights, `lossOk` sent, undo
  dialog) and `pkgprovkeyssb` (the post-removal strip flow); docs/ui-mocks.md.

## Lab (rule 41)
See `docs/lab-scenarios-managers.md`, scenario `msix-provisioned`: the lab's bundle and plain twin are provisioned with DISM; the checks and the measured run are there.
Measured in Windows Sandbox: when no user has the package Windows deletes its staged files at once after a deprovision, so the undo is refused with the "no longer stores" text (`reprovision` needs the files); the loss gate is the only protection. The name of an unregistered bundle can now be read from its main resource index when available.

## Display names for staged packages

The [SHLoadIndirectString documentation](https://learn.microsoft.com/en-us/windows/win32/api/shlwapi/nf-shlwapi-shloadindirectstring)
requires a current-user registration for the package-name form. The file form can read a staged package's own string.
`msix/provisioned/resource.rs` tries the registered form first. For a short key such as `ms-resource:AppName` the
fallback supplies the main package's resource map and the `resources` subtree. A qualified reference must identify
the same package. The key cannot supply a path. Unreadable or unsupported resources keep the package name.
The stand-in sandbox never resolves a real resource.

The file path is derived from the machine Program Files known folder and the validated main package identity.
It must match the manifest directory. The store and package directories cannot be reparse points. The fixed
`resources.pri` must be a nonempty local NTFS file up to 32 MiB with one link. Its handle must resolve to the
expected path. Read sharing allows Windows to read the index while the handle prevents writing and renaming.
The display string never determines the family, package identity, protection or undo decision.

On 2026-12-17, a test index made with the Windows SDK returned a Russian string with the fully qualified file
reference. An unregistered package name and the bare key against that file both failed. In Windows Sandbox
`20261217-123552` the unregistered bundle showed `Lab Prov App`. The earlier run `20261217-122246` showed
`UniinstallerLab.ProvApp`. The twin was unchanged.

### Checking the Windows publisher block

`cargo test -p uni-core --locked --test real_system real_system_provisioned_windows_block -- --ignored --nocapture --exact`
checks the list and the card's read-only facts with `rights=false`. Run it on a machine with a provisioned Windows
publisher family. The check requires a positive example and prints only counts. On 2026-12-17 it found 45 provisioned
entries and verified `PKG_SYSTEM` on both matching families. The Windows Sandbox image had no such family,
so rule 41 still reports `RISK` there. No real-system deprovision request was made.

## Owner's measuring script
`docs/measure/provisioned.ps1` (read only, run elevated by the owner when convenient): prints `FindProvisionedPackages` full names beside the `Applications` key names,
`FindPackagesByPackageFamilyName` (all users) and `FindUsers` for the Office Hub bundle and one installed bundle, `IsBundle` and `SignatureKind`, the build number and the state
of the `Pre-staged app cleanup` task. It writes nothing. The product codes the rules by family, which hold whichever name form Windows returns, so nothing waits for it; its results
settle the shortcut on holders.

## Owner decisions applied (defaults of the plan)
1. Microsoft apps other than the keep list may be deprovisioned, with the warning lines. 2. Provisioned-only rows are hidden. 3. No single "remove for me and for new users" step;
the removal result offers the dialog. 4. No multi-select (follow-up item). 5. Families deprovisioned by something else are only reported. 6. A package nobody has needs the box.
7. The undo is allowed, with its dialog line. 8. Snipping Tool warns, is not blocked. 9. The lab bundle settles names; the owner's script is optional.

## Known limits
Each has a `// shortcut:` comment and a line in `docs/shortcuts-system.md`, group "Provisioned packages" (new users getting the app at first sign-in and `Deprovisioned` stopping a feature
update are Microsoft's documentation, not lab-proven).
