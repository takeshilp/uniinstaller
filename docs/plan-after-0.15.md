# Uniinstaller after 0.15.0

Proposed sequence, 2026-12-20. The published baseline is [0.15.0](https://github.com/takeshilp/uniinstaller/releases/tag/v0.15.0)
(`7eef4c9`). The development baseline is `a5026e8`. The [owner's roadmap](roadmap.md) records decisions.
See the [validation plan](plan-validation.md) for measurements, conditional work and release criteria.
See [0.16 review](review.md), [0.17 recovery](recovery.md), [0.18 performance](performance.md),
[0.19 quarantine](volume-quarantine.md), [0.20 checks](plan-validation.md#first-work-queue),
[0.21 batch recovery](batch-recovery.md) and [0.22 tools](plan-validation.md#local-022-checks) for local development and verification.
These development milestones leave the published baseline unchanged.

The first user question to answer is **what can I get back if I accept this selection?** The second is
**what do I do if the operation stops halfway?** Make those answers visible before adding more places to search.
A native uninstaller's own changes have different recovery guarantees from the leftovers Uniinstaller handles.

## Reading the plan

These version labels are convenient groups for planning. No date, publication, new permission or change of selection policy is implied.
A patch can travel with the next feature release. The owner can move an independent group forward or defer it.
The small, medium and large estimates describe scope. A small change stays in one layer, a medium change crosses layers,
a large one needs a new trust boundary, storage contract or integration. They imply no calendar duration.

| Group | Proposed window | Result for the user | Priority | Scope | Evidence today |
| --- | --- | --- | --- | --- | --- |
| A | 0.15.1 or next release | Reliable start and consistent packages | P0 | Small | Local tests and real guest runs |
| B | 0.16 | Explain each choice and show its consequences | P0 | Medium | Review data exists, presentation gaps observed |
| C | 0.17 | Find interrupted work and check recovery options | P0 | Large | [Recovery checks](recovery.md), dates and warnings only for C-3 |
| D | 0.18 | Faster interaction at scale, same decisions | P1 | Medium | [Local measurements and remaining checks](performance.md) |
| E | 0.19 | Reversible cleanup on a second local NTFS volume | P1 | Large | [Both stores verified in Windows Sandbox](lab-volumes.md) |
| F | 0.20 | Compare inventories, save views and review a private report | P1 | Medium | Local checks passed for [F-1](snapshots.md#checks), [F-2](program-views.md#checks) and [F-3](diagnostics.md#checks). |
| G | 0.21 | Predict and resume a batch safely | P1 | Medium | [Local G-1 to G-3 checks](batch-recovery.md#checks) and [measured queue updates](batch-recovery.md#renderer-measurements) |
| H | 0.22 | Understand startup changes, extension sources and window matches | P2 | Medium | [Local H-1 through H-3 checks](plan-validation.md#local-022-checks) |
| J | 0.23 | Decide support for each game launcher separately | P2 | Large | Steam tested, other launchers unmeasured |
| K | 0.24 | Understand, install and verify an update | P1 | Medium | [Offer binding repaired](bugs-audit.md#an-update-check-could-replace-the-approved-offer). Signed transition still open. |
| Z | 1.0 candidate and stable | A tested compatibility and recovery promise | P0 | Large | Depends on the supported scope |

P0 covers the proposed minimum for a stable build. P1 improves a central task. P2 expands coverage when its own evidence is ready.
Safety and recovery checks are mandatory for **every** included feature regardless of priority.
Run the D-1 baseline, E feasibility, K packaging checks and [registry trials](plan-validation.md#registry-mentions) alongside A and B.
C supplies shared recovery states to E and G. F, H and J can ship independently. The conditional work need not hold up the stable core.

## New proposals and existing commitments

- **New product ideas.** B-1, B-3 and B-4 introduce a consequence summary, visibility of hidden choices and a rescan comparison.
  C-1 to C-4 connect existing journals to next actions, restore checks, individual holds and an outcome summary.
  F-1 to F-3 introduce manual inventory differences, named views and an export with private details excluded by default.
- **Extensions to existing work.** B-2 makes [row explanations](review.md) available without hovering. The measured comparator experiment
  in D-2, a renewed batch plan in G-3 and a version-bound update prompt in K-1 extend existing features.
- **Previous roadmap.** A carries local changes. D continues rows 12 and 15. E is row 3f-7. G and H cover open parts of 3b to 3e,
  J covers 3f-2 through 3f-6 and K continues release verification. Rows 13b, 3n and 3o remain conditional.
  Identifiers with a hyphen refer to proposed tasks. D1 and D2 without a hyphen retain their original safety meanings.

## What already exists

- **Inventory and removal.** Win32, Store and MSIX, provisioned packages, Steam, Scoop, Chocolatey, single-program winget upgrades,
  forced selection, the window picker, Explorer's classic menu, quiet mode, the sequential queue and a plan-bound CLI already exist.
  Check [Store identities](store-frameworks.md), [provisioning](provisioned.md), [package managers](package-managers.md) and [batch rules](batch.md).
- **Review and recovery.** The app already captures install traces, checks shared ownership, shows evidence, handles locked files,
  supports individual restores and can rescan a finished operation. History has name search and a backup total.
  [Retention](backups.md) is configurable. [D2](no-copy.md) is an important exception to reversibility.
- **Reports.** [Orphans](orphans.md), other users, imported logs, registry mentions on a real system and game saves stay informational.
  The Windows inventory is available. The project already exports several reports. New work should explain coverage, differences and limits.
- **0.15.0.** Includes registry write containment, CSV from the current mentions report, cancellation isolation, MSI startup references,
  Store sibling identities, stale-card handling, faster reads and protected-history lookup. See the [release notes at the tag](https://github.com/takeshilp/uniinstaller/blob/v0.15.0/.github/release-notes.md).

## A. Start and deliver reliably

**A-1. Carry the local fixes.** Check `09c92af` and `a5026e8` together. A missing runtime gets one Russian dialog in that process.
The guest's stale WebView2 registration workaround and token setup stay strictly in the lab. Keep the one-line `uni --version`
and the package probe's ability to recognize the older first-line response. See [launch diagnostics](bugs-lab.md).

**A-2. Reuse verified work.** `b117016` can skip the duplicate full Rust run on a tag only with the
[same successful Windows CI evidence](development.md#reusing-windows-ci-on-a-tag). Test both branches of the decision on the next authorized build.
Assess `7509751` from `Codex/fast-cargo-audit` separately. Verify the pinned audit tool, failure path and dependency findings before integration.
Preserve the audit itself. Record elapsed time per job and each fallback reason.

**A-3. Correct release expectations.** Align the [public overview](../README.md) with D1 selection and exceptions,
manual lifting limits, D2, provisioned packages, portable data placement and other users' read-only status.
Explain what the vendor removes and what Uniinstaller backs up. The roadmap now distinguishes the restore-point lab
from the owner check and records pending-rename detection for quiet runs.

**Ready when** a missing runtime exits as documented, Explorer hand-offs work, both real package windows render with distinct profiles,
the installer, GUI and CLI versions match the release, and unavailable CI proof runs all tests. See [package validation](plan-validation.md#release-checks).
Carry the remaining real-user checks separately.

## B. Explain the current selection

**B-1. Consequences before confirming.** Derive a compact summary from the exact selected plan. Count logical choices once,
including grouped Chocolatey records. Separate expected quarantine, other backed-up changes and permanent removal.
If a group mixes recovery methods, count it once in the permanent-risk category and show the breakdown on expansion.
Overlay rights, data, service/task and revert warnings without adding them to the total. Show unknown size separately.
Moving files to quarantine on the same drive does not immediately free their bytes. Exclude native uninstall effects from cleanup estimates.

**B-2. Expand a reason.** Expose the facts behind `childRow` on click, keyboard and touch, while keeping the collapsed row short.
Show the matching evidence, any competing owner, block, manual override and recovery method. Have the core expose the existing
`safety::can_lift` decision for display. Recheck all live refusals in core. A score is a rule weight, never a probability.

**B-3. Inspect a large selection.** Search by path or registry key and filter by data, no copy, rights, blocked, manually lifted or selected.
Show how many selected choices are hidden. Keep the selection unchanged on filtering. Scope a group action explicitly,
preserve all-or-nothing records and manual-only rows. Provide a way to inspect every selected row before confirmation.

**B-4. Explain a rescan.** On an explicit rescan compare the two plans in memory. Call out appeared, gone, changed and newly blocked
targets, including a different identity at the same path. Discard old lifts and token bindings. Bind the next action to the fresh plan.
Label incomplete sources. A report-only match must never become a checkbox through this comparison.

**Ready when** the summary reconciles with the exact request, the old D1 decisions and confirmations still hold,
a hidden selection is visible in the count, and F5, back, keyboard and narrow-window tests preserve intent.
Use [safety](safety.md), [review fixtures](ui-mocks.md) and the [failure matrix](plan-validation.md#failure-tests).

## C. Make recovery predictable

[Implementation and checks](recovery.md) cover C-1, C-2 and C-4. C-3 follows the date-and-warning option.
Earlier writers do not enforce an operation hold.

**C-1. History with next actions.** Add filters for interrupted, locked, restart requested, backup expiring, partially restored,
permanent, and unreadable. Distinguish user and protected stores. Route each state to the existing safe action with an explanation.
Show the last completed step and a conservative next step after an interruption. Do not retry a native uninstall automatically.

**C-2. Check before restoring.** Extend the read-only [restore dependency view](restore.md) with backup availability, destination conflicts,
missing parents, dependent executables and rights. Separate ready, conflict, unavailable and unknown. Never report that checking a file
guarantees successful restore. Keep the existing ID and timestamp binding, live validation, refusal to overwrite and interrupted journal.

**C-3. Keep a specific backup.** Propose an explicit, reversible hold with an optional expiry for a single operation. Show estimated bytes
and the effective retention policy per store. The existing auto-delete setting remains the default. Before enabling a hold, prove
it survives a crash, concurrent sweep and downgrade to every supported writer. An older reader that ignores the hold can purge it.
If unsafe, ship the date and warning only. Never promise retention that cannot be enforced.

**C-4. Show the real outcome.** Separate vendor result, items moved to quarantine, settings captured, permanent deletions,
remaining locks, pending reboot and unknown outcomes. Reconcile this summary with CLI history and exported reports.
Show why a mixed restore is partial. Never count a previously missing item as removed.

**Ready when** a test with an interrupted restore, a new file at the old name, an unavailable store, a broken record and a permanent item
offers only valid choices, preserves original backups and has no implicit writes. Test [purge and retention](backups.md) separately.

## D. Optimize measured delays

The [local implementation](performance.md) covers program rows, icons, cancellation and history. The event log is a
test fixture only. A reboot-cold observation and a second physical machine remain separate checks.

**D-1. Separate startup from scanning.** Record launch to first usable list, keyboard-to-paint delay, preview, review,
MSI subset, history and cancellation separately in a local test build. Include cold and warm runs.
Report percentiles, CPU, peak memory and the number of items. No background telemetry. Start with the [existing baseline](plan-validation.md#performance).

**D-2. Reduce list work.** The 0.17 list sorted and rebuilt markup on each input. The [sorting experiment](plan-validation.md#list-sorting-experiment)
led to one reusable collator alongside B-1. Measure comparison cost, string normalization,
row creation, layout, icon work and lazy sizes. Try per-list normalized search keys separately from the collator change.
Then patch visible rows and prioritize visible icons. Consider rendering a window of rows only if the simpler approach misses the budget.
Preserve scroll, focus, selection, screen reader position, keyboard navigation and stale-response guards.

**D-3. Bound concurrent work.** Trace request generations across F5, preview, report and package size tasks.
Cancel superseded read-only work at safe boundaries. Coalesce only identical work in one request. Measure small and large worker pools on
slower hardware. Never carry ownership facts into another operation or interrupt a write mid-journal. Discard a change that only wins a microbenchmark.

**D-4. Scale history and journals.** Test 100 and 1,000 records, plus large manifests, a broken entry and two stores. Profile
`ops::history` separately from `renderHistoryList`. Try rendering in batches before any disk-format change.
Measure repeated manifest writes under a large apply. Only if material, prototype an immutable plan with a recoverable event log on fixtures.
Require old-reader, migration, crash, disk-full and retention tests before adopting it. A fast read must still expose every broken manifest.

**Ready when** timing runs pass the [budgets and equivalence checks](plan-validation.md#performance). Keep a reversible change per measured bottleneck.

## E. Quarantine on a second volume

Implemented locally on 2026-12-20. See the [storage and recovery rules](volume-quarantine.md) and
[guest evidence](lab-volumes.md). Disk-full tests use an isolated journal volume. Crash tests replay
durable records. These checks cover the development build.

**E-1. Specify the boundary.** Start with two fixed local NTFS volumes in a disposable VM and a read-only capability probe.
Identify the actual volume rather than a drive letter. Define separate protected and user roots per volume and owner.
Check identity, access policy, reparse points, writable parents and ownership on every open. Never trust a path supplied by a client or another store.

**E-2. Move on the same volume.** Journal the operation, item, original identity, volume and intended destination before moving.
Keep the payload on its own volume. Use a checked move and record the result. Test an interruption between every two durable steps,
a full system drive and a second drive that disappears. A failed quarantine must never turn into implicit permanent deletion.

**E-3. Recover and retire.** Apply C-2 to a disconnected or replaced volume. A drive with the same letter is insufficient evidence.
Reconcile payloads by verified identity, recheck after reconnect and retain unresolved records during a purge. Keep old D2 records honest.
Prove format compatibility or make unsupported versions refuse safely. Check uninstall and portable use against an existing store.

**E-4. Owner decision.** Show the recovery path in B-1. New secondary backups require fixed local NTFS.
Stop if safe storage is unavailable. Leave backups and journals in place on uninstall.
Existing operations keep [D2](no-copy.md) and its explicit confirmation. No synthetic empty-tree restore.

**Ready when** both stores pass the [two-volume matrix](plan-validation.md#failure-tests), old records remain readable,
a replacement disk is never modified, and an unavailable disk leaves an actionable record. This feature can wait past 1.0.

## F. Compare installations without a resident monitor

**F-1. User-requested snapshots.** [Implemented locally with synthetic checks](snapshots.md). Capture a minimal local inventory on demand. Compare two snapshots for new, missing,
updated, moved and ambiguous installations. Track scope, source, versions, package identities and coverage by source.
An unreadable source becomes unknown. A temporarily missing Store must produce no apparent mass removal.
Keep this separate from [traced installer changes](tracing.md). A difference alone says nothing about causation or ownership.

**F-2. Saved views.** [Implemented locally](program-views.md). Start with recent changes, broken launch commands, multiple installed versions and large apps with known sizes.
Allow local named filter combinations. Omit unknown dates and sizes from numeric comparisons and expose them as a separate filter.
Avoid persisting selections or confirmations. An older version can be required by another program.

**F-3. Private diagnostic export.** [Implemented locally](diagnostics.md). Offer a preview of a new, allow-listed report with build, source availability, durations, counts,
operation states and stable error codes. Exclude raw paths, account names, identifiers, registry contents, commands and backup bytes by default.
Use file-local aliases where necessary. Test adversarial text and metadata. Export only on request, with no automatic upload,
and keep the existing detailed local exports distinct.

**Ready when** a controlled install, update, move, ambiguous twin, access failure and uninstall give the expected differences,
and a seeded secret appears nowhere in the private report. A saved view or imported difference confers no right to change the machine.

## G. Predict batch outcomes

Implemented locally. See [the queue contract](batch-recovery.md), [audit findings](bugs-audit.md) and
[outstanding release checks](plan-validation.md#release-checks).

**G-1. Before the queue.** Extend `batch::prepare` with one row per program for native method, quiet support, rights,
possible interaction, shared components and restart uncertainty. Keep unknowns visible. Recheck the approved program and launch method at execution.

**G-2. During the queue.** Surface actual waiting states, a visible installer when detectable, elapsed time and existing restart evidence.
Explain the difference between stopping after this program and ending the wait. Keep a single native run at a time.
Do not infer success from exit code zero alone or force-close an installer.

**G-3. After an interruption.** Show completed, running or uncertain, skipped and never-started entries.
Offer a new preparation and confirmation for untouched entries only. Resolve uncertainty before continuing.
Keep [per-program review](batch.md) lazy and fresh. Add a read-only CLI summary with versioned JSON and stable reasons.
Preserve all existing bound commands and exit codes.

**Ready when** a timeout, lost helper, reboot, still-running uninstaller, partial result and a second window never launch the same command twice.
A missing tool or changed package invalidates the plan. No batch can apply all leftovers as one unchecked action.

## H. Make related tools easier to use

**H-1. Startup history.** Surface the [existing journal](startup.md) from `uni startup --journal` in the window.
Show before, after, scope, current state and affected program, with an export using F-3's privacy rules.
Offer the existing reverse action only after the current state still matches. Leave changed or protected entries untouched.

**H-2. Browser evidence.** Link [extensions](browser-extensions.md) to their profile, policy, host and possible installed owner.
Show ambiguous and enterprise-managed cases as reports. Investigate Firefox XPI metadata in a size-limited, read-only parser with
malformed and compressed-input fixtures. An archive or policy must never become a removal instruction.

**H-3. Finding a program.** Improve [window picker](window-pick.md) answers for shell surfaces, tray icons and multiple candidates.
Show publisher and match reason where available. If Windows owns the clicked surface, offer a running-window list or a file instead.
Test two cold Explorer opens, takeover when the first window closes and relaunch after an update. A hand-off can select a target only.

**Ready when** a changed startup entry cannot be reversed incorrectly, browser policy survives every test,
and an ambiguous click never chooses a destructive action. The top-level Windows 11 menu is a [separate decision](plan-validation.md#conditional-work).

## J. Measure game launchers one at a time

**J-1. Establish real examples.** Keep [Steam](launchers.md) as the reference for launcher hand-off and settled state.
Collect owner-approved read-only examples for GOG Galaxy and Ubisoft Connect. Verify whether GOG already follows the ordinary Inno path.
Measure Ubisoft's actual identities and completion signal before choosing a rule.

**J-2. Epic Games.** Prototype a separate inventory source only after sample collection. Bound manifest size and parsing,
deduplicate against desktop entries and verify install roots independently. Reject paths, commands or identifiers that cannot be confirmed.
Start as an inventory report. A later hand-off needs its own confirmation, completion and cancellation tests.

**J-3. EA app and Battle.net.** Investigate each store independently, including offline, corrupt, moved and partially updated states.
For each adapter require a reliable app identity, a supported launch route and evidence of removal. If any is missing,
limit the result to information or document why no change is needed.

**Ready per launcher when** cold and running launchers, cancellation, delayed file removal, two libraries and shared directories pass.
Preserve saves, cloud data and the launcher itself. Use E only after its checks pass. No launcher is assumed compatible from a file name.

## K. Make updating comprehensible and recoverable

**K-1. Before download.** Show current and offered versions, short plain-text notes, required restart and any reason to wait.
Use the actual updater result, sanitize text, and require a new confirmation when the offered version changes.
The portable build retains manual updates. Preserve the existing busy, helper, trace, restore-point, queue and second-instance restrictions.

**K-2. Progress and recovery.** Show downloaded bytes, a percentage only with a known total and named phases for verification and installation.
Allow retry before installation and preserve the previous working build if transfer or validation fails.
Exercise an interrupted installation in isolation and document the verified repair path. Do not promise automatic downgrade across incompatible journals.

**K-3. Complete release contents.** Prototype staging installer, update signature, update metadata and portable ZIP with checksums
before making the release public. Verify visibility and updater behavior in a test repository only when authorized.
Until proven, keep the current release process with explicit post-publication checks.
Validate the previous-to-current update with old histories, both stores, preferences, menu setting and CLI.

**Ready when** changed metadata, lost network, a mismatched release, failed package validation, interruption and busy sessions
lead to a clear result. The public version, installer, ZIP, CLI and update metadata must agree.
Do not treat matching package hashes as a substitute for the updater signature.

## Z. Release candidate and 1.0

**Z-1. Freeze a supported scope.** List confirmed Windows versions, install modes and sources. Reconcile documentation and UI,
test a previous history, older records and supported downgrade behavior, and document open limits. Keep incomplete integrations disabled.

**Z-2. Run the release matrix.** Use the [validation plan](plan-validation.md). Check real focus, keyboard and Narrator,
scaling and themes, install and update, user and protected routes, crash recovery and both packaged windows.
Track which evidence comes from fixtures, Windows Sandbox, an independent VM or the owner.

**Z-3. Decide and follow through.** Block on an unexplained destructive result, incorrect owner, lost restorable backup,
inconsistent package, broken upgrade or regression in a safety test. Record each accepted limitation, owner decision and retest trigger.
After an authorized publication, verify the visible assets and updater feed and check both downloaded packages.
A release decision is separate from preparing this plan.

## Next work

The [overview](../README.md) covers A-3. See [review](review.md) for B, [recovery](recovery.md) for C and
[performance](performance.md) for D. See [quarantine](volume-quarantine.md) and [lab results](lab-volumes.md) for E.
[F-1](snapshots.md), [F-2](program-views.md) and [F-3](diagnostics.md) complete the local 0.20 milestone.
[G-1 through G-3](batch-recovery.md) complete 0.21. [H-1 through H-3](plan-validation.md#local-022-checks) complete local 0.22.
J-1 needs approved examples. The [next direction](plan-validation.md#decisions-for-the-owner) and release contents are separate decisions.
Repeat D-1 after a normal reboot and on a second machine. Check physical display latency and screen reader behavior
interactively. Retain the release and owner checks in the [validation plan](plan-validation.md#first-work-queue).
