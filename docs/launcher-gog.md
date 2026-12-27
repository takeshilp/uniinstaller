# GOG games and the desktop uninstaller

Decision on 2026-12-27. Keep the existing desktop route for an independently registered uninstaller.
A request sent to Galaxy has no confirmed completion signal here. Do not add a Galaxy adapter or apply
the Steam wait to either route. The client itself, adjacent games, shared folders, DLC and saves are outside
the game's inferred scope.

## What the sources establish

| Evidence | Supported observation | Missing observation |
| --- | --- | --- |
| [innoextract's installer survey](https://constexpr.org/innoextract/) | Historical GOG Windows installers include Inno 5.2.3 and 5.5.0 families and multiple payload layouts | An installer family does not identify a live uninstaller, prove ownership or cover every release |
| [Playnite's GOG implementation](https://github.com/JosefNemec/PlayniteExtensions/blob/1fc6fa5e0c94b817dea430bf9839653cace97649/source/Libraries/GogLibrary/GogGameController.cs) | A third-party controller checks for a game-local uninstaller and separately polls its inventory for disappearance of the game ID | Its polling interval is an implementation choice. No child trace, settled directory or guarantee from Galaxy |
| [GOG support, Galaxy error E15](https://support.gog.com/hc/en-us/articles/360013667957-GOG-GALAXY-Uninstall-failed-E15-There-was-a-problem-with-uninstalling-the-game?product=gog) | A client-initiated removal can fail. The guidance distinguishes the game's own uninstaller and a later check of the installed list | No client build, authoritative machine interface, exact request identity or measured completion time |
| [GOG support, DLC](https://support.gog.com/hc/en-us/articles/4411524216977-How-do-I-install-my-DLC) | Galaxy can include add-ons with the game | A common root cannot distinguish all owners |

These public observations do not contain a complete before-and-after recording for a named client build.
The client version, process ancestry, registration timestamps and filesystem stabilization times on real machines
are **unmeasured** for both methods. No game, account or local client was opened. The examples below use invented
versions, relative milliseconds and aliases. Their timing must never set a production threshold.

## Controlled comparison

| Case | Registration and initiator | Process and inventory observations | Decision |
| --- | --- | --- | --- |
| [sample-001](../tools/launcher-evidence/synthetic.json) | Standalone desktop entry, user request at 40 | Child exits at 500, entry gone at 550, stable observation at 2700 | Complete only in the model. Exercise the normal tree wait and separate registration check |
| [sample-003](../tools/launcher-evidence/synthetic.json) | Running client, request at 30 | Cancellation at 480, still listed at 600 | Cancelled. Do not infer completion from an earlier process exit |
| sample-101 | Desktop entry, storage unavailable | Read fails after the request, no confirmed disappearance | Unknown. A missing volume cannot justify a cleanup |
| sample-102 | Running client, a separate request process | Request process exits, library still lists the game, observation times out | Unknown. The existing tree cannot follow work delegated to an unrelated process |
| sample-103 | Standalone entry, user cancels | Same registration visible after cancellation | Cancelled. Keep the entry and payload |

```json
[
  {
    "schema": 1, "case": "sample-101", "provider": "gog", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "standalone", "game": "game-01",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 30, "library": "lib-01", "state": "request"},
      {"ms": 110, "library": "lib-01", "state": "unreadable"}
    ],
    "expected": "unknown"
  },
  {
    "schema": 1, "case": "sample-102", "provider": "gog", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "running", "game": "game-01",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 30, "library": "lib-01", "state": "request"},
      {"ms": 80, "library": "lib-01", "state": "childExit"},
      {"ms": 160, "library": "lib-01", "state": "listed"},
      {"ms": 4500, "library": "lib-01", "state": "timeout"}
    ],
    "expected": "unknown"
  },
  {
    "schema": 1, "case": "sample-103", "provider": "gog", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "standalone", "game": "game-01",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 30, "library": "lib-01", "state": "request"},
      {"ms": 300, "library": "lib-01", "state": "cancelled"},
      {"ms": 360, "library": "lib-01", "state": "listed"}
    ],
    "expected": "cancelled"
  }
]
```

Check the array with [schema 1](launcher-evidence.md). Hide the expected outcomes for a second pass.
Treat cancellation as a refusal, failed reads and timeouts as unknown. Only the standalone positive control
has a request followed by a lost registration and independently settled location in the same library.
This classification checks the examples and grants no permission to act.

## Implementation boundary

[Command parsing](../crates/core/src/command.rs) requires an actual desktop command and accessible executable.
[Tree waiting](../crates/core/src/native.rs) follows observed children and checks once more after the last exit.
[Inno records](inno.md) are bounded evidence subject to the normal safeguards. Neither a name nor an Inno-shaped
registration identifies a game. The [existing launcher detector](../crates/core/src/launcher.rs) is Steam-specific.

Exercise the fast parent, long-lived child, cancellation and lost-storage cases on disposable objects.
A real Galaxy adaptation needs approved examples recording client build, distribution method, matching game,
edition, library and desktop entry, an observable supported request, observed hand-off, cancellation, inaccessible
volume, move and reinstallation. Repeat the evidence review when the client or installer format changes.
Until then the ordinary independently verified entry is the only supported route.
