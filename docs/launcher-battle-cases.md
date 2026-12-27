# Battle.net branch and library comparison

## Replay the fixture

Run the [report](../tools/launcher-evidence/battle_cases.py) from the repository root with Python 3.8
or later. Only the [fifteen invented observations](launcher-battle.md#synthetic-controls-for-j3-04)
are read. The tool has no game database reader, installer, account access or command input.

```powershell
python -B tools/launcher-evidence/battle_cases.py
python -B -m unittest discover -s tools/launcher-evidence -p 'test_battle_cases.py'
```

[Schema 1](launcher-evidence.md) applies before classification. This excerpt has tighter limits of
8 KiB, 16 cases and 64 events, with only the documented synthetic labels. Case IDs are unique.
Each timeline starts fresh. The author's `expected` field plays no part in the replay.

## Identity and shared controls

For `fixture-1` the key is the branch (`game-71` live or `game-72` test) together with its library
(`lib-71` or `lib-72` on different simulated drives). `lastListed` records the last relative time
observed for each key. It is historical evidence. A display title, build or region supplies no new key.
Examples 701 and 710 share the same key across regions. Example 703 preserves both locations.

Only 701 with 702 and 713 with 714 share an initial tree. The control branch must remain listed in
the same library and client mode from the start through the final observation. A listing, one request,
optional requester exit, independent registration loss and later private stability must occur in that
order at distinct times within one library. Only 702 (test) and 713 (live) complete at 90 ms in the
simulation. Each `protected` branch represents its registration and private location. The other branch,
common directory, assets, saves and settings always survive. An incomplete pair retains both branches.

## Errors and withheld conclusions

| Observation | Result and reason |
| --- | --- |
| 703, two drives | Still listed in both. The model cannot select an installation. |
| 704, observed transfer | Moved only after an explicit transfer, loss of the source listing and a later listing on the other drive. |
| 705, missing source and disconnected drive | Unknown. Retain the old listing time. The second library could still contain the game. |
| 706, unfinished update | Unknown. A timeout cannot settle an update. |
| 707, damaged record | Unknown. Missing evidence cannot establish an empty library. |
| 708, unsupported version | Unknown before interpreting events. No branch or location is inferred from this version. |
| 709, requester exits and listing vanishes | Unknown. Independent registration loss and private stability are missing. |
| 711, explicit cancellation | Cancelled. The later listing remains visible. |
| 712, delayed stability after a fresh listing | Still listed. The earlier request cannot finish on stale evidence. |
| 715, offline | Cached listing only. Physical presence is unknown. |
| Replayed event, conflicting order or missing control | An exact repeated event adds nothing. Backward time fails validation. A tie cannot prove completion. A failed control preserves both branches. |

The [tests](../tools/launcher-evidence/test_battle_cases.py) replay both directions, duplicate all
44 individual events in turn and check missing and contradictory evidence. The report grants no
ownership of a shared location. Withdrawing it leaves the original observations intact.

## Source decision and guest requirements

Keep the existing list and [launcher handling](launchers.md) unchanged. The public evidence supplies
no verified mapping for a real client build. Limit an indistinguishable family to information alone.
Leave the reader and request route disabled. The two simulated completions establish no real result.

Before a guest pilot, obtain approval for one client version, a redacted version-specific mapping
to independently identified physical roots, a supported request route and an independent completion
signal. In a disposable guest, preserve the other branch and shared controls in both directions.
Include cold and running clients, moves, cancellation, offline and incomplete reads, redirection,
other profiles and save controls. Require independent review of the exact evidence and all cells in
the [pilot matrix](launcher-pilot.md#trust-boundary) before recommending a route. A self-declared
lab origin or a passing simulation supplies no approval.
