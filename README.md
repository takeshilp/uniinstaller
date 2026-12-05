# Uniinstaller

A safe Windows uninstaller. It runs a program's own uninstaller, waits for its whole process tree, then shows what is left behind
(files, shortcuts, autorun and registry entries, settings) with the evidence for each item. You review and tick what to remove.
Everything removed goes to a quarantine with a structured registry backup, so it can be restored from the history.

Included: native uninstall, conservative leftover review (files, shortcuts, registry, settings, Windows services and scheduled tasks),
install tracing, forced removal by path, hidden programs on request, program icons, and locked files (it shows which programs hold them
and, after your confirmation, closes those window programs through Restart Manager and retries; it can also remind you after a restart),
batch uninstall (one confirmation for several programs, their uninstallers one at a time, leftovers reviewed per program),
Store and MSIX apps (listed next to programs; removed by Windows with the app's data kept in the backup first, reinstall from the Store),
Windows Installer evidence, dangling file-type command shells (per user and machine-wide), restore of a whole operation or of single items,
deleting an operation's backup by hand or automatically after 90 days, and two report-only views: other users' leftovers and
"who references this file". The interface follows the Windows light or dark theme and accent, works fully from the keyboard and supports
contrast themes.
Not included yet: removing other users' leftovers, provisioned (all-users) Store packages; see `docs/roadmap.md`.

## Safety model
- Nothing is removed without your confirmation; the uninstaller itself is started only after a confirmation dialog.
- Hard blocks that can never be overridden: protected folders (Windows, Program Files roots, user profile folders, Documents and other
  user folders, OneDrive), registry keys outside fixed shapes, anything that belongs to another installed program, aliased paths
  (junctions, 8.3 names), anything that cannot be verified, files on another drive.
- Evidence scoring decides what is preselected. Files from the install folder and the "settings and data" group are never preselected.
- Every item is revalidated immediately before it is touched and journalled before it is changed; an interrupted run can be restored.
- Restore never overwrites existing files or values.

## Install
Download the installer (`Uniinstaller_<version>_x64-setup.exe`) from the Releases page of this repository. It installs per user and updates itself from GitHub Releases.

## Build from source
```bash
npm install
cargo test --workspace
npm run tauri dev       # debug builds refuse destructive operations outside the sandbox
npm run tauri build     # release build; needs the signing key in the environment, see docs/development.md
```
Details: `docs/development.md`, `docs/architecture.md`.

## Security notes
"Выдать права администратора" starts one elevated helper process (the same exe, `--helper`) that serves the window over a named pipe;
the window itself is never elevated. The helper changes the system only through its protected store (`%ProgramData%\uniinstaller\<your SID>`,
writable by administrators only) and takes only ids, never commands or paths. Operations made without administrator rights stay in your
profile and cannot be continued with rights. Uniinstaller itself is installed per user, so a program running under your account can still
replace it or elevate itself: the store and the helper protect against other users and against code that only writes data, not against that.
A per-machine signed install is planned.

## License

MIT, see [LICENSE](LICENSE).
