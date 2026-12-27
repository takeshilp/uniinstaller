# EA app inventory comparison

## Scope and input

Run the [report](../tools/launcher-evidence/ea_cases.py) from the repository root with Python 3.8 or later.
It reads the [twelve fictional timelines](launcher-ea.md#reproducible-timelines) and checks the whole
array against [schema 1](launcher-evidence.md). No local game data or external input is needed.

```powershell
python -B tools/launcher-evidence/ea_cases.py
python -B -m unittest discover -s tools/launcher-evidence -p 'test_ea_cases.py'
```

The [comparison table](launcher-ea.md#anonymized-comparison) supplies the external controls. A sample
selects a game alias and independent Windows observation. The game must agree with the alias.
Only the fictional build `example-1` is covered. The model uses the timeline, never the author's
`expected` annotation, to judge the listing. It cannot infer an identity from a title.

## Comparison with ordinary inventory

Windows [inventory](../crates/core/src/inventory.rs) groups registrations by name, version,
uninstall string and location. The fixture starts after that step. `entry-1` and `entry-2` represent
separate registrations with distinct relative directories in one library. The labels `absent`,
`gone` and `unknown` distinguish no independent entry, loss of a previous entry and missing information.
The reference never constructs an uninstall string or modifies this inventory.

| Samples | Interpretation |
| --- | --- |
| 501, 502 | Two edition aliases with a common display label match separate registrations. Keep both. |
| 503 | The add-on has its own alias, its parent and a shared directory. It contributes no independent registration or folder ownership. |
| 504, 505, 507 | Offline, unreadable during update or missing listing. The Windows entry remains visible. |
| 506, 510 | A witnessed move leaves the old location stale. Two listings without a witnessed move conflict. Neither chooses a target. |
| 508, 509, 512 | A timeout after requester exit, a lost registration and unavailable inventory each leave the result unknown. |
| 511 | Cancellation leaves the registration intact. |

## Boundaries and regression checks

The [tests](../tools/launcher-evidence/test_ea_cases.py) vary order, duplicate each sample, omit each
sample and change every client version. The original packet must have unique case IDs. When combining
already checked observations, identical repeats count once. Conflicting copies of one sample lose
their binding. Independent histories of the same game remain separate. Removing the add-on listing
does not affect its parent. The report exposes only a sample, desktop comparison, result and reason.

## Recommendations

**List.** Keep the independently verified Windows entries. The two positive edition comparisons and
the add-on relationship describe synthetic controls only. There is no evidence for a new EA source
or for assigning a shared root, client, cache or save directory to a game.

**Request.** Keep the existing desktop checks and the [Steam-specific flow](launchers.md) unchanged.
None of the twelve histories confirms removal. A supported hand-off tied to a client version and an
independent end signal would need separate evidence and review before any new action could be offered.
Withdrawing this reference leaves the original EA observations and application unchanged.
