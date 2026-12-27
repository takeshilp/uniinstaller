# Bounded Epic manifest parser

[Sample revision J2-01-r1](launcher-epic-evidence.md) defines the two input shapes and the field list.
The [parser](../crates/core/src/launcher/epic.rs) is a pure library module. It takes bytes and a trusted
numeric source ordinal. There is no file discovery, registry lookup, client invocation, inventory entry
or removal action. Steam detection and look-alike protection remain independent.

## Request contract

Create one `launcher::epic::Budget::default()` for a request. Call `budget.parse(source, bytes)` once per
submitted buffer, including repeated records. Pass an ordinal chosen by the reader, independent of file contents.
Keep each rejection with its source. If anything was refused, the source is incomplete even when no records survived.

| Result | Meaning |
| --- | --- |
| `Ok(Record)` | A supported game record. The public fields are `source`, `title`, `version` and `incomplete`. Either an unfinished install or a pending validation sets `incomplete`. |
| `Err(Rejection { source, reason: Corrupt })` | Invalid UTF-8, malformed or trailing JSON, repeated decoded key, missing field, type mismatch, invalid identifier, unsafe display text or implausible location. |
| `Err(Rejection { source, reason: Unsupported })` | A recognized non-UTF-8 BOM, unknown key, other format version, unsupported category set, non-executable product or different main game. |
| `Err(Rejection { source, reason: Limit })` | The file, request, depth, array count or decoded string exceeded the bounds. |

The exact catalog namespace, item ID and app name form a private tuple. The location is private too.
The record has no serialization or debug implementation. Ignored field values, parse diagnostics, commands,
addresses and session data are discarded. Keep all UI text escaped and treat a record as unverified client data.

## Validation order

1. Charge attempts and bytes before decoding. The ceilings are 512 submissions, 4 MiB total and 16 KiB per
   buffer, including the optional leading UTF-8 BOM. Partial or failed parses never refund a charge.
   The directory reader must also count skipped entries and bound each read before allocating its buffer.
2. Check UTF-8, limit container depth to two outside strings and decode exactly one object.
   Compare decoded keys before insertion, including discarded keys. Reject a repeated key even if its second
   spelling uses Unicode escapes. Accept only the documented scalar types and arrays of at most 32 strings.
3. Limit decoded strings to 1,024 UTF-8 bytes, each identity component to 64 and each display field to 128.
   Reject NUL. Require 32 hexadecimal characters for the catalog item ID and matching nonempty alphanumeric
   app names. Validate both incomplete flags even when the first is true.
4. Keep titles to letters, numbers and internal spaces, excluding common command and credential prefixes.
   Accept decimal version segments separated by dots with an optional leading `v`, or a `++` build label
   using ASCII letters, digits, plus and minus with at least one digit. Widen these rules only with reviewed samples.
5. Check the original location spelling before any normalization. Require a drive prefix and plain components
   of at most 255 UTF-16 code units. Reject traversal, empty components, streams, device names, network and
   verbatim prefixes. No existence check is made. A mapped drive, alias, replacement or redirected parent
   still needs independent verification by the linking and reader layers.

## Checks

From the repository root, run `cargo test --locked -p uni-core --test epic_manifest --test launcher`.
The [manifest tests](../crates/core/tests/epic_manifest.rs) use invented buffers for both full key sets
and compare the resulting records with the same games stripped of all optional fields. They exercise
invalid inputs, repeated keys, escaped punctuation, boundary sizes and cumulative charges on bad data.
These tests establish parser behavior only. They cannot establish a trusted directory or a desktop match.
