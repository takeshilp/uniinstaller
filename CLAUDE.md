# Uninstaller

Windows uninstaller in Rust: runs a program's own uninstaller, waits for its process tree, then lists evidence-scored leftovers
(files, shortcuts, registry, settings) for review. Removals go to a quarantine with a registry backup and can be restored.
Stage 1 plus install tracing (stage 2) and Store/MSIX packages (row 3a): core crate (`uni-core`), CLI (`uni`: read commands, and since roadmap 3r `prepare|uninstall|review|apply|restore|holders|close-retry`), Tauri 2 GUI in plain HTML/CSS/JS (`ui/`).

## Layout
- `crates/core`: all logic, no UI. `crates/cli`: `uni list|show|plan|history [<op>]|provisioned [--json]|startup [--journal]|browser|orphans [--json|--csv] [--days N]|mentions <op>|--app <id> [--json|--csv]|sandbox-seed|sandbox-clean|shared-log check|export|import|list|remove`.
- `src-tauri`: thin Tauri commands plus updater. `ui/`: `index.html`, `styles.css`, `app.js`, `strings.js`.
- `crates/lab`: `uni-lab`, lab-only driver, never shipped. `lab/`: Windows Sandbox lab (test installers, guest runner, scenarios, host driver).

## Commands (Git Bash: `export PATH="$HOME/.cargo/bin:$PATH"` first)
- `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`
- `npm run tauri dev` (never plain `cargo run`: the window would be blank)
- Real-machine read-only check: `cargo test -p uni-core --test real_system -- --ignored --nocapture`
- Lab (real installs in Windows Sandbox, ~5 min per scenario): `powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 [-Scenario <name>]`.
  Keep runs to a minimum: none by default; see "When to run the lab" in `docs/lab.md`.

## Ground rules
1. Never run uninstall, apply, restore or a traced install against the real system. Destructive flows run only with `UNIINSTALLER_SANDBOX` set
   (seed it with `uni sandbox-seed`), inside tests, or inside Windows Sandbox through the lab (`lab/lab.ps1`). Enforced in code by the debug
   guard in `ops.rs`, `Env::from_sandbox_var` and `uni-lab`'s guest check (token user `WDAGUtilityAccount` plus `UNIINSTALLER_LAB`):
   do not weaken any of them. Never run anything from `target/lab/build` or `lab/guest` on the host. Debug builds never elevate (`run_elevated` refuses);
   the helper (`--helper`) runs in a debug build only with `--sandbox`; never grant administrator rights from an agent outside the sandbox (this machine elevates without a prompt).
   Never run `uni uninstall|review|apply|restore|close-retry` against the real system: a release `uni.exe` on the host is the real system (tests use the sandbox seed, the lab uses the guest).
   Other users' profiles and hives are read only: never load, write or unload another user's hive.
2. Never print, `cat` or commit the signing key or its password (`~/.tauri/`, outside the repo).
3. Do not weaken a safety rule, threshold or test to make something pass.
4. Every known limit gets a comment `// shortcut: <the limit>, <when to upgrade>`; the list is in `docs/shortcuts.md` and the files it indexes.
5. All UI strings are Russian and live in `ui/strings.js`; code comments and docs are English.
6. Commit on a `claude/<name>` branch; no push, tag, release or merge into `main` without the owner.

