# Windows support evidence

As of 2026-12-27. Scope is the local 0.22 development line through `5f4cc57`, including the preview fix `7ee6a5b`.
The baseline is `b1fbe8c`. The package version still says 0.15.0. That version text alone cannot identify the tested code.
Use the revision and the evidence column together. Release scope, public version and channel remain open.

| State | Meaning |
| --- | --- |
| Measured | The stated action was observed under the exact conditions in the evidence column |
| Limited | A narrower case is established, or there is a specific guard, prerequisite or partial result |
| Unverified | No applicable observation on that configuration |
| Excluded | The operation is deliberately refused or beyond the tool's recovery model |

A fixture result covers only the fixture. Historical lab runs retain their original scope. Where the source omits an OS
build or CPU architecture, treat it as unspecified. Do not copy a result to another device, Windows build or release artifact.

## System and delivery

| Configuration and operation | State | Evidence | Limit or safe next step |
| --- | --- | --- | --- |
| Windows 11 Pro build 26300, x64, development workspace, read and preview both fixture stores | Measured | [Current reader](history-compatibility.md), [fixture code](../crates/core/tests/history_compat.rs), check A below | No installer, real user history or UAC transition in this check |
| Windows 11, x64 build output at `b1fbe8c`, unsigned NSIS payload and portable ZIP | Measured | [0.22 local package comparison](plan-validation.md). Both PE architectures, bundle marker, ZIP contents and eight version entries checked | Rebuild and verify on the chosen revision. This observation covers package contents only |
| Clean per-user install of a candidate on a normal Windows 11 desktop, launch and first run | Unverified | [Owner checks](manual-checks.md), [sandbox checks](manual-checks-sandbox.md) | Needs a verified candidate, a disposable user and an isolated install environment |
| Existing installed 0.15.0 copy, signed update and preservation of history | Unverified | [Updater regressions](bugs-audit.md), [transition gaps](plan-validation.md) | Test the exact approved pair in isolation, including refusal, interruption and recovery. Keep the original stores |
| Installed GUI, changing or withdrawn update offer | Limited | [Native offer and UI tests](bugs-audit.md), [update commands](../src-tauri/src/updates.rs) | Recheck the offer. A rejected or superseded selection must never start installation |
| Portable GUI, writable private folder, local WebView2 profile | Limited | [Portable contract](portable.md), [medium-token guest launch](bugs-lab.md) | The historical guest reached `app_info`. Verify ZIP origin, window state, profile path and menu controls on the chosen desktop |
| Portable GUI, automatic check or installation through the built-in updater | Excluded | [Storage and updater rules](portable.md), [native guard](../src-tauri/src/updates.rs) | Obtain the verified portable archive manually. UI settings follow the folder. History and quarantine stay on the original PC under the same account |
| Portable GUI on a network location or unwritable directory | Excluded | [Startup rules](portable.md), [messages](../ui/strings.js) `PORTABLE_NETWORK` and `PORTABLE_READ_ONLY` | Exit without starting the window. Use a fresh trusted local copy in a writable private folder |
| Portable GUI or CLI asking for the helper from a shared, uncertain or ACL-less location | Excluded | [Location gate](portable.md), [guest ACL caveat](bugs-lab-scenarios.md) | No grant. Use a verified copy in a private location. Never bypass the gate by elevating the whole application |
| Windows 10 desktop, real accounts, fallback appearance and helper | Unverified | [Manual checklist](manual-checks.md), [validation item 15](plan-validation.md) | Q1-03 needs build, architecture, access checks and observed appearance. Windows 11 evidence is insufficient |
| Windows on ARM64 or 32-bit Windows, native packages | Unverified | [Package inventory](plan-validation.md) identifies x64 only | No claim for emulation or another architecture from x64 binaries |
| Windows 11 Sandbox 26100.10075, DISM and servicing sources | Limited | [Guest probe](windows-components.md), 2026-12-12 | One package was readable. A failing feature list or empty update source is inconclusive. Use a disposable VM with a normal servicing store before assessing changes |

## Data sources, rights and actions

| Route | State | Evidence | Limit or safe next step |
| --- | --- | --- | --- |
| GUI and CLI, one unreadable inventory source | Limited | [0.20 source-loss fixture](plan-validation.md), [selection rules](../README.md) | Keep readable observations. Unknown coverage cannot establish a removal. Review the missing source before interpreting defaults |
| Reader behind the GUI and `uni history`, one unreadable operation store | Measured | [Shared reader](../crates/core/src/ops.rs), [CLI route](../crates/cli/src/main.rs), [history coverage checks](bugs-ui.md) | Fixture and UI harness only. Keep the warning, check access and refresh. A filtered empty result cannot establish an empty store |
| Protected restore preview without a helper, user-mode fixture | Measured | [Two-store preview](history-compatibility.md), check A | Readable metadata survives. The matching protected preview requires its helper. Do not copy records into the user store |
| Protected sandbox helper, approved operation and replay refusal | Measured | [Pipe tests](../crates/core/tests/helper.rs), [0.22 startup checks](bugs-tools.md) | Only the helper's own record can authorize the protected action. These checks use a simulated protected store |
| Already elevated window attempting to change a user-store operation | Excluded | [Elevated-store rule](elevation.md), [store routing](../crates/core/src/store.rs) | Return to the ordinary session for that operation. If the protected store cannot open, keep the elevated session read-only |
| Standard account supplying different administrator credentials, real split-token GUI or CLI grant | Unverified | [Helper](helper.md), [CLI gaps](cli.md), [owner tests](manual-checks.md) | Q1-03 requires separate identity, refusal, cancellation and ownership checks. A successful pipe test proves none of these desktop prompts |
| CLI seen-plan flow in the guest, including a stale confirmation and restore | Measured | [CLI lab run 20261212-200814](cli.md) | Three test items, stale input refused. Renew review on any change. An interactive UAC prompt remains unverified |
| Other users, signed-in and signed-out profiles on a machine-wide install | Limited | [Guest accounts and fixture invariants](profiles.md), [profile tests](../crates/core/tests/profiles.rs) | Report only. An unloaded hive remains unloaded. Distinguish unreadable, skipped and absent evidence. No claim for a domain profile or redirected AppData |
| Writing to another user's profile or hive | Excluded | [Profile boundaries](profiles.md) | Leave it untouched. Never load, change or unload a foreign hive |
| Legacy browser policy exception, missing value, preview and restore | Measured | [Regression](bugs-tools.md), check B | On the fixture the preview refuses the item, the writer still refuses it and keeps the backup. The full browser guest scenario remains open |

