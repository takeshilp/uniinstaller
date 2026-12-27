# Ubisoft Connect PC game observations

**Information only for every real case.** J1-03, 2026-12-27. The sources below describe user actions.
They do not establish which process handles a request, how the client reports cancellation, when a
registration changes or how to identify the end of removal for a specific client build. Cold and running
client timings are **unmeasured**. No game, client, URI or user profile was opened.

## Public evidence and limits

| Source | What can be observed | Limit on interpretation |
| --- | --- | --- |
| [Ubisoft Help 000060777](https://www.ubisoft.com/en-gb/help/connectivity-and-performance/article/uninstalling-a-game-in-ubisoft-connect-pc/000060777?origin=middle) | The user can request removal from the game library or Windows. Local saves remain. | The article documents no completion receipt. Saves must stay outside the removal decision. |
| [Ubisoft Help 000061584](https://www.ubisoft.com/en-us/help/purchases-and-rewards/article/hiding-your-games-in-ubisoft-connect-pc/000061584) | The user can hide a game tile and show it again. | A missing tile cannot establish a change to the installation. |
| [Ubisoft Help 000063991](https://www.ubisoft.com/en-ca/help/connectivity-and-performance/article/finding-the-installation-location-for-your-ubisoft-game/000063991) | The client shows the installation directory and can locate files installed through Steam or Epic. | A folder alone cannot identify the managing client or exclude another library. |
| [Ubisoft Help 000062360](https://www.ubisoft.com/en-us/help/assassins-creed-valhalla/purchases-and-rewards/article/contents-of-assassin-s-creed-valhalla-editions/000062360) | Multiple editions of one title include the same base game. | Matching the title cannot distinguish editions. The article establishes no local ID mapping. |
| [Ubisoft Help 000096648](https://www.ubisoft.com/en-us/help/connectivity-and-performance/article/troubleshooting-login-issues-for-ubisoft-connect-pc/000096648) | Without internet access the client can start offline with reduced functionality. | Loss of contact proves neither cancellation nor removal. |
| [All Things How, Ubisoft section, 2024-12-01](https://allthings.how/how-to-move-games-to-another-drive-in-windows-11/) | An independent guide describes moving files, using the uninstall action and locating those files again. | This motivates a move control. It supplies no versioned process trace or timing guarantee. |

The Ubisoft rows use indexed English help text. Direct text retrieval returned no article body.
The [Steam reference](launchers.md) combines a specific game's presence across libraries with a
separate folder check. [The Steam wait](../crates/core/src/native.rs) can outlive a short-lived
request process. Its [library rules](../crates/core/src/launcher.rs), timings and elevated cold-start
refusal are Steam-specific. The [running](../lab/scenarios/steam-handoff.json) and
[cold](../lab/scenarios/steam-cold.json) fixtures establish no Ubisoft behavior.

## Replay rules for J1-05

Each [schema 1](launcher-evidence.md) case starts a fresh observation. In this set, `game-31` and
`game-32` denote editions A and B of one fictional title. `lib-31` and `lib-32` are independent locations.
`fixture-1` and `fixture-2` are invented client builds. Never join cases, even with identical labels.
A different build, edition or installation requires fresh evidence. Keep the requested library fixed
while watching for conflicting listings elsewhere. No local label establishes ownership on a real PC.

Each state below has one synthetic source. Every `ms` is a relative test clock reading from the start
of that case. An omitted signal is unobserved. Neither silence nor elapsed time supplies it.
Use event order and test time only. Keep `expected` out of the replay function.

| Event | Synthetic source | Replay decision |
| --- | --- | --- |
| `listed` | Installation inventory | Establish the initial location. A duplicate target or a new listing blocks success. |
| `request` | Test observer | Begin waiting for this unique target. Delivery and acceptance remain unproved. |
| `childExit` | Process observer | Keep waiting even if the request process exits immediately. |
| `inProgress` | Client activity simulator | Keep waiting and invalidate any earlier disappearance. |
| `cancelled` | Explicit simulated user decision | Report cancellation. Stopping observation alone cannot generate this event. |
| `moving`, `missing` | Transfer observer, old-location probe respectively | A move plus a destination listing supports `moved`. Absence alone leaves the result unknown. |
| `registrationGone` | Independent installation registration fixture | Record provisional disappearance only after the request in its library. |
| `stable` | Separate folder observer | Only a later, matching observation can corroborate disappearance in a synthetic positive control. A quiet folder can still contain files. |
| `unreadable`, `timeout` | Failed observation channel, test clock respectively | End with `unknown`. Later folder stability cannot repair the gap. Never stop the client. |

Only the two positive controls inject both independent signals without a conflict. A move, a fresh listing,
an incomplete read or a deadline blocks completion. Wrong order and duplicate events cannot create a
missing signal. The checker can only validate the annotation. For a real transition we still need
independently verified ownership, coverage of other libraries and an observable result tied to the exact
request and client build. None is established here. Do not dispatch, scan leftovers or advance a queue.

## Synthetic controls

| Case | What the test isolates | Expected in replay |
| --- | --- | --- |
| `sample-301` | Cold start in the first library. No process exit is observed. | `complete` only at 4390 ms |
| `sample-302` | Same edition in the second library, running client. An early exit precedes work. | `complete` only at 5090 ms |
| `sample-303` | Explicit refusal after exit. No registration or folder confirmation. | `cancelled` |
| `sample-304` | Transfer already under way. The destination lists the game. | `moved` |
| `sample-305` | New installation in another library before the old folder settles. No move signal. | `stillListed` |
| `sample-306` | Reinstallation in the original library invalidates the old disappearance. | `stillListed` |
| `sample-307` | Simultaneous listings. No unique request target. | `stillListed` |
| `sample-308` | Offline observer loses its source after the old location goes missing. | `unknown` |
| `sample-309` | Activity stalls until the deadline. No disappearance or folder confirmation. | `unknown` |
| `sample-310` | Same title, different edition. Only exit and absence follow the request. | `unknown` |
| `sample-311` | Changed client build. Folder stability with no registration evidence. | `unknown` |
| `sample-312` | Running client loses contact after disappearance. The folder still settles. | `unknown` |

```json
[
  {
    "schema": 1, "case": "sample-301", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-31", "expected": "complete",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 860, "library": "lib-31", "state": "inProgress"},
      {"ms": 3090, "library": "lib-31", "state": "registrationGone"},
      {"ms": 4390, "library": "lib-31", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-302", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "complete",
    "events": [
      {"ms": 0, "library": "lib-32", "state": "listed"},
      {"ms": 40, "library": "lib-32", "state": "request"},
      {"ms": 47, "library": "lib-32", "state": "childExit"},
      {"ms": 65, "library": "lib-32", "state": "inProgress"},
      {"ms": 2230, "library": "lib-32", "state": "registrationGone"},
      {"ms": 5090, "library": "lib-32", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-303", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "cancelled",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 47, "library": "lib-31", "state": "childExit"},
      {"ms": 570, "library": "lib-31", "state": "cancelled"},
      {"ms": 680, "library": "lib-31", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-304", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "moved",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 35, "library": "lib-31", "state": "moving"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 91, "library": "lib-31", "state": "registrationGone"},
      {"ms": 112, "library": "lib-31", "state": "missing"},
      {"ms": 2150, "library": "lib-32", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-305", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 47, "library": "lib-31", "state": "childExit"},
      {"ms": 185, "library": "lib-31", "state": "registrationGone"},
      {"ms": 210, "library": "lib-32", "state": "listed"},
      {"ms": 490, "library": "lib-31", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-306", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 185, "library": "lib-31", "state": "registrationGone"},
      {"ms": 250, "library": "lib-31", "state": "listed"},
      {"ms": 490, "library": "lib-31", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-307", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-31", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 0, "library": "lib-32", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-308", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "offline", "game": "game-31", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 47, "library": "lib-31", "state": "childExit"},
      {"ms": 134, "library": "lib-31", "state": "missing"},
      {"ms": 160, "library": "lib-31", "state": "unreadable"},
      {"ms": 8200, "library": "lib-31", "state": "timeout"}
    ]
  },
  {
    "schema": 1, "case": "sample-309", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 47, "library": "lib-31", "state": "childExit"},
      {"ms": 81, "library": "lib-31", "state": "inProgress"},
      {"ms": 4180, "library": "lib-31", "state": "inProgress"},
      {"ms": 8200, "library": "lib-31", "state": "timeout"}
    ]
  },
  {
    "schema": 1, "case": "sample-310", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-32", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 47, "library": "lib-31", "state": "childExit"},
      {"ms": 540, "library": "lib-31", "state": "missing"}
    ]
  },
  {
    "schema": 1, "case": "sample-311", "provider": "ubisoft", "clientVersion": "fixture-2",
    "origin": "synthetic", "mode": "cold", "game": "game-31", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 4390, "library": "lib-31", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-312", "provider": "ubisoft", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-31", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-31", "state": "listed"},
      {"ms": 40, "library": "lib-31", "state": "request"},
      {"ms": 185, "library": "lib-31", "state": "registrationGone"},
      {"ms": 210, "library": "lib-31", "state": "unreadable"},
      {"ms": 490, "library": "lib-31", "state": "stable"}
    ]
  }
]
```

## Offline validation

Run this from the repository root in PowerShell. It checks the packet and each case individually with
the [J1-01 validator](../tools/launcher-evidence/check.py). All ten negative controls must also reject
a forged `complete` annotation. Replay accuracy is a separate check in J1-05.

```powershell
@'
import json
import runpy
from pathlib import Path

schema = runpy.run_path("tools/launcher-evidence/check.py")
doc = Path("docs/launcher-ubisoft.md").read_text(encoding="utf-8")
packet = doc.split("```json\n", 1)[1].split("\n```", 1)[0].encode()
assert schema["check"](packet) == 12
rejected = 0
for case in json.loads(packet):
    assert schema["check"](json.dumps(case).encode()) == 1
    if case["expected"] != "complete":
        try:
            schema["check"](json.dumps(dict(case, expected="complete")).encode())
        except schema["Invalid"] as error:
            assert str(error).endswith(".expected")
            rejected += 1
assert rejected == 10
print("12 valid cases, 10 false completion annotations rejected")
'@ | python -B -
```
