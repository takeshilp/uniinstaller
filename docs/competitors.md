# Competitor gap study (roadmap item 3, 2026-12-04)

What six well-known uninstallers do that Uniinstaller does not, and what becomes of each gap. Sources: vendor pages, release notes and
reviews read on 2026-12-04 (list at the end); no competitor was installed or run. Feature claims marked "(reviews)" come from third-party
reviews only.

Compared: Revo Uninstaller Pro 5.x, Bulk Crap Uninstaller (BCU) 6.x, Geek Uninstaller, IObit Uninstaller 14, HiBit Uninstaller 4.x,
Wise Program Uninstaller.

## Where we already match or lead
- **Own uninstaller, then leftovers with evidence.** All six do this. Ours scores every finding and shows why. It also covers more:
  MSI manifests, references, services and tasks, handler shells, other users' leftovers and "who references this file".
- **Install tracing.** Revo Pro has a real-time monitor and IObit has Install Monitor; ours is `trace::install` (docs/tracing.md).
- **Forced removal by path.** Revo, Geek, HiBit and Wise have it; ours is docs/force.md.
- **Batch uninstall.** BCU, Revo, IObit and HiBit have it; ours is docs/batch.md.
- **Backups.** Revo Pro has "multi-level backup". Ours backs up into quarantine plus the registry, with restore of the whole operation or
  single items (docs/restore.md) and retention.
- **Hidden and orphaned entries.** BCU shows them; ours has `SystemComponent` programs and `EntryState::Orphaned`.

## Gaps, in the order they enter the roadmap
Each gap is a row 3a… in docs/roadmap.md. "Who" names the competitors that have it.

| Row | Gap | Who | What it would take here |
|---|---|---|---|
| 3a | **Store and MSIX apps:** list them, uninstall them (per user and provisioned), and find their leftovers (`%LOCALAPPDATA%\Packages\<family>`, AppData folders the app wrote outside its container) | Revo, BCU, Geek, IObit, HiBit, Wise | `Windows.Management.Deployment.PackageManager` through the `windows` crate; a second program source in `inventory`. Framework and system packages are hidden and blocked like `SystemComponent`. Lab scenario with a sideloaded test MSIX. Built in row 3a (per user, keep data, reinstall); provisioned packages are row 3a2 |
| 3b | **Uninstall by window (Hunter mode):** drag a target onto a window, tray icon or shortcut, and the program that owns it opens | Revo, BCU | Window under the cursor → process → image path → `who` / anchor match to a listed program; the force path when nothing matches. Report only until the user confirms |
| 3c | **Startup manager:** Run and RunOnce keys, Startup folders, logon tasks and auto-start services in one list, with disable (reversible, the way Task Manager's `StartupApproved` does it) and a link to the owning program | Revo (Autorun manager), BCU, HiBit | Reads already exist in `sysobj`, `references` and the anchors. Disable writes `StartupApproved` values (HKCU; HKLM through the helper) and never deletes |
| 3d | **Browser extensions:** per browser and per profile (Chrome, Edge, Brave, Opera, Vivaldi, Firefox), remove them, and, more valuable, treat extensions a removed program force-installed (`Software\Google\Chrome\Extensions\<id>`, `ExtensionInstallForcelist`, Firefox `distribution`) as leftovers | Revo, IObit, HiBit | Profile `Preferences` / `extensions.json` read only; removal through the browser's own uninstall path or the registry keys the program wrote. Never edit a browser profile while the browser runs |
| 3e | **Quiet uninstall:** an opt-in unattended mode: `QuietUninstallString`, then known switches per installer type (NSIS `/S`, Inno `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`, MSI `/qn`, InstallShield response mode) | BCU | Installer-type detection exists for MSI and tracing; NSIS and Inno detection from the uninstaller's resources. Batch gains a real unattended queue (docs/batch.md shortcut 1) |
| 3f | **Launcher games:** Steam (`steam://uninstall/<id>` hands off to the running Steam and exits at once, so the process-tree wait ends too early), then Epic, GOG Galaxy, EA app, Ubisoft Connect, Battle.net | BCU (Steam) | Recognise hand-off uninstall strings, wait on the library's own state (Steam `appmanifest_<id>.acf` gone) instead of the process tree, then scan. Leftovers: `steamapps\common\<dir>`, shader cache, saves in Documents |
| 3g | **Explorer context menu:** "Удалить через Uniinstaller" on shortcuts, executables and folders | Wise, Revo (reviews) | `HKCU\Software\Classes\*\shell` (or a sparse-package `IExplorerCommand` for the Windows 11 top-level menu); opens the program's card or forced removal by path |
| 3h | **Restore point:** an optional system restore point before an uninstall, as a second safety net next to our own backup | Revo, IObit, HiBit (Restore manager) | `SRSetRestorePoint` from the elevated helper; respect the 24-hour creation limit and System Protection being off; never the only backup |
| 3i | **Package managers:** Scoop and Chocolatey apps listed (Scoop apps have no uninstall entry at all) and removed through their own manager; winget source and id shown, upgrades offered | BCU (Scoop, Chocolatey), IObit (software updater) | `~\scoop\apps`, `%ChocolateyInstall%\lib`; run `scoop uninstall` / `choco uninstall` as the program's uninstaller. winget through its COM API, read only first |
| 3j | **Leftovers with no program:** folders in Program Files, ProgramData and AppData that no listed program owns (programs removed long ago by other tools) | BCU ("Clean Program Files") | Done as a report only (docs/orphans.md): no removal, every row with its evidence and the reasons the other folders were left out, B (no reference at all) only a count until a held-out machine measures its false-positive rate. Removal would be a later hand-off to the forced removal |
| 3k | **Installed together (bundleware):** programs installed in the same session as the one being removed, offered as a group | IObit | Done on our trace journals only: the Uninstall keys one traced installer run created, never pre-ticked (docs/installed-with.md). The time rule (install dates within minutes) was measured on three machines and not taken |
| 3l | **Shared install logs:** export a traced install so a friend's Uniinstaller can use it as evidence for the same program | Revo (Logs database, on its servers) | A file, not a server. Imported logs are untrusted input: parsed defensively, matched to the program by name, publisher and version, and never evidence: a report card only (docs/shared-logs.md) |
| 3m | **Export the program list** (CSV, HTML) | Geek, BCU, Revo | Small; `uni list --json` already has the data |
| 3n | **Windows updates:** list installed updates and uninstall the ones Windows allows (`wusa /uninstall`, DISM for packages that support it) | HiBit, BCU (reviews) | Many cumulative updates cannot be removed; show that honestly. Elevated; lab only |
| 3o | **Windows optional features and capabilities:** turn them off and on | BCU | DISM API through the helper; fully reversible, so it needs no quarantine |
| 3p | **Portable mode:** run from a folder or USB stick with data next to the exe | Revo, BCU, HiBit | Data folder choice at start-up; the updater and the protected store need their own rules |
| 3q | **Continuous install monitor:** notice installs started outside Uniinstaller and offer to keep a snapshot | IObit, Revo Pro | A resident watcher (USN journal plus uninstall-key notifications) instead of a full trace; needs its own design for cost and privacy |
| 3r | **Uninstall from the command line** | BCU (console), Revo | Done 2026-12-12 (docs/cli.md): the CLI acts with the GUI's plan binding (token files, `apply_seen`, per-item restore); was read only by design. Rule (roadmap 13): no flag may select weak or look-alike rows wholesale, only rows chosen by number from the plan a token binds |

## Looked at and not taken (reason written, as the roadmap requires)
- **Installed together by install time** (IObit, row 3k): measured on three machines, read only. At a 2-minute window the third machine gave 2 right and 4
  wrong groups, and no gap separates them (wrong pairs at 15 s and 25 s, right ones at 4 s to 3 min): a user's own consecutive installs look like a bundle.
  Only the trace journal's evidence shipped; the tables are in docs/installed-with.md. Re-open with a signal other than time (the installer's parent
  process, from a trace or the install monitor, row 3q).
