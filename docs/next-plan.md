# Next plan (after release 0.4.1, written 2026-12-05)

> **Historical plan.** For the baseline at 0.15.0, open work and proposed milestones, see
> [the current proposal](plan-after-0.15.md) and [validation plan](plan-validation.md).
> Follow the [recorded decisions](roadmap.md) and current project instructions where older sketches differ.

The detailed plan for the open rows of docs/roadmap.md, grouped into releases. It is written so a later session can start any item
without this conversation: what to build, the design decisions already known, risks (the dev cycle's critic keys), tests, lab, docs and
the owner's decisions it needs. The roadmap stays the list of record; this file is the how. When an item is done, mark its roadmap row and
delete its section here. Releases 0.5 to 0.7 (all built) are in `docs/next-plan-built.md`.

Rules that apply to every item:
- **Workflow.** The `dev` cycle (planner → critic for dataLoss, irreversible, security, storedFormat → coder), one branch `claude/<item>`
  per item, commit per slice.
- **Lab.** Only the scenarios the item needs (docs/lab.md); a full lab run before each release.
- **UI.** Strings Russian in `ui/strings.js`. The private-use glyphs in `app.js` and `strings.js` are never retyped.
- **Shortcuts.** Every known limit is a `// shortcut:` with a line in docs/shortcuts.md.
- **Docs size.** A doc past ~30 KB is split before it grows.

## Budget notes (weekly limits are tight)
Rough cost per item in agent work, measured on 2026-12-04/05:
- **Small** (one or two files, no stored format): done directly without agents, under 5% of a week.
- **Medium** (4 to 6 slices, one lab scenario): planner, critic and coder, about 10 to 15%. Per-item restore was one.
- **Large** (9 or more slices, new module, new lab scenario): 20 to 30%, often across a rate-limit pause. Store apps was one.
- **Ways to save:**
  - one critic round only;
  - planner and critic on Opus, coder on Sonnet;
  - no harness screenshots beyond dark, light, hc and narrow;
  - run the lab once at the end of an item, not per slice;
  - resume a stopped agent with SendMessage instead of starting a new one.

Sizes below use S, M, L in that sense.

## Before 0.5: owner checks and housekeeping (do first, all small)
1. **Owner's manual checks of 0.4.1** (only the owner can do them; an agent must not elevate on this machine):
   - **Rights.** "Выдать права администратора" through a real UAC prompt: the helper starts, the title pill appears,
     `C:\ProgramData\uniinstaller\<SID>` exists with the admin-only DACL (docs/elevation.md checklist).
   - **OneDrive.** The OneDrive operation's strip and the rights hint on HKLM shell rows.
   - **GUI walk-through** of the new interface on the real window:
     - Mica, the light system theme, "transparency effects" off;
     - a Store app's card (read only: never remove a real package to test);
     - keyboard only, with Narrator once.
   - **Windows 10.** If a friend has it: start, list, theme fallback without Mica.
   - Write the results into docs/manual-checks.md.
2. **Release workflow:**
   - **Release notes.** `releaseBody` is "See the commit history" and `latest.json` carries the same English text. Take the body from a
     file in the repo (`.github/release-notes.md`, Russian, updated per release) so the GitHub page and the updater get the same notes.
     Check whether the updater banner shows `notes`; if it does, keep them short.
   - **Pre-tag check.** `.github/workflows/ci.yml` already runs `cargo test --workspace --locked` on every push. 0.4.0 failed only
     because `main` and the tag were pushed together. The release step becomes: push `main`, wait for `ci` to pass
     (`gh run watch`), then push the tag. Write that into the Release section of docs/development.md.
   - **The dangling `v0.4.0` tag** has no release. Deleted on GitHub at the owner's request.
3. **Docs debt.** Split before anything else is added:
   - `docs/development.md` (39 KB): setup and commands / sandbox and lab / screenshots and harness / release and keys / manual checks.
   - `docs/bugs.md` (29 KB): by area, like `bugs-operations.md`. Done 2026-12-07: operations, scan, lab, ui; `bugs.md` is the index.
   - Near the limit: `docs/elevation.md` (29 KB) and `docs/shortcuts.md` (29 KB). Split on 2026-12-13: `docs/helper.md`, `docs/safety.md` into `docs/hidden-programs.md` and `docs/no-copy.md`, the shortcut lists into `docs/shortcuts-*.md`.
   - Update the CLAUDE.md index.
4. **Keep the UI harness in the repo.** `mock.js`, `shoot.py`, `sets.sh`, `sheet.py` and the self-tests live only in a session scratchpad
   and will be lost. Move them to `tools/ui-harness/` (dev only, never shipped), with a short README in docs/ui.md. Without this
   every UI item must rebuild the harness. **S, but important.** Done 2026-12-07: `tools/ui-harness/`, docs/ui.md "UI harness".

## Registry recall gaps (measured 2026-12-07 on the owner's machine, read only)
The owner reported "0 registry findings" after every real uninstall.
- **Why so few findings.**
  - All of the owner's operations (Termius, Antigravity, Delegator, OneDrive, Music Transfer, Claude) were made by 0.3.0, which had no references
    and no handler shells (their plans have no `references` field).
  - The scan never walks the whole registry. It checks fixed places:
    - Run values and App Paths into the install folder;
    - the program's own uninstall key, usually removed by the uninstaller itself;
    - `Software\<Publisher>\<Name>` and `Software\<Name>` by exact name. These show in "Настройки и данные", not "Записи реестра";
    - since 0.4 also handler shells into the folder, services and tasks.
- **What was left on the machine** after those uninstalls (`reg query /f`, then `uni refs`):
  - `HKCU\Software\Classes\termius`, `\antigravity` (URL protocols) and `\ssh` (taken over by Termius), all with `shell\open\command`
    pointing at the removed exe. 0.4.1 offers their `shell` keys (handlers rule, `uni refs` sees them). It leaves the protocol key itself
    (`URL:termius`, `URL Protocol`), so Windows still lists a protocol with no handler.
  - Two firewall rules for `termius.exe`: report only (roadmap row 8).
  - Usage traces: `MuiCache`, `UFH\SHC`, `Start\TileProperties\W~<path>`, CloudStore tile entries,
    `AppCompatFlags\Compatibility Assistant\Store`. Roadmap row 13, opt-in.
  - `HKCU\Software\Microsoft\OneDrive` and `HKLM\SOFTWARE\Microsoft\OneDrive`: never offered, because `Microsoft` is a reserved vendor key
    (`RESERVED_SOFTWARE`).
- **Status (branch `claude/registry-recall`).**
  1. Protocol key and file-type keys: built (docs/protocols.md). 2. Microsoft products: built as an allow list (docs/safety.md). 4. Usage traces
     and the shortcut paths recorded at `begin`: built (docs/usage-traces.md). The rescan of a finished operation (docs/restore.md) is built; open
     question Q1 is resolved by it.
  3. Firewall rules (roadmap row 8): built (docs/firewall.md): sandbox path tested; the real path passed the lab (run 20261209-012122) and is on
     (`ENABLED = true`, 2026-12-09).
- **Deferred: the AUMID places (now row 13a, release 0.8).** Termius and Antigravity left usage traces only by AUMID or by a known-folder `.lnk` name, never by exe path:
  `Start\TileProperties` (`W~<path>` keys), `FeatureUsage` values, AUMID-named UserAssist values and Electron's runtime AUMID (`electron.app.*`). They need
  a way to tie an AUMID to the program (the shortcut's AppUserModelID read at `begin`, the same read as `Operation.links`) before they can be offered.
- **Lab.** Done 2026-12-07 as the scenario `registry-trail` (docs/lab.md): 0.4.1 removes the three `shell` keys, leaves the protocol,
  extension and file-type keys and the usage traces (run 20261207-164338, PASS). Its `gap` list turns into `owned` as items 1 and 4 land.

## Release 0.8: security and evidence depth
- **6 / 5c Authenticode (M). Built 2026-12-12** (branch `claude/authenticode`, docs/signatures.md).
  - A Low-integrity worker in a job with creation-time mitigations verifies the file handle the parent opened under the worker's own token; no network, no revocation.
  - Shown as a row in "Кто ссылается на файл" and as pills and a signer line on the Startup tab; the cache is per window, keyed by file id, size and times.
  - Cut: the window picker's signer, restricting SIDs (the catalog service answers 1062 under them), the SHA-1 catalog fallback (0 extra hits in System32).
  - Lab `sig-offline` (rule 37): PASS with one known gap on 2026-12-12 (the download of a missing Microsoft root not demonstrated); `SIG_OFFLINE_BUILD` is set.
- **6b AppContainer signature worker (M). Built 2026-12-12** (branch `claude/appcontainer-sig`, docs/signatures.md).
  - The worker is a lowbox on top of the Low token, with no capability: it cannot read the user's files or open a TCP connection (lab `sig-container`, rule 38, run 20261212-131032 RISK: six unrelated guest keys and an unproven UNC control); DNS queries through the resolver stay possible and said so.
  - A per-user profile `Uniinstaller.SigWorker` is required (a derived-only SID cannot start a process: 0x80070002); the owner's Q1 default was taken: removed by the NSIS pre-uninstall hook (`--remove-sig-container`, not on an update), left by a portable copy. All workers of a user share the container.
  - Fallback to the Low worker only for a first start that fails, never after a container start and never on a pid mismatch; `Signer.isolated` says which; the user's `Disallowed` store is applied by the parent from the worker's chain thumbprints.
  - Left: first CI run as a measurement; the FAT, 1.1.1.1 and LPAC probes of the plan were cut.
- **7 Stage 4: Inno uninstall logs (M).**
  - Our own parser for `unins000.dat` records: a bounded reader, a fuzz-style hostile-input test set, no allocation from file lengths
    without limits.
  - The logged files, folders and registry entries become evidence (weight like MSI key paths).
  - The research said the gain was small; with the no-compromise rule it comes back, and its weight stays the measured one.
  - **Lab:** an Inno scenario.
  - **Status 2026-12-12:** built on `claude/inno-logs` (docs/inno.md), registry records left out (follow-up: `browser.rs` shape for `HKCU\Software\Mozilla\NativeMessagingHosts\<name>`; name variants without spaces, `NoHesi` for "No Hesi"); lab `inno-keep`, `inno-user` and `batch-quiet` PASS 2026-12-12.
- **R Redesign (L; owner, 2026-12-12).** Status: built on `claude/redesign` (docs/ui.md "Redesign (roadmap row R)"); the owner's real-window checks are open (docs/manual-checks.md). The owner's specification is docs/redesign.md. Done right after 6/5c and 7, before the rest of 0.8,
  so every later item is built in the new interface.
  - Layout: a 240 px sidebar (sections, "Инструменты", "Настройки"), the program list and the detail panel side by side at 1180x800;
    a focused detail view with "Назад" at the 900x620 minimum.
  - Three themes ("Светлая" default, "Тёмная", "Прозрачная" with a 10-65% background transparency) from a title-bar "Оформление" popover,
    saved in the app's own preferences; the colour table, type scale and spacing grid of the spec.
  - Behaviour does not change: uninstall, backup, access and recovery rules, evidence defaults and the confirmation flows stay as they are.
  - Risks: the transparent theme needs a real Windows backdrop (Mica/acrylic) with a gradient fallback and measured contrast at both limits;
    every screen and the UI harness are touched (largeChange). Its own plan, critic and harness shots at 100-200% scaling.
- **8 Firewall rules removable (M).**
  - Status 2026-12-12: built (docs/firewall.md). The removal is WMI by id in the helper, not `INetFwPolicy2` (it has no rule id); the full rule is the backup text.
    Added now: local port lists and ranges (Zoom), delete-on-mismatch at restore, Group Policy and MDM rules reported and never offered. The `PORT_LISTS` gate is on since lab run 20261212-073909.
  - **Lab:** `nsis-machine-svc` removes and restores six rules of the program and keeps the control rule.
- **9 / 2b RedirectionGuard (S to M).**
  - `ProcessRedirectionTrustPolicy` in the helper and `uni-lab`, with the conditions in docs/research.md section 7.
  - **Risks:** security; it must not break the helper's own file moves (lab `crash-resume` and `force-portable`).
  - Status 2026-12-12: built on branch `claude/redirection-guard-2` (docs/redirection-guard.md): the helper and the guarded `uni-lab` commands turn it on, `Look` replaces the existence checks, the elevated-holder refusal in `rm::block` is fixed, lab rule 39.

- **13a Usage traces by AUMID (M; owner, 2026-12-09).** Closes the "Deferred: the AUMID places" gap above.
  - At `begin`, read each shortcut's `PKEY_AppUserModel_ID` (same read as `Operation.links`), store the AUMIDs (additive field, no schema bump).
  - Offer by exact AUMID: `Start\TileProperties` `W~<path>` keys, `FeatureUsage` values, AUMID-named UserAssist values, `electron.app.<Name>`.
  - Unchecked, Traces group, same rules as docs/usage-traces.md (exact match only, never a Microsoft or shared AUMID).
  - Lab: extend `registry-trail` (it already leaves these traces) and turn its gaps into `owned`.
  - Status 2026-12-12: built on branch `claude/aumid-traces` (docs/usage-traces.md "By AUMID"): the IDs of Start Menu, desktop and pinned links are recorded at `begin` (the folder from `own_folder_raw`), the Start tile, FeatureUsage, UserAssist, notification and `AppUserModelId` traces are offered by recorded ID, and the tile and notification path trees by folder; Electron's ID is derived from the exe stem; reserved, shared and still-installed IDs are blocked; lab `registry-trail` (rule 40).
- **13b Registry mentions, system report and seeded review.**
  - The [stage list and next steps](mentions-next.md) cover S0 through S7. The system keeps its read-only card.
    Integrated registry rows, PATH edits, backups and restoration are available in the seeded sandbox.
  - The system review can save its current report as CSV. Use [the capture guide](mentions-next.md#capture-a-trial),
    `prepare --blind` for an independent worksheet and `status` to find pending labels and F/L/U cases.
  - Next, collect owner-labelled phase 2 reports on two or more machines. Fix and test false matches before the frozen
    held-out run. Follow [the measuring protocol](mentions.md#measuring-protocol-before-any-removal-owner).
  - Obtain a decision on the exact shapes and selection policy before enabling any new system removal.
    Run the full lab before release. Seven affected scenarios passed on 2026-12-17.

## Release 0.9: all users
- **3a2 Provisioned packages (L).** Coded on `claude/provisioned` (docs/provisioned.md); the text below is the original plan. As the roadmap row says:
  - deprovisioning through the helper as its own operation kind;
  - `provisionedOnly` hidden kind;
  - the `AppxAllUserStore` read (measure readability without rights first);
  - re-provisioning while Windows keeps the package.
  - Older builds must not show the new kind as an ordinary operation: a new `SCHEMA` or a marker they refuse. The critic flagged this.
- **10 A2: signed-out users' hives: rejected by the owner (2026-12-12).** Built and shelved on `claude/offline-hives` (fbead71, never merged):
  `offreg.dll` in the 6b container worker on an admin-only copy. A host test showed that our share-read hold on the hive file is not broken by an
  open that conflicts with it (sharing violation at once), so a sign-in during the copy can get a temporary profile; the owner chose to drop the
  feature (docs/profiles.md "A2: abandoned", docs/bugs-scan.md). Only a VSS-based read could bring it back.
- **11 Profiles B: removing other users' leftovers: rejected by the owner (2026-12-12):** "not a priority; keep only showing the information about
  other accounts' leftover files". The report-only other-users card stays as it is.

## Release 1.0: polish and the rest
- **12 Speed (M).** Built 2026-12-12 on branch `claude/speed-12` (docs/research-results.md section 12 has the numbers and what was left):
  - Done: the scheduled-tasks read on 4 workers and started before the other programs are read (`scan::prefetch`); `anchors_of` on threads; the Windows Installer registrations on 8 threads; `batch::prepare` reads the list once (the only request that handles many programs: no batch preview exists, so no multi-scan snapshot was built); the registry search on 8 threads.
  - 2026-12-17. [Package ownership and shortcut capture](research-results.md#fresh-package-and-shortcut-reads)
    use a shared worker queue, skip presentation fields during ownership checks and read links once at `begin`.
    [Parallel COM reads](references.md#parallel-class-views) reached both warm targets in two runs.
    [Registry and Store reads](store-apps.md#parallel-program-list) overlap. Two runs matched in all 44 list comparisons.
    Recheck on other machines and follow the cold-cache protocol (row 15) before 1.0.
- **13 Rejected ideas re-evaluated (M each, report only first):** done 2026-12-12 on `claude/reeval-13`, measured in docs/research-results.md section 13.
  - **Everything SDK.** Keep rejected: its measured value is the two features built below; the rest is another volume or user folders. Revisit with per-volume quarantine.
  - **Usage traces.** Done except BAM (the window cannot read it; docs/usage-traces.md). BAM stays rejected.
  - **`winapp2.ini` rules.** Licence is CC BY-SA 4.0; keep rejected (one program's folder per 135). Revisit the 49 `Detect=<Uninstall key>` entries if users report named misses.
  - **Fuzzy name matching.** Built as the four deterministic look-alike rules, report only, plus `uni lookalikes` (docs/lookalike-names.md). **Gate for removal:** the owner runs
    `uni lookalikes --csv` on two other machines and labels the rows; per rule at least 20 labelled rows over three machines, at least 90% true, no `data` row outside `userData`;
    then a new plan with its own critic (data loss, stored format). Edit-distance and free-prefix matching stay rejected.
    Status 2026-12-13: removal built (S2b); re-measured on M2 and M3 with 0.9.1: no offered row of another program. The owner chose to warn on every `LocalLow` row and turn
    `OFFER` on: done for 0.11 (docs/lookalike-names.md).
  - **`jwalk`.** Keep rejected (15-25 ms per preview at most).
  - **"Your files" for every program** (new, from the Everything measurement): the Documents places by name for every program, report only (docs/launchers.md).
- **14 Known shortcuts (ongoing).** Triage docs/shortcuts.md by user impact; each upgrade is an S or M item. Do the ones that block other
  items first (for example the package bundle and dependency shortcuts before 3a2). U0 to U4 are done (0.10.0). U5 (empty folder trees on another drive, deleted without a
  backup and recreated on restore) was **rejected by the owner** (2026-12-13). [D2](no-copy.md) separately allows
  confirmed permanent deletion on another local NTFS volume. Other volume types keep `OtherVolume`.
  Cross-volume restore would need per-volume quarantine (3f-7).
  - 2026-12-17. Registry report export is available in the window. Leaving the review retires even a search waiting to start.
    [Exact Run commands for absent MSI key files](msi.md#missing-msi-startup-target) can be shown without an install folder.
- **15 Remaining measurements** (Windows 10 deferred by the owner 2026-12-14 until a machine is available):
  - Windows 10 (a friend's machine or a VM; Windows Sandbox is Windows 11 here);
  - [cold-cache timings](research-results.md#first-and-repeat-preview-timings) after a normal reboot by the owner.
  - [Registry references](references.md#reference-coverage) measured 2026-12-17. Of 36 programs with a substring match, 34 had a match in the preview.
  - [MSI tables vs key paths](msi.md#msi-table-comparison) measured 2026-12-17 in three guest scenarios. Of 15 additional
    targets only three controls survived. Keep using the manifest. Revisit with a missed target known to be authored by an installer.
- **3l Shared install logs (M), built as a report only (2026-12-12, docs/shared-logs.md).**
  - Export a trace as a signed-by-nobody JSON file; import treats it as untrusted: closed schema, size limits, exact match by name, publisher,
    scope, key and version, shown as the card "Из журнала друга"; never evidence, never a removal (S0a measurement, see the doc).
- **3n Windows updates and 3o optional features and capabilities.** [Inventory](windows-components.md) is built.
  The owner deferred changes on 2026-12-12. The lab guest lacks a working servicing store. Resume only on a
  suitable test VM or spare computer, as recorded in [the roadmap](roadmap.md).
- **3p Portable mode (M).**
  - Built 2026-12-12 (docs/portable.md). The first sketch below was changed: with `uniinstaller.exe` next to a `portable` marker file only the window state (the WebView2 profile and the window place) lives beside the exe; operations, quarantine, backups and history stay on the machine (owner decision Q1; reasons in docs/portable.md D1).
  - Updater off.
  - The protected store still used for elevated work (the rules do not change); grants of rights only from a place no other account can change.
  - First sketch (kept for the record): `uniinstaller.exe` next to a `portable` marker file keeps its data folder beside the exe.
- **3q Continuous install monitor (L).**
  - A tray watcher: uninstall-key change notifications plus USN journal summaries.
  - It offers to keep a snapshot of new installs.
  - Rejected by the owner 2026-12-12: no resident process is wanted.
- **3r Uninstall from the command line.** Built with the owner's approval on 2026-12-12.
  See [the CLI guide](cli.md) for confirmation tokens, plan binding and exit codes. The manual
  `--elevate` check is still with the owner.

## Order and why
1. **Housekeeping first** (owner checks, CI step, docs split, harness into the repo): cheap, and every later item depends on it.
2. **0.5** gives visible value at small cost:
   - export;
   - backup settings;
   - restore point;
   - Steam, which is a correctness bug today: the scan runs too early.
3. **0.6 and 0.7** close the competitor gaps users notice most:
   - by window;
   - startup;
   - extensions;
   - context menu;
   - quiet;
   - Scoop and Chocolatey.
4. **0.8 and 0.9** deepen safety and evidence, then reach other users, which needs A2 first. The redesign (row R) comes right after
   6/5c and 7 (owner, 2026-12-12), so the later items are built in the new interface.
5. **1.0** is speed, re-evaluations, the remaining gaps and the Windows 10 check.

## Owner decisions collected

Items 3f, 3g, 3i and 3j are described in `docs/next-plan-built.md`.
| Item | Question | Default if no answer |
|---|---|---|
| housekeeping | Delete the `v0.4.0` tag on GitHub? | deleted at the owner's request |
| 3f | Offer games' saves for removal, or report only? | report only, unchecked |
| 3g | Stage 2 (top-level Windows 11 menu) needs a signed sparse package: do it with a per-machine signed install? | stage 1 only |
| 3i | winget upgrades ("Обновить") in an uninstaller? | Initially no. Revision 2, Q1 approved [single-program upgrades](package-managers.md). |
| 3j | Allow removal after the report-only stage, once false positives are measured? | report only |
| 13b | Allow removal of registry mentions after the measuring protocol (docs/mentions.md)? Also: the card runs by itself in every review (Q1), not in the preview (Q2), skips the user's registry in a window run as another administrator (Q8). | report only; by itself, review only, skip and say so |
| 3q | A resident tray process at all? | no |
| 3r | A write CLI? | approved 2026-12-12, implemented with plan binding |
| 4 | Shortest allowed retention period | 7 days |
