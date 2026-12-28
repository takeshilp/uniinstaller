# Uninstaller

Uninstaller runs a Windows program's own uninstaller, waits for its process tree, then shows the remaining files, shortcuts,
settings, registry entries, services and tasks. Review the selection before confirming cleanup. The native uninstaller's
own changes are outside Uninstaller's backup.

The app also supports install tracing, removal by path, sequential batch uninstall, locked-file retries and Store apps.
The Russian interface supports the keyboard and Windows light, dark and contrast themes.
The [0.16 development build](docs/review.md) adds a recovery summary, searchable reasons and a comparison after rescanning.
The [0.17 development build](docs/recovery.md) adds history filters, backup dates and a read-only check before restore.
The [0.18 development build](docs/performance.md) speeds up large lists and lets you cancel a preview with Escape.
The [0.19 development build](docs/volume-quarantine.md) keeps recoverable files on their original fixed NTFS drive.
The 0.20 development build compares [manual snapshots](docs/snapshots.md), stores [named program filters](docs/program-views.md)
and previews a [private diagnostic report](docs/diagnostics.md) before saving a local file.

In the [0.24.0 candidate](docs/candidate-scope.md), the application is named **Uninstaller**.
The public 0.15.0 release uses the original spelling, **Uniinstaller**. Keep the existing installation folder,
`uniinstaller.exe` and the data directories in place. See [Windows identity and upgrades](docs/windows-identity.md).
The candidate includes [queue recovery](docs/batch-recovery.md), an [on-demand Epic report](docs/epic-report.md)
and [update review](docs/update-offer.md) with [download progress](docs/update-progress-view.md).

## Safety model
- The program's uninstaller and the cleanup are separate decisions. [Unblocked leftovers](docs/safety.md) normally start
  selected, including weak matches, install files and user data. Check the names and paths. Distant trace-only matches and
  vendor values without a verified link start unchecked. A blocked Chocolatey record stays unchecked as a unit.
  An unreadable Store or Chocolatey inventory clears all defaults. The window disables actions without the required rights.
- Some blocks can be lifted individually with explicit confirmation. The core rechecks the plan, identity and live restrictions.
  A new block, a changed identity, a noncanonical path, a junction or an unsupported volume can still prevent cleanup.
  Uninstaller protects its own stores. [Other users' profiles](docs/profiles.md) are report-only.
- Same-volume files go to quarantine and still occupy disk space. Registry and system changes have structured backups.
  Restore from History while a [backup](docs/backups.md) remains available. The default retention is 90 days and is configurable.
  On a second drive, new 0.19 operations require safe local fixed NTFS storage. An unavailable drive stops the action.
  Keep the original drive and operation journal for recovery. Uninstalling Uninstaller leaves the backups in place.
  The public 0.15.0 build and existing [D2 operations](docs/no-copy.md) can still delete these files permanently after separate confirmation.
- [Current-user Store removal](docs/store-apps.md) and [changing provisioning for new users](docs/provisioned.md) are separate.
  Reversing a provisioning change depends on Windows retaining the necessary package files.

## Install
Choose the per-user installer or the portable ZIP from [Releases](https://github.com/takeshilp/uniinstaller/releases).
The installed app checks for updates. Update a [portable copy](docs/portable.md) manually. Its UI settings live beside the
executable in `portable-data`. Operation history, journals and backups stay on this PC and are shared with an installed copy
under the same account.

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
profile and cannot be continued with rights. Uninstaller itself is installed per user, so a program running under your account can still
replace it or elevate itself: the store and the helper protect against other users and against code that only writes data, not against that.
A per-machine signed install is planned.

## License

MIT, see [LICENSE](LICENSE). The adapted NSIS template includes the
[Tauri contributors' license](src-tauri/nsis/LICENSE-MIT).