- **Registry cleaner** (HiBit, others): broad pattern clean-up removes keys nothing proves are dead. It adds false positives by design and
  Microsoft does not support it. Leftover keys of a removed program are already ours, with evidence.
- **Junk, browser-cache and Windows cleaners** (Revo, HiBit, IObit): not uninstalling. Usage traces of removed programs are already roadmap
  item 13.
- **File shredder** (Revo, IObit, HiBit): on SSDs, overwriting a file does not reach its old blocks (TRIM, wear levelling), so the promise
  would be false. It also conflicts with quarantine and restore.
- **Duplicate finder, disk analyzer, process manager, context-menu manager** (HiBit): separate utilities; a toolbox of them would crowd the
  interface the owner wants calm. The owner can bring any one back.
- **Ratings, "Software Health", popup blocking** (IObit, Wise): need a server or a resident process; little to do with removal.

Not checked: none of the six was run; Windows 10 behaviour of the competitors; prices.

## Sources
- Revo: https://windowsreport.com/revo-uninstaller-pro-review/ , https://helpdeskgeek.com/revo-uninstaller-review-free-vs-pro/ ,
  https://www.softpedia.com/progChangelog/Revo-Uninstaller-Pro-Changelog-147167.html
- BCU: https://www.bcuninstaller.com/ , https://www.techradar.com/pro/bulk-crap-uninstaller-review ,
  https://www.majorgeeks.com/files/details/bcuninstaller.html
- HiBit: https://sourceforge.net/app/hibit-uninstaller/ , https://thewindowsclub.com/hibit-uninstaller-windows-lets-uninstall-programs-apps ,
  https://www.softpedia.com/progChangelog/HiBit-Uninstaller-Changelog-258065.html
- IObit: https://www.iobit.com/en/pressroom-iobit-uninstaller-14--the-ultimate-software-removal-solution-to-release-more-disk-space-696.php ,
  https://www.iobit.com/product-manuals/iu-help , https://www.ghacks.net/2018/06/18/iobit-uninstaller-8-comes-with-bundleware-monitoring/
- Geek and Wise: vendor feature pages, not re-read on 2026-12-04 (from memory: Store apps, forced removal, HTML export; Wise's context
  menu entry). Check before building 3g or 3m.
