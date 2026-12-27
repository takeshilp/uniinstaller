# Epic report associations

The [comparison](../crates/core/src/launcher/epic/links.rs) consumes one bounded request from the
[manifest parser](epic-parser.md). It returns one row per accepted manifest. It never writes to the
desktop inventory, replaces an uninstall command or supplies a scan anchor. It has no client, registry,
background or GUI entry point.

## Evidence available to the reader

Call `links::compare(&records, evidence)` after parsing the request. Assign stable numeric source
ordinals before comparison. Preserve parse rejections and the overall read status separately. Drop
cancelled responses. A client row can still be useful when the desktop inventory is unavailable.

| Evidence | Meaning | Directory access by the comparison |
| --- | --- | --- |
| `Evidence::Unavailable` | No desktop observation. Never interpret this as an empty list. | None |
| `Evidence::Limited(&apps)` | An existing desktop snapshot may reveal a location or a conflict. Its completeness and the Epic mapping are unproven. | None |
| `Evidence::Sandbox { env, apps, installations }` | A complete synthetic set including hidden conflicts and an independent mapping for the fixture. | Only supplied fixture directories strictly inside the sandbox, subject to the checks below |

Use the first two modes for system observations. [Desktop enumeration](../crates/core/src/inventory.rs)
can skip unreadable entries and discard hidden twins. Even a list requested with hidden entries
does not supply a verified Epic identity. Neither [published sample](launcher-epic-evidence.md)
provides the missing mapping. A partial read must never be promoted to a complete fixture.

The response contains only `source`, `title`, `version`, `incomplete`, `group` and `reason`.
The title and version are untrusted display text from the parser. Escape them in the UI.
The flag preserves an incomplete installation or pending validation even on an ambiguous row.
There are no raw identifiers, command lines, paths or executable operations. Sort by source ordinal
and retain all conflicting rows. A repeated ordinal is itself a conflict.

## Decision table

| Group | Reason | Meaning |
| --- | --- | --- |
| `confirmed` | `matched` | A complete fixture proves one exact identity, physical location and desktop registration. |
| `clientOnly` | `noIndependentLibrary` | A limited list showed no matching location, or the fixture has no independent library observation for this row. |
| `clientOnly` | `noRegistrationObserved` | The fixture confirms the location. The expected desktop registration was not observed. |
| `incomplete` | `desktopUnavailable` | The desktop source is unavailable. |
| `incomplete` | `registrationUnverified` | A desktop entry names this location, but no independent Epic mapping verifies it. |
| `incomplete` | `installPending` | The client says installation or validation is incomplete. |
| `incomplete` | `directoryUnavailable` | A drive or folder could not be inspected. |
| `ambiguous` | `unsafeLocation` | A path, drive, link, scope or directory check refused the location. |
| `ambiguous` | `directoryChanged` | A volume or directory ID differs from the independent observation. |
| `ambiguous` | `conflictingManifests` | Repeated source, repeated identity or overlapping game directories. Even an exact duplicate cannot win by order. |
| `ambiguous` | `conflictingLibraries` | Conflicting identity, location, library ID, folder ID or registration mapping. |
| `ambiguous` | `conflictingRegistrations` | Multiple or nested entries, a displaced registration, a foreign source or a merged desktop row. |

Check conflicting manifests first, then pending installation, desktop overlap, independent evidence,
directory identity and registration. Neither a missing registration nor an unavailable library proves
that a game disappeared. An old location after a move remains unresolved until all evidence agrees
in a fresh comparison. No result or directory handle is cached between requests.

## Fixture boundaries

Construct an `Installation` independently of the manifest. Capture the exact case-sensitive
`(CatalogNamespace, CatalogItemId, AppName)`, the library and game paths with their original
`FileId` values, and the optional desktop ID. Only the fixture supplies this pairing. Do not copy
fields out of the manifest to make it agree. An equal title, publisher or size supplies no identity.

The manifest and registration locations are comparison strings only. Compare normalized paths on
component boundaries, including hidden siblings. Require a single registration from an expected
Uninstall root and view with the exact key and ID. Check raw spelling before accepting a match.
Do not infer a directory from an icon, a command, a similar name or a resolved link.

Only the independent fixture's directory names are opened. The game must be strictly below the
library, and the library strictly below the sandbox base. Reject device, network, traversal and
stream spellings. Require a local hard disk mapping, a fixed NTFS volume and plain directories.
`pin_directory` opens components from the drive down without following the last component, holds
the handles without write or delete sharing and verifies attributes and final names. Reject
redirection and offline or recall attributes. Verify the library ID before inspecting the game
and compare both volume and file index. These checks cover directory metadata only. A future
manifest reader must independently protect enumeration and the actual file handle before reading.

The [look-alike rules](lookalike-names.md) remain independent. An `.item` can still protect a
shared folder even if the parser rejects it. A failure to inspect the folder never clears that block.

## Verification

The [sandbox tests](../crates/core/tests/epic_links.rs) compare visible and hidden inventories,
the fixture registry and files before and after the report. They reverse the input order, model
a lost registration, move a game, exchange a library while retaining the same game directory,
replace the game directory itself and present junctions with the destination's IDs.
An in-memory drive test supplies missing, network, substituted and local device mappings
without probing real drive letters.

An early comparison accepted a registration under a foreign parent with the same leaf name and
ignored conflicting IDs for one library. Checking the full registration source and library identity
across the fixture makes both cases ambiguous. The regression test exercises both together.

```text
cargo test --locked -p uni-core --test epic_links --test epic_manifest --test launcher
cargo test --locked -p uni-core --lib launcher::epic::links::
cargo test --locked -p uni-core --lib lookalike::tests::
```