## Docs
- `docs/development.md`: setup, commands, sandbox, lab, release and key management.
- `docs/ui.md`: screenshots, running the UI harness and its self-tests, the UI style, the redesign notes.
- `docs/ui-mocks.md`: what each feature's harness mock and self-test holds.
- `docs/snapshots.md` covers local inventory snapshots and their comparison rules.
- `docs/program-views.md` covers named search filters, unknown values and version groups.
- `docs/diagnostics.md` covers the private report schema, preview binding and local export.
- `docs/manual-checks.md`: the owner's manual checks on the real machine.
- `docs/manual-checks-sandbox.md`: the manual GUI walks in sandbox mode.
- `docs/architecture.md`: crates, pipeline, storage, statuses, icons, services and tasks.
- `docs/data-model.md`: the data model: operations, plans, candidates, items, their fields and downgrade notes.
- `docs/shortcuts.md`: the known-shortcuts list (every `// shortcut:` comment) for operations, elevation, the helper, backups, restore, locked files, batch, quiet, the command line and hidden programs, and the index of the other shortcut files.
- `docs/shortcuts-scan.md`: the same for the scan side: scan, safety, references, handlers, protocols, tracing, installed together, MSI, Inno, MSIX, usage traces, firewall, launchers, look-alike folders, browser extensions.
- `docs/shortcuts-force.md`: the same for forced removal and the window finder.
- `docs/shortcuts-system.md`: the same for services and tasks, the startup manager, package managers, provisioned packages, Windows components.
- `docs/shortcuts-reports.md`: the same for orphans, signatures, registry mentions and shared install logs.
- `docs/shortcuts-gui.md`: the same for the window, themes, icons, the Explorer menu and the portable copy.
- `docs/shortcuts-lab.md`: the same for the Windows Sandbox lab and its analyzer.
- `docs/safety.md`: hard blocks, shared-with-other-app rules, Microsoft products allow list, scoring weights, lifting a block by hand.
- `docs/hidden-programs.md`: hidden programs: what is listed as hidden, twins, the hidden confirmation and the shared-component warning.
- `docs/no-copy.md`: deletion without a copy on other local NTFS drives: the tomb, the checks, interrupted and partial deletes, restore.
- `docs/tracing.md`: install tracing: capture, diff, trusted journals, reverts, budget.
- `docs/installed-with.md`: "installed together" (roadmap 3k): programs the same traced installer run installed, offered as a group; the journal rule, exclusions, GUI, and the time rule measured on three machines and rejected.
- `docs/redirection-guard.md`: RedirectionGuard (roadmap 9): the helper refuses junctions made without rights, the tri-state `Look`, the ban on `Path::exists`, the site table by class, the link resolver, the `RmRestart` decision, tests, lab rule 39.
- `docs/shared-logs.md`: a friend's install log as a report (roadmap 3l, report only): the closed file format and its limits, exact matching, the store, the card and its filters, export with marks, `uni shared-log`, the S0a numbers that rejected removal, tests, shortcuts.
- `docs/cli.md`: uninstall from the command line (roadmap 3r): the commands, the two modes, the token file and what it proves, selection, routing and `--elevate`, SYSTEM refusal, exit codes, the queue lock, tests, lab rule 42, shortcuts.
- `docs/force.md`: forced removal by path: checks, scan rules, GUI, lab scenarios.
- `docs/inno.md`: Inno Setup uninstall logs as evidence (roadmap 7): the bounded parser of the untrusted `unins###.dat`, the trust tiers by who can write it, the capture checks, section N and the chain rule, measurements, lab `inno-keep` and `inno-user` (rule 38), shortcuts.
- `docs/msi.md`: Windows Installer manifest evidence: capture at begin, key path forms, candidates and weight, the shared-component and SharedDLLs rule, measurements, shortcuts.
- `docs/elevation.md`: the protected store, the elevated-store rule, the trust root, plan binding, the threat model, rows that need rights, shortcuts.
- `docs/helper.md`: the elevated helper: start and arguments, what runs where, the pipe, authentication, the request list, the session end, exit codes, GUI states.
- `docs/elevation-checks.md`: elevation measurements, the lab probe and results, the owner's manual checks.
- `docs/lab.md`: Windows Sandbox lab: commands, guard, snapshots, trace and hidden-entry scenarios.
- `docs/lab-scenarios.md`, `docs/lab-scenarios-security.md` and `docs/lab-scenarios-managers.md`: what each lab scenario and analyzer rule proves, with the measured runs (the second: store probe, helper, restore point, other users, RedirectionGuard, signatures, portable; the third: Store packages, launchers, startup manager, browser extensions).
- `docs/locked.md`: locked files: who holds them (Restart Manager), close and retry, continuing after a restart, measurements.
- `docs/services.md`: Windows services and scheduled tasks as leftovers: detection, blocks, apply, restore, measurements.
- `docs/profiles.md`: other users' leftovers (report only): what is read, access states, never loading a hive, invariants, next steps, shortcuts.
- `docs/firewall.md`: firewall rules of a removed program's folder, removed by id: the unit, the field mapping, WMI delete and create, the switch, the lab, measurements, shortcuts.
- `docs/references.md`: references into a program's folder from firewall rules, handlers, COM servers and event sources: report only, what is read, matching, measurements, shortcuts.
- `docs/window-pick.md`: uninstall by window (roadmap 3b): the overlay picker, the window list, drops, the mapping to a card or a forced removal, the finder state and its binding, the focus protocol, tests, known gaps.
- `docs/browser-extensions.md`: browser extensions (roadmap 3d): the registry places, ties and blocks, force-install policies, the manager tab, sandbox stand-ins, tests, lab rule 30.
- `docs/windows-identity.md`: public product name, legacy Windows identity, shortcut migration and installer template maintenance.
- `docs/explorer-menu.md`: the Explorer context menu "Удалить через Uninstaller" (roadmap 3g stage 1): the S0 probe, the key set, the off marker, the `--open-path` hand-off pipe, the NSIS hooks, the switch, tests, lab, the owner's checks.
- `docs/startup.md`: the startup manager (roadmap 3c): places, StartupApproved format, scopes and the helper, the change journal, broken-entry deletion, GUI, lab, gates, shortcuts.
- `docs/lookalike-names.md`: look-alike folders (roadmap 13, report only): the four rules, the listing and what is dropped, the card, `uni lookalikes` and the owner's measuring protocol, the gate for removal, tests, shortcuts.
- `docs/launchers.md`: launcher games (Steam): detection, the launcher-aware wait, entry state, Steam's per-game places, the account rule, saves (report only), measurements, other launchers, shortcuts.
- `docs/handlers.md`: removable file-type command shells (stage 6): value, unit, rules, apply, restore, rights, measurements, shortcuts.
- `docs/protocols.md`: protocol keys, ProgID keys and extension keys offered whole instead of their shell: measurements, the rules, apply and restore, shortcuts.
- `docs/usage-traces.md`: usage traces (MuiCache, Compatibility Assistant, Layers, UserAssist) by exact path: places, rules, measurements, shortcuts.
- `docs/backups.md`: deleting an operation's backup, by hand and automatically after 90 days: what goes, the checks, the order and states, the helper request, retention, GUI, lab, shortcuts.
- `docs/restore-point.md`: the optional Windows restore point before an uninstall (roadmap 3h): the API and why, outcomes and the skip rule, the helper request and its COM security, the bounded wait, rate limit, pending record, sandbox fake, GUI, lab, shortcuts.
- `docs/signatures.md`: Authenticode signatures (roadmap 6): the Low worker and why, the checker and cache, where it is shown, the threat model, measurements, the lab scenario `sig-offline`, tests.
- `docs/who-references.md`: "who references this file" (report only): input and path resolution, the places read, matching, file facts, threat model, GUI, measurements, shortcuts.
- `docs/orphans.md`: leftovers with no program (roadmap 3j, report only): the pass, the exclusions in order, the groups, complete or not, the GUI and `uni orphans`, the measurements, the ship condition and the owner's measuring protocol (`docs/measure/orphans.ps1`), tests, shortcuts.
- [Registry mentions](docs/mentions.md) covers the read-only system report, the seeded review, eligibility, list edits and restore.
  [Next steps](docs/mentions-next.md) covers stages S0–S7, owner measurements and the remaining system decision.
