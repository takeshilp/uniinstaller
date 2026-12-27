# EA app identity and independent desktop evidence

Decision on 2026-12-27. Keep independently verified Windows desktop entries on their normal review
path. An EA inventory observation is informational only. The client, the base game, an add-on and an
edition of the same title are different objects. No tested event gives a new route to start or
confirm a removal.

## Evidence and limits

| Question | Public evidence | Decision for this review |
| --- | --- | --- |
| What is installed? | GameFinder models a [software identifier, base slug, install path, check and schema version](https://github.com/erri120/GameFinder/blob/efa23bd6d02ec07aa9fb1abe1025efafe3190d9f/src/GameFinder.StoreHandlers.EADesktop/InstallInfoFile.cs) and exposes a [base game object](https://github.com/erri120/GameFinder/blob/efa23bd6d02ec07aa9fb1abe1025efafe3190d9f/src/GameFinder.StoreHandlers.EADesktop/EADesktopGame.cs). | Use only the shape of the published model. A third-party representation cannot prove that the local record is current or that a title identifies one install. Do not open the client's store. |
| What may a user request? | [EA's uninstall guide](https://help.ea.com/en/articles/platforms/how-to-uninstall-ea-app-and-games/) distinguishes game removal in the client, the Windows desktop fallback, DLC and client removal. | There is a documented interactive choice. No supported, version-bound programmatic hand-off is established. An existing desktop entry still needs its own validated command. |
| What proves completion? | [EA's missing-games guide](https://help.ea.com/en/articles/orders-and-rewards/ea-app-find-missing-games/) distinguishes library visibility, account access, base games and add-ons. [Offline and disconnected modes](https://help.ea.com/en/articles/platforms/play-games-offline-ea-app/) allow access to installed games with different service availability. | A missing tile, stale cache, account change, offline transition or exit of a requester cannot establish completion. No authoritative end event was found in the reviewed material. |

No client build, entitlement, game file, account, authorization cache or user profile was inspected.
The third-party data model supplies vocabulary only. A real sample tying a particular EA version to an
independent Windows registration and unambiguous end event remains unavailable.

## Anonymized comparison

Use aliases for the observation, game, library and public client build. Keep each product kind,
edition, parent relation, independent registration, relative location and freshness as separate controls
in a test, outside the [schema 1](launcher-evidence.md) timeline. Unknown relations stay unknown.
Never retain a machine path, real software ID, offer, URL, command, credential or account. A game slug
is not an edition key. Shared roots, client data, caches and any saves are protected controls.

In this example game-01 and game-02 are editions with one display label. Game-03 is an add-on sharing
the first edition's directory. The aliases and relative times are invented. Neither the title nor a
folder match can establish exclusive ownership.

| Sample | Desktop and inventory observations | Interpretation |
| --- | --- | --- |
| 301 | A matching independent entry and a current base listing | Keep the ordinary entry. No extra action or proof of ownership. |
| 302 | Second edition, different logical ID and independently registered directory in the same library | Retain both editions separately. |
| 303 | Shared directory, a known add-on relation and no independent desktop entry | Keep the base, add-on and shared directory separate. No inferred uninstall. |
| 304 | Desktop entry unchanged, network or inventory unavailable | Unknown inventory. The game may still be installed. |
| 305 | Update began, then the current state became unreadable | Neither a completion nor an installation verdict. Retain the previous registration. |
| 306 | Old desktop path and a later listing in a different library after movement | The old source is stale. No cleanup of either location. |
| 307 | The visible account context changes. A listing vanishes while the desktop entry remains | Simulate the missing listing only. No account switch or profile read. |
| 308 | The requester exits successfully but the listing persists | No confirmation, including after a timeout. |
| 309 | An old independent entry is gone, no fresh listing and only an empty directory remains | No current identity or owner. Preserve the directory. |
| 310 | Two locations disagree for one alias and the desktop entry matches just one | Conflict. A first match cannot break the tie. |
| 311 | User cancelled and the registration is still visible | No cleanup or automatic retry. |
| 312 | No desktop evidence and no usable listing | Unknown. A client folder is not a game. |

## Reproducible timelines

Save the following array as a temporary UTF-8 file and pass it to the [observation checker](../tools/launcher-evidence/check.py).
The validator checks representation and internal consistency. The comparison above supplies facts
that cannot be inferred from the timeline alone. The examples intentionally contain no confirmed removal.

```json
[
  {
    "schema": 1, "case": "sample-301", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "standalone", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-302", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-02", "mode": "running", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-303", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-03", "mode": "running", "expected": "stillListed",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-304", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "offline", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "unreadable"}
    ]
  },
  {
    "schema": 1, "case": "sample-305", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "running", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "inProgress"},
      {"ms": 100, "library": "lib-01", "state": "unreadable"}
    ]
  },
  {
    "schema": 1, "case": "sample-306", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "running", "expected": "moved",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "moving"},
      {"ms": 100, "library": "lib-01", "state": "missing"},
      {"ms": 150, "library": "lib-02", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-307", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "running", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "missing"}
    ]
  },
  {
    "schema": 1, "case": "sample-308", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "standalone", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "request"},
      {"ms": 100, "library": "lib-01", "state": "childExit"},
      {"ms": 150, "library": "lib-01", "state": "listed"},
      {"ms": 200, "library": "lib-01", "state": "timeout"}
    ]
  },
  {
    "schema": 1, "case": "sample-309", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "standalone", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "registrationGone"},
      {"ms": 100, "library": "lib-01", "state": "missing"}
    ]
  },
  {
    "schema": 1, "case": "sample-310", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "running", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-02", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-311", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "standalone", "expected": "cancelled",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "listed"},
      {"ms": 50, "library": "lib-01", "state": "request"},
      {"ms": 100, "library": "lib-01", "state": "cancelled"},
      {"ms": 150, "library": "lib-01", "state": "listed"}
    ]
  },
  {
    "schema": 1, "case": "sample-312", "provider": "ea", "clientVersion": "example-1",
    "origin": "synthetic", "game": "game-01", "mode": "cold", "expected": "unknown",
    "events": [
      {"ms": 0, "library": "lib-01", "state": "unreadable"}
    ]
  }
]
```
