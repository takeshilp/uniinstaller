# Cleanup review in 0.16

Development notes for [B-1 through B-4 and part of D-2](plan-after-0.15.md), 2026-12-20.
The [safety rules](safety.md) and [backup retention](backups.md) apply throughout.
The 0.19 review shows [secondary quarantine](volume-quarantine.md) for new operations and retains
[deletion without a copy](no-copy.md) warnings for older D2 operations.
The native uninstaller's own changes are outside the review and the backup.

## What the user can check

After scanning, the heading counts **choices**. A Chocolatey record can represent several folders.
The three recovery counts add up to the number selected. The other warnings overlap.

| What the summary shows | What is counted |
| --- | --- |
| В карантин | Selected file or folder choices expected to move to quarantine. Their contents still occupy space. |
| С резервной копией | Other changes with a backup, including keys, values, services, tasks and supported reversions. |
| Без копии | A choice with at least one permanent removal. Expand "Почему" to check each member. |
| Данные и настройки, Нужны права, В обход блокировки, Службы и задачи, Возврат значений | Each applicable warning once per choice. One choice can have several. |
| Файлы | Known file bytes. A partial sum is a lower bound. Unknown sizes have their own count. Registry records do not add bytes. |

The summary follows the entire selection, including filtered-out items. The group count and group checkbox refer to the displayed
matches. A group can clear a manually checked distant trace or untied vendor value but cannot add it. A blocked item always needs
an individual action and the core's permission. A preview has no selection, apply or manual override.

**Example.** In `review16selfsb` the user selects a folder, a two-folder package record and a file on a different drive.
This gives three choices, four IDs, two quarantines and one permanent choice. A distant trace and a blocked path start unchecked.
Searching for `Photos` leaves one match. Two selected choices are hidden, including the permanent one. The primary button first
reveals the entire selection. It sends nothing. Confirmations still run in order for permanent removal or lifted blocks, services
and tasks, then values restored to their prior state. The risk dialog lists affected objects individually.

| Control | Effect |
| --- | --- |
| Ctrl+F or typing | Search names, paths and registry keys. A match in a grouped record shows every member. |
| Filter | Inspect selected, data, permanent, rights-required, blocked or manually overridden choices. |
| Показать выбор | Clear the search and show all selected rows with their groups open. |
| Почему, Right and Left | Show or hide evidence, rule weights, conflicting ownership, restrictions and recovery for each part. Weights are not percentages. |
| Ctrl+A in a group | Add eligible visible choices only. Search input retains normal text selection. |
| Escape | Close a dialog, clear the query, clear the filter, then follow the existing back action. |
| F5 or Сканировать снова | Rescan the operation, including an empty result. Use fresh defaults except for explicit exclusions in this review. Manual additions and overrides expire. |

## Plan and command boundaries

- [The pure UI projection](../ui/review.js) indexes plan rows by ID and `together`. A choice must be complete and eligible.
  The summary, selected rows, exact `ids` in plan order and `unblock` all derive from the same selection. Report-only cards
  have no candidates in that index. Missing rights disable the entire choice. An unreadable Store or Chocolatey inventory clears defaults.
- [The Tauri scan](../src-tauri/src/main.rs) returns the operation with two display-only fields. `liftable` comes from
  [the core](../crates/core/src/review.rs), using the same operation-kind gate as apply and `safety::can_lift`.
  Missing permission data leaves blocked rows disabled. Neither field is saved in the operation or sent back as permission.
  Apply still checks the exact plan time, identities, paths, scope and live blocks.
- An explicit rescan supplies `previousMs`. The host reads the stored plan for that operation only if its time matches.
  Rust compares rows by stable target ID, then by full candidate equality. File identity comparisons use the original 64-bit indices.
  Added, gone, changed and newly blocked targets are separate sets. A replacement at the same path annotates a changed or newly
  blocked target. Changes count targets, so parts of a grouped choice can appear separately. The UI retains old labels only for
  disappeared targets. No extra snapshot file or change to the helper protocol is required.
