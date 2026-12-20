# Known shortcuts: the lab

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This file lists the ones of the Windows Sandbox lab and its
analyzer (and the WOW64 test plumbing); the index and the other areas are in `docs/shortcuts.md`. Moved here unchanged from docs/shortcuts.md on 2026-12-13 (that file was over 30 KB).

- WOW64 redirection (tests): only plumbing is tested because HKCU is not redirected. The lab's `msi-bare-x86` covers HKLM 32-bit removal and restore.
- Lab, UAC (`lab/`): the guest is a single elevated administrator with UAC off. `nsis-machine-svc` probes the protected store from an in-process medium-integrity, non-administrator token (rule 20) and restores through the helper from the same kind of client (rule 21); UAC prompts, consent, real split tokens, a real standard-user account, other accounts and other profiles are still not tested.
- Lab, installers: no Inno Setup app (ISCC is not installed); add `lab/apps/app.iss` when it is available without elevation. NSIS uninstallers are silent by design, add a wizard-clicking scenario if real wizard uninstallers misbehave.
- Lab, clicker (`lab/guest/clicker.ps1`): only IDYES (6) and the MSI confirmation Yes (3001) in msiexec `#32770` dialogs; add other ids or processes when a scenario needs them.
- Lab, inventory (`lab/guest/inventory.ps1`): scoped roots (plus `LocalLow`), depth-1 names for Classes and Services plus the full keys `.labsvc` and `LabSvcTool.File` and the full keys of third-party services (image under {PF}/{PF86}/{PD}, no `Windows*`/`Microsoft*` folder), tasks outside `\Microsoft` through the Task Scheduler API (XML hashed; the task files are not listed), size+mtime fingerprints; widen the roots or hash contents when a product change touches new places. `analyze.ps1` folds the 32-bit view of `...\CurrentVersion\App Paths` onto the 64-bit one because Windows mirrors it.
- Lab, metrics: recall and precision are reported, not gated; set thresholds after at least 3 stable full runs and recalibrate the `safety.rs` weights from that data.
- Lab, crash point (`uni-lab`): the kill is only "after the first quarantined path"; add a registry-phase kill if resume bugs show up there.
- Lab, cost: one fresh sandbox per scenario (about 30 s of boot each) and a full `_in` copy per run (delete old runs by hand with `cmd /c rmdir /s /q`); batch scenarios if full runs get too slow.
- Lab, payload: an inert `whoami.exe` copy that never runs, so there is no "app running during uninstall" case; the locked-file scenario `nsis-user` uses a window program (`lab/apps/lockholder.cs`) as the holder, a long-running payload is still not used.
- Lab, coverage: reboot, MSIX, drivers and update-over-previous are not exercised; two local accounts (one signed in, one signed out) are, in `other-users` only; add them with their stage-2/3 features.
- Lab, detection: sandbox detection uses `wsb list` plus the `WindowsSandbox`, `WindowsSandboxClient` and `WindowsSandboxRemoteSession` processes; switch to `wsb start`/`connect` with known ids if it proves unreliable.
- Lab, build: WiX 5 comes from nuget.org on the first build; vendor a pinned copy if the lab must build offline.
- Lab, manager downloads (`lab/build.ps1`, one `// shortcut:`): Scoop's release zip and the Chocolatey nupkg are pinned by URL and SHA-256 as of the 2026-12-12 downloads; when a URL disappears or a scenario moves to a newer release, update the URL and hash pair together and rerun managers-probe.
- The published package check uses the accessible name of the Russian Settings button as evidence of rendering. Update the probe if that control or its name changes.
- Guest WebView2 discovery only handles a missing machine version with a newer x64 browser and engine under the standard folder. A different layout must pass ordinary loader detection. Add a measured layout if a later image needs it.
- `lab/test-mention-rules.ps1` covers the tick predicate and rule 49. `lab/test-msi-tables.ps1` covers rules 50 and 51. `lab/test-rescan-trees.ps1` covers rule 52. `lab/test-window-launch.ps1` covers rules 32, 45 and 53 and checks the published package inputs. Other analyzer rules still use scenario verdicts. Add synthetic runs if those rules change often.
- Registry mentions use the real guest views for reporting and a seeded HKCU tree for changes. Add real guest round trips after the system review decision in `docs/mentions.md`.
- `lab/msi-tables.ps1` recognises the directories and literal machine registry values of `labmsi.wxs` only. Add other component types, transforms or patches in isolated scenarios when a real missed target needs them.

- The [secondary volume test](lab-volumes.md) recognizes the current English NSIS controls and button ID.
  Add explicit caption and ID fixtures when shipping another installer language or changing the NSIS pages.
