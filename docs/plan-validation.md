# Evidence and checks for the post-0.15 plan

Supports the [proposed sequence](plan-after-0.15.md). Updated 2026-12-26. A missing measurement stays open.
A sample in the lab cannot stand in for the owner's observation on an independent machine.

## First work queue

| In order | Deliverable | How to check it |
| --- | --- | --- |
| 1 | Record A-1 and A-2 separately from the public tag. Check the audit branch separately. | Compare the release contents, checkout, CI settings and the two fallback cases. Do not tag from a planning task. |
| 2 | Reconcile A-3 with current behavior. | Compare README claims to the rules, CLI, GUI, store layout and the protection tests. |
| 3 | Prepare B-1 examples before changing UI. | Include a blocked parent, a grouped manager record, a far trace, data, a no-copy row, unknown size and an inaccessible source. Test overlapping flags. |
| 4 | Build a pure summary of what the existing review would send. | Compare the exact IDs and lift set before and after the change. The summary has no control over eligibility. |
| 5 | Add the compact summary and B-2 row disclosure. | Keyboard, touch, screen reader descriptions, high contrast, 900 by 620 and the small-work-area fallback. Keep localized wording in `ui/strings.js`. |
| 6 | Add B-3 filters and B-4 rescan comparison. | Check hidden selections, scoped group actions, changed identity, removed roots and stale F5 responses. Confirm no old consent crosses plans. |
| 7 | Record a D-1 baseline while the same fixture set is available. | Compare whole-request timing, render time and plan identity. Keep cold and warm runs separate. |
| 8 | Model C-1 and C-2 as a read-only projection of history and restore links. | Build fixtures for unavailable stores, replaced destinations, missing backups, partially undone and interrupted work. |
| 9 | Run focused checks, then record results and gaps. | Use the matrix below. Track the two-volume matrix and registry calibration separately. |
| 10 | Decide the first actual release contents. | Use the release checks below only on an authorized release. A lab pass cannot grant permission to ship. |

