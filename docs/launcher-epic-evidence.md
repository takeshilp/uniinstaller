# Epic manifest evidence for a read-only report

Sample revision **J2-01-r1**, reviewed 2026-12-27. Two published JSON examples establish a narrow
input format. The observations below are synthetic. No local client, profile, account or game was read.
This document enables parser tests. It does not activate a reader, register programs or offer actions.

## Sources and measurements

[Epic's installation guide](https://dev.epicgames.com/documentation/unreal-engine/academic-installation-of-unreal-engine)
identifies the machine-wide `Epic/EpicGamesLauncher/Data/Manifests` directory under the Windows
ProgramData known folder and the `.item` extension. The guide covers the engine, so a file at this
location alone cannot identify a game. The two game examples below are independent community sources.

| Source | Root keys | Incomplete flag | Compact bytes | Tab-indented LF / CRLF bytes | Longest string in bytes |
| --- | ---: | --- | ---: | ---: | ---: |
| A · [GameFinder wiki](https://github.com/erri120/GameFinder/wiki/Epic-Games-Store) | 40 | true | 1,661 | 1,807 / 1,857 | 73 |
| B · [Jayden Milne's example](https://jayd.ml/games/2020/05/16/epic-games-store-steam-libraries.html) | 39 | false | 1,802 | 1,948 / 1,998 | 125 |

To reproduce these statistics in memory, parse the single published `.item` JSON block on each page.
Measure UTF-8 bytes of `JSON.stringify(record)` and `JSON.stringify(record, null, "\t")` with no final newline.
Replace each LF in the second result with CRLF for the third count. Include array elements when measuring
decoded strings. Both texts contain only ASCII. Original disk bytes, BOM, client versions, library sizes
and current client behavior remain unmeasured. Keep only the statistics, never a copy of the input.

## Fields for J2-02

Both samples are one JSON object with unique case-sensitive keys. Each has eight arrays of strings,
including empty arrays, and no nested objects. The longest key is 23 bytes and the largest array holds
five strings. The 13 required fields below define the supported subset for this report.

| Fields | Observed shape and acceptance rule |
| --- | --- |
| `FormatVersion` | Integer 0 in both. Any other version is unsupported. |
| `bIsApplication`, `bIsExecutable` | Both booleans must be true. |
| `bIsIncompleteInstall`, `bNeedsValidation` | Required booleans. A has only the first flag set. B has neither. Either flag makes the row incomplete. |
| `AppCategories` | Accept the observed lists `["games","applications"]` and `["public","games","applications"]`. Other product types remain unsupported. |
| `AppName`, `MainGameAppName` | Matching nonempty ASCII alphanumeric strings, 19 bytes in A and 6 in B. A different parent may indicate an add-on. |
| `CatalogNamespace`, `CatalogItemId` | Nonempty ASCII alphanumeric namespace (2 / 32 bytes) and exactly 32 hexadecimal characters for the item. |
| `DisplayName`, `AppVersionString` | Nonempty, display-safe text. Lengths are 17 / 14 and 36 / 1 bytes respectively. Version punctuation includes `+`. This is a product version, separate from the observation's `clientVersion`. |
| `InstallLocation` | Drive-absolute directory string, 29 / 27 bytes. A hint for later comparison, never authority to open a location. |

Keep only a trusted source ordinal, the exact identity tuple (`CatalogNamespace`, `CatalogItemId`, `AppName`),
title, product version, candidate location and completeness for local comparison. Keep paths and raw IDs
out of UI responses and errors. Reject control characters, NUL, bidi overrides and command or URL text in display fields.

### Optional fields to discard

The other 26 keys are common to A and B. A also has `bAllowMultipleInstances`. Consume these fields
within the same bounds and discard their values, including launch, account and session metadata.

- Strings — `LaunchCommand`, `LaunchExecutable`, `ManifestLocation`, `BuildLabel`, `FullAppName`,
  `InstallationGuid`, `InstallSessionId`, `HostInstallationGuid`, `StagingLocation`, `TechnicalType`,
  `VaultThumbnailUrl`, `VaultTitleText`, `MainWindowProcessName`, `MandatoryAppFolderName`, `OwnershipToken`.
- Booleans — `bIsManaged`, `bRequiresAuth`, `bCanRunOffline`, `bAllowMultipleInstances`.
- String arrays — `BaseURLs`, `ChunkDbs`, `CompatibleApps`, `InstallTags`, `InstallComponents`, `PrereqIds`, `ProcessNames`.
- Nonnegative integer — `InstallSize`. Allow a 64-bit value. Neither identity nor ownership follows from size.

Build positive fixtures with both full key sets and fictional values. Include five inert strings in
`BaseURLs` and six empty discarded arrays in both. A uses the first category list and B the second.
A must parse as incomplete, B as a client record. Neither result proves installation or starts the client.

## Input and failure limits

The largest reconstructed example fits in 2 KiB. Reserve eight such blocks per file for larger text and
formatting. The following limits are local policy for this sample revision. They do not predict a user's library size.

- Use UTF-8 with at most one leading UTF-8 BOM, counted in the byte budget. Test the BOM on synthetic data.
  Allow at most 16 KiB per file, 512 directory entries examined and 4 MiB total per request.
  Count failed attempts and duplicate records. Charge bytes before parsing, including malformed records.
- Limit decoded strings to 1,024 UTF-8 bytes, identity components to 64 and each display field to 128.
  Allow at most 32 strings per array. The root and one level of arrays give a maximum container depth of two.
- The in-memory budget check used synthetic JSON padded with ASCII spaces. 512 × 2 KiB consumed 1 MiB.
  Both 512 × 8 KiB and 256 × 16 KiB reached 4 MiB exactly. Entry 513, one 16,385-byte file and a
  257th 16 KiB file crossed the respective limits. Repeat these probes against the parser.
  Measure the time limit separately on protected fixture reads in J2-04.

| Negative fixture | Expected response |
| --- | --- |
| Unknown key, unsupported format, engine, add-on or different encoding | Unsupported. Omit the row and mark the source partial. |
| Broken UTF-8 or JSON, missing required field, wrong type, duplicate key including escaped spelling, embedded NUL | Corrupt. Use a fixed reason and trusted ordinal only. |
| Depth, length, count, byte or time limit exceeded | Budget exceeded. Stop at the relevant bound and mark the source partial. |
| Relative, network, device, root, stream or traversal location | Reject before normalization. Do not follow it or substitute another path. |
| Reparse point, alias, shared directory, changed folder identity or conflicting records | Withhold the link. Retain the ambiguity or incomplete evidence in the report. |

## Synthetic observations and link checks

These [schema 1 observations](launcher-evidence.md) test the timeline vocabulary only. Extract the JSON
array into a disposable local file for the [checker](../tools/launcher-evidence/check.py).
No observation grants ownership. The last column below is the desired report response to separate fixture evidence.

| Case | Additional fixture evidence | Report response |
| --- | --- | --- |
| `sample-201` | Complete client record with one independently verified library and one matching desktop identity and directory | Confirm the association. Without a matching registration, show client record only. |
| `sample-202` | Update in progress or validation pending | Incomplete. A listed game may still be changing. |
| `sample-203` | Old record after a move, new location independently visible | Preserve the conflict. Do not infer removal or silently bind the old record to the new location. |
| `sample-204` | Same game in two libraries or different owners of one directory | Multiple possibilities, independent of input order. Keep the alternatives separate. |

```json
[
  {
    "schema": 1, "case": "sample-201", "provider": "epic", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "running", "game": "game-01",
    "events": [{"ms": 0, "library": "lib-01", "state": "listed"}],
    "expected": "stillListed"
  },
  {
    "schema": 1, "case": "sample-202", "provider": "epic", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "running", "game": "game-02",
    "events": [{"ms": 0, "library": "lib-01", "state": "listed"},
               {"ms": 20, "library": "lib-01", "state": "inProgress"}],
    "expected": "unknown"
  },
  {
    "schema": 1, "case": "sample-203", "provider": "epic", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "running", "game": "game-03",
    "events": [{"ms": 0, "library": "lib-01", "state": "listed"},
               {"ms": 20, "library": "lib-01", "state": "moving"},
               {"ms": 50, "library": "lib-01", "state": "missing"},
               {"ms": 60, "library": "lib-02", "state": "listed"}],
    "expected": "moved"
  },
  {
    "schema": 1, "case": "sample-204", "provider": "epic", "clientVersion": "example-1",
    "origin": "synthetic", "mode": "cold", "game": "game-04",
    "events": [{"ms": 0, "library": "lib-01", "state": "listed"},
               {"ms": 0, "library": "lib-02", "state": "listed"}],
    "expected": "stillListed"
  }
]
```

## Boundaries for J2-03 through J2-05

- [Program inventory](../crates/core/src/inventory.rs) reads desktop Uninstall entries in `list_programs`.
  It may skip inaccessible keys, hides some entries and deduplicates by name, version, uninstall string
  and normalized location. It supplies no established mapping from Epic identity to registry identity.
  Compare independently verified identities and folder IDs, including hidden conflicts. Name, publisher,
  size and an equal path string alone cannot confirm a link. Leave the existing program list unchanged.
- [Path checks](../crates/core/src/paths.rs) distinguish a comparison spelling from the actual object.
  Use the known machine directory or its isolated test equivalent only. Check each parent, pin the directory
  and verify the opened file and its final location before reading bytes. Never scan drives or take a path
  from the page. Without an independently verified library root, leave the location unconfirmed.
- [Look-alike protection](lookalike-names.md) remains independent. In [lookalike.rs](../crates/core/src/lookalike.rs),
  `epic_records_block` shows that even an empty JSON object in an `.item` triggers `SharedWithOtherApp`
  through `keeps_records`. A failed read, linked parent or oversized listing stays `Unverifiable`.
  A rejected record must never clear a block or become an installation anchor.
- Keep the report manual and read-only. Distinguish an absent source, verified empty listing, partial
  read, error and complete read. Discard cancelled and stale responses. Until protected opening and
  isolation tests pass, keep the system reader and UI disconnected. No new removal, launch or recovery actions.