- `docs/windows-components.md`: Windows updates and optional features (roadmap 3n and 3o): the DISM API read in the helper, the unelevated sources, the rules table, the sandbox fake, what Windows Sandbox can and cannot prove, the header source.
- `docs/restore.md`: per-item restore: the bound request, needs and uses, the journal and interrupted restores, statuses, the GUI and its keyboard model, checks, measurements, shortcuts.
- `docs/package-managers.md`: package managers (roadmap 3i): Scoop and Chocolatey rows and their own removal commands, winget source and the pinned upgrade, roots, places, the record as one choice, running tools, tests, measurements, lab.
- `docs/portable.md`: portable mode (roadmap 3p): the `portable` marker contract, where each piece of data lives, the location rule for grants of rights, the zip, the window place, tests, shortcuts.
- `docs/quiet.md`: quiet uninstall (roadmap 3e): the model, detection rules, the run and its checks, the quiet batch, GUI, measurements, lab, shortcuts.
- `docs/batch.md`: batch uninstall: the queue and its stop rules, the confirmation binding, the batch record, crash and restart, GUI, shortcuts.
- [Batch recovery](docs/batch-recovery.md) covers 0.21 previews, waiting, continuation, CLI reports and checks.
- [Queue and update audit](docs/bugs-audit.md) records the verified 2026-12-26 regressions and fixes.
- [Startup, extensions and finder](docs/bugs-tools.md) records the 0.22 journal, registry and Explorer regressions and checks.
- `docs/store-apps.md`: Store and MSIX packages (row 3a): the package read, kinds hidden or blocked, the sandbox stand-in, keep data, restore and reinstall, facts and guesses, measurements.
- `docs/provisioned.md`: packages Windows installs for every new user (row 3a2): the `AppxAllUserStore` read, the provisioned-only hidden kind, "do not install for new users" (deprovision) and its undo, schema 4, the loss gate, the helper requests, the GUI, the lab scenario, the shortcuts.
- `docs/redesign.md`: the owner's redesign specification (roadmap row R): layout, navigation, detail panel, removal steps, window sizes, three themes, colours, type, checks.
- `docs/roadmap.md`: the owner's goal (no compromises, 2026-12-04) and every planned item in order, rejected and deferred ones included.
- `docs/next-plan.md`: the detailed plan after 0.4.1: housekeeping, recall gaps, releases 0.8 to 1.0, budget notes, owner decisions.
- `docs/next-plan-built.md`: the items of releases 0.5 to 0.7 as planned, all built.
- `docs/competitors.md`: what Revo, BCU, Geek, IObit, HiBit and Wise do that we don't (roadmap rows 3a to 3r) and what was not taken, with reasons.
- `docs/research.md`: research on speed and detection (2026-11): measurements, junction protection, installer file lists, rejected ideas, staged plan.
- `docs/research-results.md`: the measured results of the research stages (speed, handle-based moves, Inno, speed after the scan features, rejected ideas re-evaluated).
- `docs/bugs.md`: index of the verified pitfalls and fixed bugs, split by area:
  `docs/bugs-operations.md` (operations, locked files, restore, the store), `docs/bugs-scan.md` (detection and scanning),
  `docs/bugs-lab.md` (the lab, Windows Sandbox, PowerShell 5.1), `docs/bugs-lab-scenarios.md` (single lab scenarios' findings), `docs/bugs-ui.md` (the GUI).
