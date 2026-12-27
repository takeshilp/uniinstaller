# Battle.net game evidence and controls

**J3-02-r1, 2026-12-27. Information only.** No client build has a verified mapping from family,
branch and region to a physical installation. No reviewed source proves a supported programmatic
removal request or a completion signal for that exact installation. Keep the system reader and all
actions disabled. No client file, profile, account or game was opened.

## Public evidence

| Source | Supported observation | What remains unknown |
| --- | --- | --- |
| [Blizzard's Diablo IV test guide](https://news.blizzard.com/en-us/article/24259077/the-3-1-ptr-what-you-need-to-know) | The app offers the Public Test Realm through a game version selector and can install a test client. | The selector gives no local identity, ownership rule or uninstall receipt. |
| [Blizzard's Heroes of the Storm region guide](https://news.blizzard.com/en-us/article/19162954/global-play-has-arrived-to-heroes-of-the-storm) | Users can switch regions. Patch levels may differ between regions. | Region and build alone cannot identify a separate copy. These instructions are specific to this game. |
| [Playnite inventory](https://github.com/JosefNemec/PlayniteExtensions/blob/886468f65724e6fd104f3a09847a17ba57cfb430/source/Libraries/BattleNetLibrary/BattleNetLibrary.cs#L63-L179) and [its record model](https://github.com/JosefNemec/PlayniteExtensions/blob/886468f65724e6fd104f3a09847a17ba57cfb430/source/Libraries/BattleNetLibrary/BattleNetGames.cs#L12-L28) | The Windows importer consults desktop registrations and uses a product database as a fallback. One path skips Test and Beta labels. It keeps the first result per product. | A missing branch or second location may reflect the importer's own filtering. A database entry may describe the launcher itself. |
| [Playnite uninstaller controller](https://github.com/JosefNemec/PlayniteExtensions/blob/886468f65724e6fd104f3a09847a17ba57cfb430/source/Libraries/BattleNetLibrary/BattleNetGameController.cs#L108-L145) | It looks up a desktop entry and polls for its disappearance. An initially missing entry can also produce a completion notification. | This is third-party behavior. It proves neither request acceptance nor settled files, cancellation or full library coverage. |
| [Lutris record model](https://github.com/lutris/lutris/blob/45899dc949ec19a12a4426c8e080c65406f525d7/lutris/util/battlenet/product_db.py#L26-L80) and [service](https://github.com/lutris/lutris/blob/45899dc949ec19a12a4426c8e080c65406f525d7/lutris/services/battlenet.py#L289-L309) | An independent importer distinguishes an installation label, product code, path and cached state. It takes the region from a client component and indexes products by code. | A later record can replace another with that code. A cached installed or playable flag gives no proof of exclusive ownership or completion. |

The [roadmap's product.db hypothesis](launchers.md) remains **unverified**. Both third-party projects
interpret some data as Protocol Buffers. Their models overlap on identifiers and location, but neither
supplies a vendor contract, a tested version range for this project or an authoritative game inventory.
The evidence above covers public documentation and source code only. No raw database extract is required
or approved. Do not copy a decoder, modify the database or resolve records by matching display names.

## Distinguishing installations

| Observation | Identity conclusion | Request and completion |
| --- | --- | --- |
| One family with live and test versions | Keep separate branch labels. Without a trusted distinction, describe only the family. | Neither branch has a verified external hand-off or completion signal. |
| Region changes while the location stays fixed | Treat region as context. Never manufacture a second installation from it. | A change of region cannot complete a request. |
| Same branch in two libraries | Preserve both candidate locations. A product ID cannot select one. | No unique target. A remaining listing rules out family-wide disappearance. |
| Several branches use a common root | Separate branch registrations from the shared contents. Even a verified branch would not own the root. | Keep every other branch, common assets, saves and settings. |
| Old drive missing, new location visible | A move requires an independent transfer observation and a matching destination. Otherwise retain conflicting evidence. | A missing source path has no completion meaning. |
| Offline, updating, damaged, locked or unknown version | Retain last supported facts with their age. Show incomplete or unsupported evidence rather than a verified empty library. | Do not dispatch, infer cancellation, start cleanup or advance a queue. |

[Steam's wait](../crates/core/src/launcher.rs) is a control for a different client. Its timings and
registration rules cannot be applied to Battle.net. A future study would need independent local roots,
verified volume and directory identities and protection against redirection at open time
([path checks](../crates/core/src/paths.rs)). Preserve the [other-profile rules](profiles.md) and
the [existing shared-folder safeguards](lookalike-names.md) even when a registration disappears.

## Synthetic controls for J3-04

The [schema 1](launcher-evidence.md) block contains only fictional observations. Both branches share
one title and family. `game-71` denotes live and `game-72` denotes test. `lib-71` and `lib-72`
represent distinct libraries on different test volumes. These labels carry no real product identity.
Version `fixture-1` is understood only in this model. `fixture-2` deliberately has no supported mapping.

Use the branch and library together for fixture identity. Region is scenario context outside the JSON.
Start fresh for each case. Only the two explicitly paired controls below share a simulated initial tree.
Both branches use one common directory in `lib-71` and each has a separate registration and private
location. The participant named by `request` is the case's own branch. A final `stable` concerns
only that branch's private location. It gives no permission to touch the common directory.

| Case | Independent fixture evidence | Expected in the simulation |
| --- | --- | --- |
| `sample-701` + `sample-702` | Live remains listed while the test registration disappears and its private location settles. | Only test completes at 90 ms. Live and the shared directory survive. |
| `sample-703` | Two simultaneous listings of live on different drives. | Still listed, ambiguous location. |
| `sample-704` | Transfer signal and subsequent destination listing. | Moved, never completed. |
| `sample-705` | Missing old record, second drive unreadable. | Unknown. An inaccessible library cannot be counted as empty. |
| `sample-706` | Update still underway when observation ends. | Unknown. |
| `sample-707` | Damaged record prevents a reliable read. | Unknown, no actions. |
| `sample-708` | A plausible listing from an unsupported version. | Stop before interpreting its events. Unknown. |
| `sample-709` | Child exits, old listing missing, no corroboration. | Unknown. |
| `sample-710` | Same live branch and location as 701 in a different region. | Still listed. Region alone creates no new owner. |
| `sample-711` | Explicit cancellation followed by another listing. | Cancelled. |
| `sample-712` | A fresh listing intervenes before a delayed stability observation. | Still listed. A stale signal cannot finish the earlier request. |
| `sample-713` + `sample-714` | Live disappears while test remains listed. | Only live completes at 90 ms. Test and the shared directory survive. |
| `sample-715` | Offline client with a cached live listing. | Still listed in the observation. Physical presence remains unknown. |

### Replay and limits

Validate the array with the [local checker](../tools/launcher-evidence/check.py). Read it again from
the same document, compare all case IDs, versions, modes, branch labels and ordered events, then repeat
the comparison with case order reversed. Keep `expected` out of the replay and compare it only at the end.
Repeated or late evidence must never synthesize a request. Require a matching request, independent
registration disappearance and later private stability with no intervening conflict for model completion.
Retain the control branch and common directory explicitly in both paired controls.

The block has 15 cases and 44 events. For this fixture revision cap the input at 8 KiB, 16 cases and
64 events in addition to the schema limits. Allow only the documented labels. Reject unknown schema
versions and return unknown for unsupported client builds. These limits apply to the fictional excerpt.
No size, encoding, entry count, timeout or safe read limit for a real client database was measured.
A new client study requires an approved, redacted, version-specific observation and a separate review.

The schema checker accepted the array and each case individually. A separate in-memory replay matched
all 15 expected results on both reads and in reversed case order. Only 702 and 713 reached completion
in the model. Each simulation retained the other branch, common directory, assets, saves and settings.
No file operation was involved in either transition.

```json
[
  {
    "schema": 1, "case": "sample-701", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-71", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 90, "library": "lib-71", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-702", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-72", "expected": "complete",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 10, "library": "lib-71", "state": "request"},
      {"ms": 20, "library": "lib-71", "state": "childExit"},
      {"ms": 40, "library": "lib-71", "state": "registrationGone"},
      {"ms": 90, "library": "lib-71", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-703", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-71", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 0, "library": "lib-72", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-704", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-71", "expected": "moved",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 10, "library": "lib-71", "state": "moving"},
      {"ms": 40, "library": "lib-71", "state": "missing"},
      {"ms": 90, "library": "lib-72", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-705", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-71", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 40, "library": "lib-71", "state": "missing"},
      {"ms": 50, "library": "lib-72", "state": "unreadable"}
    ]
  },
  {
    "schema": 1, "case": "sample-706", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-72", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 30, "library": "lib-71", "state": "inProgress"},
      {"ms": 100, "library": "lib-71", "state": "timeout"}
    ]
  },
  {
    "schema": 1, "case": "sample-707", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-72", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "unreadable"}
    ]
  },
  {
    "schema": 1, "case": "sample-708", "provider": "battle", "clientVersion": "fixture-2",
    "origin": "synthetic", "mode": "running", "game": "game-71", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-709", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-72", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 10, "library": "lib-71", "state": "request"},
      {"ms": 20, "library": "lib-71", "state": "childExit"},
      {"ms": 40, "library": "lib-71", "state": "missing"}
    ]
  },
  {
    "schema": 1, "case": "sample-710", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-71", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 90, "library": "lib-71", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-711", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-72", "expected": "cancelled",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 10, "library": "lib-71", "state": "request"},
      {"ms": 30, "library": "lib-71", "state": "cancelled"},
      {"ms": 90, "library": "lib-71", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-712", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "running", "game": "game-72", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 10, "library": "lib-71", "state": "request"},
      {"ms": 20, "library": "lib-71", "state": "registrationGone"},
      {"ms": 50, "library": "lib-71", "state": "listed"},
      {"ms": 90, "library": "lib-71", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-713", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-71", "expected": "complete",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 10, "library": "lib-71", "state": "request"},
      {"ms": 40, "library": "lib-71", "state": "registrationGone"},
      {"ms": 90, "library": "lib-71", "state": "stable"}
    ]
  },
  {
    "schema": 1, "case": "sample-714", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "cold", "game": "game-72", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 90, "library": "lib-71", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-715", "provider": "battle", "clientVersion": "fixture-1",
    "origin": "synthetic", "mode": "offline", "game": "game-71", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-71", "state": "listed"},
      {"ms": 90, "library": "lib-71", "state": "listed"}
    ]
  }
]
```
