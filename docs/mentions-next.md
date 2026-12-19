# Registry mentions — next steps for roadmap 13b

Updated 2026-12-20. [Version 0.15.0](https://github.com/takeshilp/uniinstaller/releases/tag/v0.15.0) includes the reporting and sandbox work below.
Registry mentions on a real system remain read-only.
The [measuring protocol](mentions.md#measuring-protocol-before-any-removal-owner) and the owner's decision
remain prerequisites for system removal. The integrated sandbox review demonstrates how a change would work.

## Current state

| Stage | What is in the tree | How to verify |
| --- | --- | --- |
| S0 | Registry writes check the opened handle and refuse linked trees. | [Operation pitfalls](bugs-operations.md) and the registry tests |
| S1 | The review card hides denied-key counts. The CLI still reports them. | `mentionsself` |
| S2 | CSV and JSON predict eligibility, waiting and selection. Read-only measurements cover 57 confirmed folders on one machine. | [Rules and results](mentions.md#eligibility-measurements-mentions-remove-s2) |
| S3 | The seeded sandbox scans, reviews, revalidates, saves a backup and restores supported registry records. | `cargo test -p uni-core --test mention_rows --test mentions` |
| S4 | User and machine Environment stand-ins support individual list edits and restore after a later edit. | `cargo test -p uni-core --test mention_lists` |
| S5 | Integrated plans show registry and trace rows. System plans retain a separate report. | `python -X utf8 tools/ui-harness/selftest.py mentrowsself mentionsself` |
| S6 | The measurement worksheet, scope and outstanding decisions are recorded here. | `python -B docs/measure/test_mentions.py` |
| S7 | The native guest report distinguishes the machine views. A separate seed exercises nine changes and seven controls. | [Rule 49 and Windows Sandbox runs](lab-scenarios.md#registry-mentions-rule-49-registry-trail-mentionprobe) |

The review card can save its current report as a CSV. The desktop card and CLI are read-only sources for the following steps. A predicted tick, a saved report or an edited
worksheet cannot enable a system write. The seven lab scenarios and the pre-uninstall measurements supply no owner labels.

## Capture a trial

The owner runs real uninstalls. An agent can check an exported worksheet offline. Keep exports and worksheets in
a private folder outside the repository. They can contain account names, paths and registry data. Use the same build
for the application and CLI. The example uses PowerShell and Python 3.9 or later.

1. For phase 2 collect at least ten real uninstalls across at least two computers. Include NSIS, Inno, MSI,
   Squirrel/Electron and Steam, suites and shared parents. Keep a separate computer for phase 3.
2. While the review is open, **before applying any cleanup**, expand "Упоминания в реестре". Wait for the search
   to finish, press **Сохранить CSV…** and choose a private local folder. The notification names the new file.
   The name contains the operation id, save time in milliseconds and report number within the process.
   Copy that file's path into `$sample`. Replace the example machine, program, installer and rules aliases.
   Use one stable alias per program across computers and versions. Use a build identifier such as the source
   commit for `--rules`. Add `--suite` for a suite member.

```powershell
$sample = 'D:\Private\mentions\mentions-op-123456789-1795000100000-1.csv'
python -B docs/measure/mentions.py prepare $sample --blind --phase 2 --machine pc1 --program product1 --installer msi --rules build1 --suite
```

   The window saves the displayed search in UTF-8 with a byte order mark. The CSV includes all retained rows,
   even beyond the 50 displayed in a section, and the denied-key count. An empty search is valid. A partial
   report is useful for diagnosis but fails the worksheet checks for a cut or dropped rows. A skipped search
   has no export. If the operation, plan or search has changed, reopen the current review or use "Проверить снова".
   The writer creates a new file without replacing an earlier one. A crash can leave a `.tmp` file. Use only a
   completed `.csv` for a trial.

   Alternatively, find the operation id with `uni history` and use the CLI from this build while still in review.
   It performs a **new** search. Use only one export per operation. Set `$sample` to a fresh name, then run
   the same `prepare` command after the export succeeds.

```powershell
$sample = 'D:\Private\mentions\trial01.csv'
if (Test-Path -LiteralPath $sample) { throw 'Choose a new trial name' }
uni mentions op-123456789 --csv > $sample
if ($LASTEXITCODE) { throw 'The export failed' }
```

3. The tool creates a matching `.labels.csv` beside the original. The recommended `--blind` mode leaves
   the predicted group, offer and selection out of the worksheet. A row number distinguishes otherwise identical
   records. The header includes a SHA-256 digest of the original file, including the predictions and counters.
   Keep the original unchanged. A worksheet prepared without `--blind` keeps the old layout and remains readable.
4. Open the worksheet as comma-delimited text. Preserve the two lines identifying the trial and the column names
   on line three. Fill only the first column from line four down. Keep the row order and all captured cells unchanged.
   Use UTF-8 or UTF-16 with a byte order mark. A complete report with no hits still records a trial and contributes
   no units.
5. Keep each export and its worksheet together in a dedicated folder. Use `status` while labelling. It validates
   pairs, accepts unfinished labels and prints worksheet line numbers (including the three header lines) to revisit.
   A range like `6-8` means the three rows in the spreadsheet, not the numbers inside the `row` column.
   No registry key, value text or prediction is printed. Exit 1 means labels are missing, 2 means invalid input,
   and 0 means every label is present. Use `check` for the separate measurement criteria.

```powershell
python -B docs/measure/mentions.py status D:\Private\mentions
python -B docs/measure/mentions.py check D:\Private\mentions
```

| Label | Meaning |
| --- | --- |
| O | The program owns the whole record and it is safe to remove as one unit. |
| S | Only one entry in a shared list or blob belongs to the program. |
| W | Windows recorded the program. |
| H | Another program or a user history refers to the path. |
| L | Something still installed owns the record. |
| F | False match. |
| U | Unknown. This counts against the estimate. |

Label all groups independently of the predictions. Record the reason for every F, L and U in the private trial notes.
Fix and test those cases before freezing the rules. Repeat phase 2 measurements on the frozen build where needed.
For phase 3 use `--phase 3` with the frozen rules and at least five more uninstalls, including a suite, on the separate
computer. Never tune on these examples and reuse them as a held-out test.

## Interpret the results

- The window and CLI check the manifest again before export. The operation must still be awaiting review with the same plan,
  the entry recorded as gone, a recorded native run and no applied items. A preview, seeded sandbox, lab session,
  forced pick, missing uninstaller, incomplete inventory or stale plan cannot qualify. The script also checks for
  missing rows, a cut, missing user roots, errors, incomplete spellings or a skipped walk.
- The script checks worksheet integrity against the raw data, requires unique operation ids, and rejects mixing
  phase 3 versions or using a phase 2 computer again in phase 3. A blind worksheet also detects changes to
  the original export, including fields hidden from the reviewer. It cannot authenticate aliases, edits to both files,
  capture time or the owner's judgement. Exclude laboratory, historical and simulated data even if the labels look valid.
- The decision uses the `program` group on the frozen rules. A unit combines the program, hive, view and the first
  three registry path components, case-insensitively. Several rows give one unit. Only all-O units count as O.
  For reporting, the worst label wins in the order F, L, U, H, W, S, O. Repeating the same unit cannot increase its weight.
  Old calibration trials remain visible in coverage counts. Their units stay out of the frozen estimate.
- Check the two-sided Wilson 95% lower bound (at least 0.90), ten or more contributing programs, at most 20% of
  units per program, no F or L program units on the held-out computer, median at most 2,000 ms and no deadline cut.
  The report also counts every F, L and U row across all groups for investigation. A flagged calibration row on
  the same rules as the held-out test leaves an open issue.
  Inspect denied keys, large skipped values and dropped path spellings separately in the raw exports. Confirm installer diversity,
  shared parents and fixes for every calibration issue manually.
- For `check`, exit 2 means invalid or incomplete inputs. Exit 1 means a quantitative condition is open. Exit 0 means the
  automated checks passed. All outcomes leave the product unchanged.

## Before changing system behavior

1. Record the owner's decision and the measured scope in [the safety rules](safety.md). The existing protocol
   excludes automatic selection, shared lists, binary records, other owners and installer records. Windows traces
   require their own exact rules. The sandbox exercises a wider range, including list edits.
2. For each approved shape prove live ownership, exact identity, link handling, view mapping, permissions,
   interrupted writes, restore and recovery in Windows Sandbox. Check compatibility of backups and old plans,
   which may still require the report card. Recheck real split-token behavior with the owner.
3. Re-run the affected scenarios after any change. Before a release run the full [lab](lab.md), workspace tests,
   Clippy and the [manual checks](manual-checks.md). Versioning, signing, publication and merging remain separate decisions.
