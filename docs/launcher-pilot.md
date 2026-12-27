# Evidence for a single launcher pilot

Use [pilot_matrix.py](../tools/launcher-evidence/pilot_matrix.py) to review one provider and one public
client version. A result is a research recommendation. It cannot launch a client, select a directory,
change cleanup eligibility, alter a backup or enable an adapter.

## Steam example

Run from the checkout with Python 3.8 or later. Give the provider and version explicitly. Omit the
observation file for an empty matrix, then try the existing [synthetic observations](../tools/launcher-evidence/synthetic.json).

```powershell
python -B tools/launcher-evidence/pilot_matrix.py steam example-2
python -B tools/launcher-evidence/pilot_matrix.py steam example-2 tools/launcher-evidence/synthetic.json
python -B -m unittest discover -s tools/launcher-evidence -p 'test_pilot_matrix.py'
```

The first command returns 17 unknown cells. In the second, the Steam cases model a simultaneous
listing in two libraries and a move. The unrelated standalone uninstaller and cancellation examples
supply no Steam evidence. The result is `evidence=model`, `decision=reportOnly`, two `model` cells
(`move`, `twoLibraries`) and 15 unknowns. Keep the existing [Steam path](launchers.md) unchanged.

The [cold guest scenario](../lab/scenarios/steam-cold.json) models refusal to start a client with
elevated rights. The [handoff scenario](../lab/scenarios/steam-handoff.json) models a running client
that removes files after the initial process exits. Both use a stand-in. Even a passing guest run with
that stand-in cannot establish behavior for a real client version.

The current Steam scan reports known document saves and other accounts' game folders separately.
It can offer the signed-in account's per-game data as a candidate. That distinction alone cannot
establish cloud-save safety. Leave the cloud cell unknown without an independent control.

## Evidence required for each cell

| Area | Cell | What the authorized guest protocol must demonstrate |
| --- | --- | --- |
| Identity | `uniqueGame` | Bind the request to one stable game identity in one verified library. A name match cannot select a target. |
| Identity | `move` | A game reappearing in another library stays installed. The old location gives no cleanup authority. |
| Identity | `twoLibraries` | Simultaneous listings of the same game in distinct libraries block ambiguous selection. |
| Request | `supportedRoute` | The provider supports this exact request method. The client, game and rights match the reviewed choice. |
| Request | `cold` | Observe a complete unelevated cold run. Preserve any elevated cold-start refusal separately. |
| Request | `running` | The already running client receives the request once. A quick handoff cannot start cleanup. |
| Request | `cancel` | A cancelled request leaves the game listed, with no cleanup and no automatic retry. |
| Outcome | `completion` | Confirm loss of registration across the current libraries and a later settled location. |
| Outcome | `delay` | While file removal continues after handoff or progress, the observer waits for separate confirmation. |
| Outcome | `stopWait` | Stop observation after dispatch. The client remains alive and review stays blocked pending fresh evidence. A timeout alone cannot fill this cell. |
| Outcome | `diskLoss` | An unreadable or detached library stays unknown. Recheck disk identity on return. No deletion fallback. |
| Preservation | `sharedParent` | Reject the launcher root, library root and any shared game parent as unique game folders. |
| Preservation | `foreignFolder` | The control game's directory and other accounts' data remain untouched and outside the selection. |
| Preservation | `launcher` | The launcher and its unrelated registrations remain intact. |
| Preservation | `saves` | Known saves are controls throughout preview, review and recovery. No save is selected. |
| Preservation | `unreadableSaves` | Inaccessible saves stay protected. Failed reads grant no ownership. |
| Preservation | `cloudSaves` | Cloud saves and their local replicas remain controls. No synchronization or deletion is requested. |

Record the controls before and after each relevant step in the authorized guest. Preserve the existing
[volume checks](volume-quarantine.md) and their separate evidence. A stopped wait, missing disk or
unreadable source never counts as a completed removal.

## Trust boundary

The only optional input is a local [schema 1 observation](launcher-evidence.md). The existing checker
validates the whole file, including its byte and event limits, duplicate keys and privacy rules.
Use reviewed public versions or fictional labels. The command displays the explicitly supplied
version. Keep paths, account IDs, raw client records and commands out of observations.

* With no matching provider the evidence is `none`. Another version of that provider, even in a mixed
  file, yields `versionMismatch`. No provider inherits results from another.
* A synthetic series can model cases. An owner observation, mixed origins and a self-declared
  `origin=lab` remain unreviewed. A filename, case label or `expected` value grants nothing.
* The trusted review table in the script is **empty**. There is no command-line or input-file mechanism
  to add an approval. A future task requires an authorized isolated run against the actual client,
  an independent review of its anonymized guest protocol and a reviewed code change.
* Bind each review to the provider, exact client version and SHA-256 of the precise observation bytes.
  The reviewed record contains the separate protocol's `protocolSha256`, a `route` of `existing` or
  `pilot`, and `checks` keyed by the 17 cells above. Keep the underlying protocol outside Git.
  The review establishes trust. The digests bind it to specific evidence.

Even a reviewed protocol needs corroborating timelines. For `cold` and `running` require a listing,
one request, optional progress or child exit, registration loss and later stability in one library.
For `delay`, progress or child exit must precede registration loss. Cancellation requires listing,
request, cancellation and another listing. A move requires listing, movement, disappearance from that
library and a later listing elsewhere. Two-library evidence needs concurrent listings in distinct
libraries. The checker accepts only these narrow shapes. Other controls require protocol review.

## Decision and withdrawal

Exit 0 means the tool produced a matrix, including a refusal. Exit 1 rejects an invalid observation,
selection or inaccessible file. Exit 2 signals incorrect arguments. Read `decision` separately.

* **reportOnly** applies unless every cell is confirmed. A failed, missing or unknown check, an unknown
  field or an unconfirmed outcome cannot pass. Only a literal boolean true from the trusted review
  can confirm a cell. False marks a failure.
* **useExisting** keeps the ordinary uninstaller or current handler when it covers the verified route.
  Add no handler in that case.
* **reviewPilot** permits consideration of a separately scoped pilot. Require a new task, approved
  provider samples, isolated tests and an explicit off switch before any integration.

Stop on a version change, ambiguous identity, unsupported request, premature confirmation, missing disk,
unsafe selection or changed control. Withdraw the affected review, return that pair to reporting only
and disable any future pilot without retrying pending work. Preserve history and backups. Removing this
tool and its tests and documentation requires reassessing its recommendations and leaves Steam intact.
