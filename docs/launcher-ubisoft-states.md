# Ubisoft Connect wait replay

**Keep real clients information-only.** The [accepted observations](launcher-ubisoft.md)
contain invented identities, builds, signals and clock readings. They support testing a rule for a model.
They supply no verified way to observe a real client's registration, prove which installation it owns or
determine that removal has finished. Do not start a client, scan leftovers or advance a batch from this result.

## Reproduce the controls

Run from the checkout with Python 3.8 or later. No game, account or system clock is needed.

```powershell
python -B tools/launcher-evidence/ubisoft_states.py
python -B -m unittest discover -s tools/launcher-evidence -p 'test_ubisoft_states.py'
```

The [runner](../tools/launcher-evidence/ubisoft_states.py) reads the JSON block from the
[original control packet](launcher-ubisoft.md#synthetic-controls) and validates it through the
[schema 1 checker](../tools/launcher-evidence/check.py). It prints the final state of each case and
returns a nonzero exit code on mismatches or premature completions. No second fixture copy is needed.

## Observation boundary

`replay(events, now_ms, stopped=False)` accepts one sequence and a caller-supplied test clock. It
does not receive the author's expected answer. Events after the clock are invisible to the state
machine. The packet must still have valid ordering and fields. Readings are integer milliseconds
from 0 to 86,400,000. The [observation format](launcher-evidence.md) permits ties. Corroboration
requires strictly later observations for the request, registration loss and folder stability.

`observe(case, now_ms, client_version=..., game=...)` adds the identity boundary for a validated case.
Each case starts fresh. Never splice events across attempts, builds, editions or installations.
A changed client version or game label returns `unknown`. Other providers and nonsynthetic records
return `informationOnly`. Only cold and running fixtures can model completion. A local label or an
author's annotation cannot authenticate the owner of an installation.

## Transitions

| Visible evidence at the test clock | Result and reason |
| --- | --- |
| No events | `unknown`. Silence carries no evidence. |
| First listing of one game | `stillListed`. Keep that library fixed for the attempt. |
| One later request in that library | `waiting`. Delivery remains unproved. |
| Request process exits | Keep waiting. No completion or restart follows from the exit. |
| Further activity | Wait again. Discard provisional disappearance and require fresh evidence. |
| Registration disappears after the request | `waiting`. The folder observer has yet to confirm stability. |
| A later independent stable-folder observation in that library | `complete` in the synthetic model only, absent any conflicting evidence. |
| Explicit cancellation after the request | `cancelled`. A subsequent listing in the same library is consistent with the decision. |
| Observer stops waiting | `stopped`. No client cancellation, process stop or completion is implied. |
| Movement and a destination listing | `moved`. A transfer without the new listing stays `unknown`. |
| Duplicate target, reinstallation or fresh listing without a move | `stillListed`. A later quiet reading at the old location cannot clear this conflict. |
| Missing location, unreadable source, timeout or unsupported stability claim | `unknown`. Time alone cannot recover the missing proof. |
| Wrong library for a request or its signals, repeated request or impossible order | `invalid` or `unknown`. Malformed fields and backwards time raise a validation error. |

Exact adjacent repeats of an observer reading add no evidence. A repeated request can be another
attempt and a repeated listing can mean another target. Neither is silently merged. A renewed
`inProgress` before stability invalidates `registrationGone`. Only a new registration loss followed
by a later `stable` can confirm that attempt. Activity after an apparent completion makes it uncertain.
No Steam polling interval or settling timeout is imported.

## Results and disputed cases

The [eight offline tests](../tools/launcher-evidence/test_ubisoft_states.py) cover all 12 cases and
59 events. Both positive controls completed at their final corroborating observation. The ten negative
controls and 47 nonempty proper prefixes yielded **zero premature completions**.

| Case | Manual comparison against the fictional clock |
| --- | --- |
| 301 | A cold client loses registration at 3,090 ms. At 4,389 ms the observer still waits. Only the 4,390 ms stability reading completes the model. |
| 302 | An exit at 47 ms, activity at 65 ms and disappearance at 2,230 ms still need the independent reading at 5,090 ms. |
| 303 | Stopping observation at 569 ms is distinct from explicit cancellation at 570 ms. The listing at 680 ms agrees with cancellation. |
| 304 | Movement began at 35 ms. The missing old location at 112 ms is insufficient. A different library lists the game at 2,150 ms. |
| 305–307 | Another installation, a renewed listing at the original location and two simultaneous targets all leave the game listed. |
| 308–310 | Offline loss, stalled activity and absence for a different edition all end unknown. |
| 311–312 | Stability on another build cannot borrow the previous registration loss. A read failure between loss and stability also prevents confirmation. |

Each event was repeated once in place across 59 trials. No negative control became a completion.
The tests also assign increasing times to all permutations of the minimal four signals and the
five- and six-event positive controls. Only four of 864 orders preserve the requirements. The
minimal and five-event cases each admit one order. In the six-event case, progress and child
exit can trade places between the request and loss of registration. The other 860 orders yield
`invalid` or `unknown`.

Two additional manual controls caught classification errors in the first model. A lone `missing`
observation provides insufficient evidence, so it returns `unknown`. During a move the old folder
can settle before the destination listing. Treating that stability reading as terminal hid the
destination. The replay now leaves the result unknown until the new library lists the game,
then returns `moved`. Both sequences have regression assertions.

Before reconsidering real integration, require independently approved, version-specific guest evidence
of the request, ownership across all libraries, cancellation, completion and preservation of saves.
Withdrawing this standalone model and its verdict leaves the original observations and the
[existing launcher implementation](launchers.md) unchanged.