## History, volumes and rollback

| Configuration | State | Evidence | Limit or safe next step |
| --- | --- | --- | --- |
| Pre-0.19 ordinary file with a valid primary copy | Measured | [Two-store checks](history-compatibility.md), [restore fixtures](../crates/core/tests/restore.rs) | Preview can be ready. Recheck the destination and current rights at restore time |
| Local fixed NTFS on a second volume, eligible new operation | Limited | [Two-volume lab](lab-volumes.md), 2026-12-20, both stores. [Volume tests](../crates/core/tests/volume.rs) | Storage stays on the source drive. Space remains occupied. Preserve the journal and the original disk |
| Missing original disk, substituted disk, unsafe secondary location or an unsupported volume | Excluded | [Volume failure modes](volume-quarantine.md), [offline fixture](history-compatibility.md) | Stop the affected selection. Reconnect the original disk at the original letter and check identity again. No move to another store or permanent fallback |
| Legacy deletion without a copy (D2) | Excluded | [No-copy policy](no-copy.md), [D2 fixture](history-compatibility.md) | The record stays readable. There is no payload to restore. The CLI confirmation for D2 cannot override a new volume check |
| Interrupted queue, missing operation or old startup change without a binding | Limited | [Historical samples](history-compatibility.md), [queue recovery](batch-recovery.md) | Inspect state. A receipt does not prove removal. No automatic replay, no undo of an unbound startup entry |
| Returning to the 0.15 or 0.17 reader with a schema-5 secondary slot | Excluded | [Actual archived readers](history-compatibility.md) | The row is broken in both. Return to a compatible reader with the unmodified manifest and slot. The 0.19 and 0.21 probes read the bound example |
| Operation schema newer than the reader or invalid mixed schema | Excluded | [Reader boundaries](history-compatibility.md) | Preserve the row and its error. Use a compatible reader for a later format. Investigate mixed metadata separately. Never lower the schema by hand |
| Reversing a vendor uninstaller, recreating expired or purged data | Excluded | [Backup boundary](../README.md), [retention](backups.md) | Restore only retained, verified leftovers. Reinstallation and independent backups are separate recovery paths |

## Evidence and wording review for the candidate

Check A uses the first command below. Check B targets the second. The integrated workspace run on December 27
covered 16 volume tests, 7 profile tests and 35 browser tests, including the policy case. All passed. After the last
test-only adjustment, all 5 history compatibility tests passed on `5f4cc57`. They distinguish missing destinations from access
errors. This matrix adds documentation only. Retain the original evidence when the corresponding code is unchanged.

```powershell
cargo test --locked -p uni-core --test history_compat --test volume --test profiles
cargo test --locked -p uni-core --test browser legacy_approval_cannot_write_a_missing_policy_during_restore -- --exact
```

Compared the [README](../README.md), [window](../ui/app.js), [message catalog](../ui/strings.js), [CLI](../crates/cli/src/main.rs)
and [compatibility fixtures](history-compatibility.md). The following checks and wording gaps inform Z1-03. Suggested meanings
are in English. Any user-facing string belongs in the Russian catalog.

| Source and condition | Observed gap or agreement | Expected meaning and proposed owner |
| --- | --- | --- |
| README introduction, source newer than the last milestone listed | The overview ends at 0.20. The [queue](batch-recovery.md) and [startup history](startup.md) code is newer. Local package version still matches the old public tag | Distinguish available builds from local milestones and list only accepted features in candidate notes. Release editor |
| README Security notes and `userOpElevated`, process already elevated at launch | The wording about a window never being elevated describes the helper button. A pre-elevated process has its own restricted route | The button starts a separate helper. An already elevated process cannot change a user-store operation. Rights documentation owner |
| `historyBroken`, well-formed record written by a later reader | One message covers corruption and version mismatch. The core retains a specific newer-version error and the UI blocks the row | Preserve files and open them with a compatible reader. History UI owner can distinguish the causes when a stable reason is available |
| `updatesOff`, `portableNote`, `noCopyPill`, `volumeOffline`, `historyIncomplete` | Consistent with manual portable updates, local history, irreversible D2, original-drive recovery and partial results | Keep these distinctions in release review. UI and CLI reviewers |
| README development support and `uni history` versus the acting CLI routes | A successful list or preview provides no coverage for the separate acting commands | State each capability and its evidence separately. CLI reviewer |

The open desktop protocol for Q1-03 needs the exact Windows edition, build, architecture, WebView2 version, installation
mode and token type. Record a fresh profile separately from an upgrade. Include ordinary and protected visibility,
refusal and cancellation, account switching, fallback appearance, remote sessions and location checks. Use disposable
accounts and synthetic operations in an isolated environment. Never record a credential, personal path or live registry
content. A missing test stays unverified irrespective of the selected release policy.