- Within the active review, clearing a row or group excludes its target IDs from later defaults. Checking the choice again removes
  those exclusions. One excluded member keeps a whole grouped choice off, including when a different member now appears first.
  This can only narrow the fresh selection. A stable target ID suppresses that location even when a file was replaced or the old
  comparison is missing. No old approval, block override or positive selection travels to a new scan. Exclusions stay in memory
  for this review only, including across filters and repeated scans.
- A missing comparison is explicit. A stale scan cannot supply a new selection. An older history refresh cannot install its plan
  over a newer review of the same operation. A missing inventory or partial registry search qualifies the comparison.
  An absent target means the new scan did not find it. This does not establish that it was deleted.

## Checks

From the repository root on Windows, with Node 24 and the [UI harness](ui.md) available, run the focused checks below.

```powershell
node --test tools/ui-harness/review.test.mjs
cargo test -p uni-core --lib review::
cargo test -p uni-core --test unblock
python -B tools/ui-harness/selftest.py review16selfsb review16applysb review16resetsb review16rightsself
python -B tools/ui-harness/selftest.py review16emptysb review16largesb review16latesb review16excludesb
python -B tools/ui-harness/selftest.py icons16sb sort16sb smallkeyssb keyssb panelnarrowsb mentrowsself unblocksb
```

- The fixtures include interleaved records, one mixed record, failed inventories, missing permission data, a stale timestamp,
  a delayed history read, changed identity, escaped names and bidirectional controls. The large fixture unchecks ten filtered
  rows out of 1,000, inspects the remaining 990 and checks every submitted ID. The empty fixture checks both directions of a rescan.
- Screenshot names include `review16sb`, `review16hiddensb`, `review16detailssb`, `review16mixedsb`, `review16rights`,
  `review16empty` and `review16diffsb`. Test at 1180 by 800, 900 by 620 and 720 by 496, including forced colors.
- A debug Tauri run with a fresh `UNIINSTALLER_SANDBOX` seed opened the read-only preview, ran the synthetic Sandbox Notes
  flow and found 28 candidates with 23 selected. Adding one fixture file in its logs directory changed that folder on F5.
  Only one seeded shortcut went to quarantine. Restore brought it back and a fresh scan found it. The seed was cleaned.
  This check covers the local store. Elevated execution and real vendor installers were outside this run.

## WebView2 measurements

The 1180 by 800 WebView2 159 harness used [the paired list experiment](plan-validation.md#list-sorting-experiment).
The reference comparator was taken from `bbe1913`. The new implementation reuses one Russian numeric `Intl.Collator`.
Both variants used the same updated renderer. Each size and run had 100 paired inputs. All rendered lists matched.
Another 72 comparisons per run covered both directions of all three sort keys, multilingual names, ties and missing values.

| Rows | Run | Full-result median, old / new (ms) | All-input p95, old / new (ms) |
| ---: | ---: | ---: | ---: |
| 500 | 1 | 30.05 / 18.70 | 32.8 / 24.5 |
| 500 | 2 | 28.50 / 18.50 | 33.2 / 23.0 |
| 2,000 | 1 | 133.70 / 81.30 | 158.9 / 105.2 |
| 2,000 | 2 | 150.65 / 89.35 | 168.2 / 109.8 |

These are synchronous input and layout times. The 2,000-row full-result median fell by 39.2% and 40.7%.
The proposed 100 ms p95 through paint remains open. Paint, native I/O and cold startup were outside the timer.

**Icons.** With an empty icon cache, render once, then resolve synthetic reads immediately, either all missing or one PNG
per four IDs. Count `[data-icon]` queries and visited elements. Time from return of `renderList` to the next timer tick.
Use five repetitions after warming up on 100 rows. The new queue indexes current tiles once per render and issues up to four
reads at a time. It discards stale responses and reuses a single result for the list and the detail panel.

| 2,000 rows | Elements visited, old / new | Old median (ms) | New medians, two runs (ms) |
| --- | ---: | ---: | ---: |
| All missing | 4,002,000 / 2,000 | 707.4 | 39.3 / 23.6 |
| One in four present | 4,376,250 / 2,000 | 1,058.6 | 41.1 / 34.2 |

The request count and image count were checked independently. The improvement is in callback work. The native icon reader
and the existing [session cache](shortcuts-gui.md) are unchanged.