The [0.16 implementation and tests](review.md) cover items 2 through 6. The [0.17 recovery checks](recovery.md#checks)
cover item 8 and the recovery part of item 9. Individual holds remain disabled because older writers can purge a held backup.
The [0.18 timings](performance.md) cover local measurements for item 7. Package publication, independent-machine
checks and a genuinely cold system remain separate.

The [0.19 lab](lab-volumes.md) covers the two-volume part of item 9 for both user and protected stores.
The [schema check](volume-quarantine.md#format-and-checks) also ran with a real 0.18 reader.

The [0.20 F-1 checks](snapshots.md#checks) compare synthetic inventories in both directions. Losing the
Store provider with 5,000 known packages leaves those changes unknown. A readable registry update still appears.
The controlled lifecycle fixture adds an install, update, move, ambiguous pair, unavailable source and removal.
[F-2](program-views.md#checks) covers named views with no persisted ticks or consent.
[F-3](diagnostics.md#checks) verifies the hostile-input boundary and byte equality of the preview and local file.
All three paths also ran through a seeded Tauri development window. These checks do not authorize a release.

The [0.21 checks](batch-recovery.md#checks) cover G-1 through G-3 and the
[audit regressions](bugs-audit.md). The seeded window and CLI showed the same running and stopped queue.
Only the untouched entries were eligible for new confirmation. At 2,000 rows the median synchronous wait
update fell from 17.1 to 0.1 ms in the [offline harness](batch-recovery.md#renderer-measurements).

### Local 0.22 checks

- [H-1](startup.md#change-history-022-h-1) shows the journal and [aggregate export](diagnostics.md#startup-summary).
  In a seeded Tauri window, switching off and reversing produced two completed records. Replacing the command
  during confirmation left the new entry unchanged. The pipe test checks the protected route and replay refusal.
- [H-2](browser-extensions.md#extension-sources-022-h-2) adds local associations and bounded Firefox metadata.
  Stored, deflated, malformed, oversized and redirected inputs, policy controls and old approvals have fixture coverage.
  The [regression notes](bugs-tools.md) include the 24-entry scope measurement. The new lab rule still needs a guest run.
- [H-3](window-pick.md#shell-surfaces-and-choices-022-h-3) distinguishes shell surfaces and shows why each candidate
  matched. [Explorer tests](explorer-menu.md#the-command-line-and-the-hand-off) cover two cold launches,
  takeover, refusal on busy screens, reload and clean relaunch. The actual signed update remains a release check.

On 2026-12-26 the locked workspace passed 1,391 tests across 73 suites. Of 59 ignored tests, the sandbox helper
and five fixture measurements passed separately. Clippy denied warnings. The 19 Node tests, 29 Python tests,
six PowerShell fixture sets and contrast checks passed. Each of 94 Edge scenarios ran in light and dark themes
(1,297 checks per theme). The six affected scenarios passed at 720×496, 900×620 and 1180×800 in light, dark,
transparent and high contrast modes. The three new scenarios passed at five scales from 100% to 200% with
reduced motion. The three dependency audit warnings remain outside the Windows x64 tree.

An isolated release-mode trial matched all eight 0.15.0 version entries. The unsigned NSIS payload matched
the portable binaries byte for byte after accounting for the GUI bundle marker. Both executables were x64.
The portable ZIP contained those two files and an empty marker. No installer was run on the host. Windows Sandbox
was unavailable. The full lab, installed update, interactive owner checks and public release are outstanding.

### A worked review example

A legacy D2 fixture has five choices. A folder and a two-part package record are selected with a backup. A second-volume file is
selected for permanent deletion. One far trace is off and one blocked item stays off. The UI shows three selected choices,
two with backup, one without, and four underlying selected IDs. If a data filter leaves only the folder visible,
two selected choices are hidden. The permanent warning remains. If the file changes between review and apply, the original
plan cannot authorize the replacement. No restored item may be counted for that file.
Repeat with a failed Store read and verify that the existing incomplete-inventory rule clears defaults.

## Performance

The table below gives the starting point. See [0.18 measurements](performance.md) for the later comparisons, sample
counts and the limits of a hidden window and a restricted CPU mask.

Measured on one Windows 11 computer in release mode. Historical medians are from two **warm** runs on 2026-12-17.
Times are milliseconds. A slash separates runs. A p90 is the time by which 90% of the requests finished.

| Metric | Baseline | Acceptance and scope |
| --- | --- | --- |
| [Visible inventory](store-apps.md#parallel-program-list), 156 rows | 173 / 171 | Source read, merge and sort only. Proposed median at most 200 on the same reference setup. |
| Inventory including hidden, 491 rows | 172 / 174 | Same scope. Compare flags, source errors, order and sibling versions in every pair. |
| [Preview](references.md#parallel-class-views), 156 programs | Median 396 / 406, p90 637 / 645 | Retain project goal median at most 550. Proposed p90 at most 700. |
| Review probe, 120 programs | Median 578 / 585, p90 815 / 767 | Retain project goal median at most 600. Proposed p90 at most 900. This excludes separate registry walks and GUI work. |
| MSI subset, 45 programs | Median 607 / 613, p90 785 / 724 | Compare separately. Do not claim that every subgroup reached 600. |
| First usable window, cold CLI list and three previews | Pending | Measure launch to usable list separately from CLI startup. No absolute cold target until measured. |
| Filtering and sorting, 500 and 2,000 rows | Pending | Proposed p95 input to paint at most 100 ms on the reference PC, tested over 100 scripted changes per size. |
| History, 100 and 1,000 operations | [Warm page layout](recovery.md#history-rendering) 7.7 and 84.9–85.0 ms, end-to-end pending | Proposed first interactive page within 500 ms for 1,000 ordinary records. Measure a separate large-record set. Report total completion as well. |

1. Capture build, Windows build, hardware class, sources, sample size, background work and mode. Warm each path once.
   Alternate baseline and candidate order over at least ten paired repetitions for a small benchmark.
   Confirm any gain in two independent whole-inventory runs. Start on the reference PC and repeat on a lower-core or slower-storage machine.
2. Follow the [first-run protocol](research-results.md#first-and-repeat-preview-timings). The owner uses `python -B docs/measure/timing.py`
   after a normal reboot with a previously built CLI. The three previews repeat in the same order. No automatic reboot, cache flush or startup task.
   A separate session is needed for a genuinely cold GUI observation. Record slow outliers even when the median improves.
3. For an optimization require identical plan identities, blocks, evidence, selection and ordering on unchanged inputs.
   Use `UNI_PREVIEW_DIGEST=1` and `UNI_PREVIEW_REVIEW=1` for the retained fields and compare source-specific records separately.
   Preserve failed-source and cancellation behavior. Keep the application responsive with stalled tasks, low CPU, long paths and repeated F5.
4. Proposed regression rule for comparable warm samples: investigate a p90 increase over 10% or sustained peak-memory growth over 10%
   before accepting an optimization. Record peak working sets of app and WebView2 separately. A changed safety decision blocks the change
   regardless of elapsed time. The new budgets are targets, not field measurements.

### List sorting experiment

A local feasibility check on 2026-12-20 used the UI and mock harness from `a5026e8`, without changing the product.
Headless Edge 159.0.4402.72 ran offline at 1180 by 800, GPU disabled, light theme, mocked Tauri and prefilled empty icons.
We compared the name comparator in `sortApps` with one `Intl.Collator('ru', { numeric: true, sensitivity: 'base' })`
reused for each comparison. The only experimental change was in a disposable copy of the harness.

| Rows | Series | Full-list median, current / reused (ms) | All queries median, current / reused (ms) | All queries p95, current / reused (ms) |
| --- | --- | --- | --- | --- |
| 500 | 1 | 30.85 / 20.55 | 10.55 / 7.45 | 38.6 / 25.5 |
| 500 | 2 | 32.00 / 19.80 | 11.40 / 8.00 | 40.0 / 26.3 |
| 2,000 | 1 | 159.15 / 98.20 | 69.75 / 40.50 | 186.9 / 124.5 |
| 2,000 | 2 | 130.90 / 80.00 | 56.35 / 33.10 | 161.5 / 97.8 |

The timer starts just before dispatching the search field's input event and ends after reading the list's scroll height
to force layout. This is synchronous input handling plus layout, excluding final paint, backend reads and native window startup.
It cannot establish the input-to-paint goal. The 2,000-row full-list medians fell by 38.3% and 38.9%.
The reused comparator won all 160 full-list pairs. The rendered list markup matched in all 400 timed pairs,
including queries with no hits. The [0.16 follow-up](review.md#webview2-measurements) repeats the comparison in WebView2,
checks additional languages, sort keys, ties and missing values, and measures icon callbacks separately.

Reproduction notes for a disposable harness following [the bundler](../tools/ui-harness/shoot.py):

1. Open the list with no selection and ascending name order. For row i use j = (787 × i + 53) modulo size.
   Cycle ten stems by j modulo 10, followed by a space and floor(j / 10). The stems were Маяк, Studio, Пакет, Альфа,
   Editor, Утилита, Módulo, Тест, Beta and Лаборатория. Use publisher Vendor plus a space and j modulo 7.
   Set estimated size to unknown every fifth j and otherwise five times (j + 1) KiB.
2. Repeat this ten-query sequence after one warm-up cycle: empty string, Vendor, e, Ven, Пакет, 1, Тест, 2, Studio 1, нет совпадений.
   Run both variants for each input, alternating which runs first by query and cycle. Compare the rendered list outside
   the measured interval and wait one animation frame between dispatches. Four queries per cycle return the full list.
3. In a fresh process reverse the size order and the order within each pair. Each size and series has 100 measured pairs,
   of which 40 keep all rows. Use the nearest-rank p95. Compare each language's accents, number sorting, ties, unknown sizes,
   equal dates, selection and keyboard focus separately before shipping.

The [development build](review.md#webview2-measurements) uses the tested comparator. The [0.18 timing page](performance.md#webview2-results)
includes layout and frame timing. The current measurements support keeping all matching controls in the DOM.

## Registry mentions

Roadmap 13b runs in parallel. The [stage list](mentions-next.md) already covers S0 through S7.
A seeded plan demonstrates changes. The system card and CSV remain read-only. Keep raw exports and labels outside version control.

1. **Calibration.** Owner-labelled phase 2 with at least ten real uninstalls across at least two computers.
   Include NSIS, Inno, MSI, Squirrel/Electron, Steam, suites and shared parents. Capture before cleanup from the current review.
   Use one sample per operation and the blind worksheet. Resolve every false match, live owner and unknown with a test before freezing the rules.
2. **Held-out check.** With frozen rules use at least five more uninstalls, including a suite, on a separate machine.
   No tuning on this set. A changed rule requires a fresh holdout. Never substitute lab operations or a pre-uninstall inventory.
3. **Decision.** Follow the [owner protocol](mentions.md#measuring-protocol-before-any-removal-owner). Count independent program and
   key units, not matching rows. For the program group require a two-sided 95% Wilson lower bound of at least 0.90 for wholly owned units,
   ten or more contributing programs, at most 20% of units per program and zero false or live-owner units on the held-out machine.
   A walk must have a median at most 2 s and never hit the 20 s deadline. Meeting the trial count alone cannot guarantee enough evidence.
4. **Only after explicit approval.** Limit changes to approved shapes via ordinary backed-up key and value operations. No preselection.
   Exclude shared lists, binary records, installer records and other owners. Windows traces retain their own exact rules.
   Repeat link, hive, registry view, permission, scope, interruption and restore tests. Any missing criterion retains the report.

## Failure tests

Names in backticks below are existing lab scenarios. Extra cases described in prose are proposed and must be implemented
where existing coverage stops. Apply the [minimum lab rule](lab.md#when-to-run-the-lab) to every stage.
Use fixtures for UI, reporting and equivalent-result optimizations. Run only the affected guest scenarios when real Windows
behavior is required. The matrix lists relevant coverage, not an instruction to run every scenario after each change.
Destructive checks use synthetic stores, approved disposable guest environments and Windows Sandbox.
Never operate against the user's live system as part of this plan.

| Area | Start with | Extra failure or boundary to exercise |
| --- | --- | --- |
| Review and protection | `shared-suite`, `shared-suite-hidden`, `two-versions`, `guard-junction`, `trace-machine`, `lookalike` | Hidden competing owner, far trace, linked parent, lost inventory, changed path, unseen block and manual-only rows. |
| Registry and installer evidence | `registry-trail`, `msi-bare-x86`, `msi-keep`, `msi-located`, `inno-keep`, `inno-user` | Redirected keys, view aliases, parent plus selected value, late user edit, restore after interruption. Preserve registry backups. |
| Restore and rights | `crash-resume`, `nsis-machine-svc`, `other-users`, `cli-flow` | Crash before and after each journal commit, failed save, conflicting destination, access lost, protected store, user store and partial operations. No writes into another profile. |
| Two volumes | [`volume-quarantine`](lab-volumes.md) and `tests/volume.rs` | Two distinct fixed NTFS volumes, swapped letters, volume removed or replaced, junction, changed ACL, duplicate identity claim, low space, interrupted move, recovery, purge, older reader. A second letter on the same volume cannot prove this. |
| Manual inventories | [Snapshot fixtures and mock UI](snapshots.md#checks) | Missing, empty or truncated Store, damaged registry value, redirected root, late reply, reversed pair and no comparable sources. |
| Views and diagnostic export | [Filter tests](program-views.md#checks) and [report tests](diagnostics.md#checks) | Unknown dates and sizes, conflicting names, poisoned storage, failed reads, a secret in text and metadata, stale previews, picker cancellation and occupied names. |
| Lists, tools and diagnostics | `msix-user`, `msix-provisioned`, `browser-ext`, `startup-toggle`, `sig-container`, `sig-offline` | F5 while an old reply is pending, missing source, wrong publisher, siblings, large text, unsafe archive and diagnostic privacy. |
| Queue and games | `batch-quiet`, `quiet-nsis`, `scoop-app`, `choco-batch`, `steam-handoff`, `steam-cold` | Changed target or manager, ambiguous state, reboot and lost helper. No implicit resume or interaction with save files. Add separate launcher fixtures. |
| Windows inventory | `wincomp-list`, `wincomp-probe` | Preserve read-only behavior. A write experiment would need a servicing-capable disposable VM and a separate owner decision. |
| Packaging | `own-menu`, `portable` and the separate [published-package run](lab.md#published-packages) | Wrong or malformed tag, wrong hash, missing executable, absent runtime, duplicated step, blank window, shared profile and unexpected version must fail the relevant check. |

## Conditional work

| Open item | Evidence needed and decision | Until then |
| --- | --- | --- |
| 3n and 3o, Windows updates and optional features | The owner deferred changes. Obtain approval and a disposable VM with a working servicing store, snapshots, restart checks and rollback criteria for each operation. [Limits](windows-components.md). | Inventory only. No live DISM changes. |
| 3g, modern Explorer integration | Owner decision on signed installation, package registration and lifecycle. Test update and removal of the integration first. [Classic route](explorer-menu.md). | Keep the classic menu. |
| 3j, unknown folders and 3l, shared traces | Group B/B2 had only 9 of 31 likely matches on M3. [Shared logs](shared-logs.md) remain untrusted. Reconsider only with new labelled evidence and an explicit policy. | Reports only. No inferred mass cleanup or checkbox. |
| 7, 13 and 14, evidence gaps | Start with an actual missed owned target. Reproduce in a fixture and retain suite, version, user-data and publisher controls. Check [MSI](msi.md), [Inno](inno.md), [usage](usage-traces.md), [look-alikes](lookalike-names.md) and [technical limits](shortcuts.md). | No fuzzy matching or widening through a name alone. Keep `suffix` and `noPublisher` informational. |
| 14, storage and maintenance | Measure large journal costs and old-reader behavior first. Extract tested pure review and history helpers from `ui/app.js` and `ops.rs` as their features change. Keep core decisions authoritative. | No framework change, whole-store rewrite or silent migration. |
| 15, Windows 10 and real credentials | Record version, hardware and the applicable [manual checks](manual-checks.md). Verify fallback appearance, guard support and the real split-token path with the owner. | Mark unverified combinations explicitly. Do not claim compatibility from the current guest. |

Respect the rejected options in the [decision record](roadmap.md). No resident install watcher, reading offline user hives,
removing another user's files, fabricated empty-tree restore or automatic deletion from untrusted reports.
Do not revive BAM, Everything SDK, generic cleanup lists or edit-distance deletion without new evidence and a separate decision.
Game saves, other profiles and manually compared snapshots never authorize a removal.

## Release checks

**Recorded baseline.** The 0.15.0 full lab (`20261217-130012`) returned 39 PASS and 2 RISK over 41 scenarios.
[Provisioning](provisioned.md#checking-the-windows-publisher-block) lacked a Windows-publisher example in the guest.
[Signature isolation](signatures.md) had six unrelated registry differences and an inconclusive UNC control.
The offline signature test also lacked a demonstrated missing-root download. None of these gaps is cleared by a successful package check.
The restore-point step did record a created point in `nsis-machine-svc`. The owner's system and UAC route are separate.

**Later evidence.** The local run `20261220-035341` passed 12 installed checks and 7 portable checks with working windows.
The `20261220-035455` run of the original 0.15.0 assets passed four checks in a single guest session (37 seconds from launch through guest exit).
It checked both package digests, versions, a visible Settings control and distinct profiles. It did not test a transition from a previous installation.

**Local 0.21 trial, 2026-12-26.** The locked workspace passed 1,364 tests. Of 59 ignored tests, the sandbox helper
and five fixture measurements also passed separately. Clippy with warnings denied, 19 Node tests, 29 Python tests,
five PowerShell fixture checks, contrast checks and 1,253 assertions in 91 browser scenarios passed.
The [dependency audit](bugs-audit.md#lockfile-evidence) had three warnings outside the Windows dependency tree.
An isolated release-mode build retained 0.15.0 in all eight version entries. The unsigned NSIS payload matched
the portable binaries after the expected GUI bundle marker change from `UNK` to `NSS`. Both were x64 without
a `vcruntime140.dll` import. The ZIP had exactly two executables and the empty marker. Neither package was run on the host.

Windows Sandbox was absent, so the 41-scenario lab and package windows have no new result. The machine also
lacked local signing material and an authenticated GitHub CLI. The signed upgrade, Windows CI and the owner's
interactive checks remain open. No version bump, tag or publication. Earlier guest results apply to their own builds only.

1. For a change run relevant Rust tests, UI harness cases and any required guest scenarios. Include keyboard, forced colors,
   light, dark and transparent themes, reduced motion, narrow windows and 100 to 200% scaling for an interface change.
   Record failures with symptom, cause, fix and verification in the [appropriate area](bugs.md).
2. Before release, run the full [lab](lab.md), workspace tests, Clippy with warnings denied, relevant UI and measurement tests,
   dependency audit, version checks and owner checks. Investigate every unexpected loss, control failure or risk.
   Require zero false deletions and explain all residual warnings. Test previous histories, interrupted operations and update compatibility.
3. For a future approved tag, use the [Windows CI contract](development.md#reusing-windows-ci-on-a-tag) only if integrated.
   Require the same main SHA, workflow, completed attempt, successful toolchain and exact full-test step, Windows image, Rust, Cargo,
   environment and live evidence artifact. Missing, stale, ambiguous or different evidence runs the full suite.
   This saves at most one duplicate suite. It never replaces removal, protection, restore or package checks.
4. Only after release approval and publication, verify the release page, signed update and metadata independently.
   Then compare cached installer and ZIP with the release using the [offline guest procedure](lab.md#published-packages).
   Keep the package smoke separate from the signed updater transition. Record version, build, results, limitations and a repair path.
5. The owner verifies the real UAC path in the window and CLI, OneDrive and rights hints, actual Explorer focus,
   Narrator and theme behavior, restore point, portable rights, restart handling and the relevant third-party tools.
   A manual check beyond the supported scope may be deferred with its limitation documented. No agent elevates on the host.

## Decisions for the owner

- **Next direction after H.** J-1 needs approved GOG Galaxy and Ubisoft Connect examples.
  K covers update presentation, recovery and release staging. Choose the next group and first release contents separately.

- **Can the patch ride with 0.16?** Recommended if no urgent release is requested. Keep the existing public tag unchanged.
- **Should a per-operation hold prevent expiry?** Recommend yes only when every supported writer respects it. Start with warnings.
- **Resolved on 2026-12-20.** The owner chose fixed local NTFS volumes, stopping on unavailability and
  keeping backups on uninstall. [New operations](volume-quarantine.md) use this rule. Existing ones keep D2.
- **Which integrations belong in 1.0?** Prefer validated recovery, measured responsiveness and a tested upgrade path.
  Keep experimental launcher, registry, Windows component and shell changes independent.
