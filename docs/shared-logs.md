# Shared install logs (roadmap 3l, report only)

A user who traced an install (docs/tracing.md) can export what that install created in their own profile as a small file. A friend who has the
same program imports the file, and the preview and the review of that program show a card "Из журнала друга": which of the logged folders, files
and HKCU keys exist on this machine. It is a **report**. Nothing in it is a candidate, has a checkbox, a score or evidence, or can be removed by
Uniinstaller. The owner chose this on 2026-12-12 (question Q10, "Только отчёт") after the removal design failed its measurement (below).

## What it is and is not

- Code: `crates/core/src/shared.rs` (format, parser, store, import, report, export), `crates/cli/src/shared_log.rs` (`uni shared-log ...`),
  `src-tauri/src/main.rs` (`shared_*` commands, native open and save dialogs), `ui/app.js` (`sharedCard`, the export dialog).
- It reads the plan at most to drop rows the scan already offers or reports. It never changes `Operation`, `Plan`, `Candidate`, `Group` or the
  evidence codes. The invariant test `the_report_never_changes_the_plan` compares the dry-run JSON of every seeded program byte for byte before and
  after import, view and remove, and checks that no plan holds `"shared"`, `sharedLog` or `"labels"`.
- The only thing it writes is its own store (`only_the_log_store_is_written` greps the source for any other write).

## File format `uniinstaller-shared-log` v1

A JSON object with `deny_unknown_fields` everywhere, at most 256 KiB and 500 entries:

- `format`, `version` (1), `traced` (`YYYY-MM-DD`, 2000 or later, not later than tomorrow).
- `program`: `name`, `publisher`, `version`, `key` (the Uninstall key leaf), `scope` (`machine` or `user`), `view` (`64` or `32`, machine only).
- `entries`: `{kind: dir|file|key, root, rel: [component, ...]}`.
- Roots, all of the current user: `roamingAppData`, `localAppData`, `localAppDataLow`, `userPrograms` (`Local\Programs`), `startMenuPrograms`
  (the user's Start menu `Programs`), `hkcuSoftware`. No machine-wide root exists in the format, so one cannot be written or smuggled in.
- Components: no separators, no `..`, no drive or stream syntax, no control or bidi characters, no reserved device names, at most 16 components and
  1,024 UTF-16 units in all. A key entry has depth 1 or 2 and its first component is not `Microsoft`, `Classes`, `Policies`, `Wow6432Node`,
  `Clients` or `RegisteredApplications`.
- The same component check runs at parse and again at expand (`expand` re-validates, so a file edited in the store cannot pass).

Newer versions are refused with `SHARED_NEWER`. The parser is bounded (`read`: a local absolute path, `Look::File`, then `quiet::open_plain`, which follows no link; a pipe, device, share or link is refused before a byte is read; at most
256 KiB plus one byte are read). Error codes are message prefixes the GUI maps to Russian: `SHARED_TOO_BIG`, `NOT_FILE`, `NOT_JSON`, `SCHEMA`, `NEWER`,
`LIMIT`, `BAD_PATH`, `BAD_TEXT: <field>`, `NO_MATCH: <field>`, `AMBIGUOUS`, `FULL`, `EXISTS: <date>`, `TOO_MANY`, `NO_IDENTITY`. A code may be followed
by the name of a field, never by a string from the file. **No string from the file is ever shown**: the card shows local paths built from validated
components of objects that exist, the date and the entry count.

## Import and matching

`uni shared-log import <file> --app <id>` or the button "Добавить журнал друга…" in the preview. The log must match the program **exactly**
(trim, case-insensitive) in this order: name, publisher, scope, key leaf (and view for machine programs), version. The first field that differs
names the refusal (`SHARED_NO_MATCH: version`). If the log matches more than one registry program the import is refused (`SHARED_AMBIGUOUS`).
There is no import without a matching installed program (Q1: no). A log whose **only** mismatch is the version is "stale": it is never used, the card
says so and offers to remove it (Q5: exact version).

A second import for the same program asks before replacing (`SHARED_EXISTS: <date>`, then "Заменить журнал").

## Store

`<data_dir>\shared-logs\sl-<ms>.json`: line 1 is `uniinstaller-shared 1 sha256:<hex>`, then the normalised log. At most 200 files. Every load
re-parses the file and checks the checksum; a bad file is skipped (the test tampers with one). The store is read and written only under
`ops::store_guard`, so an elevated process reads and shows nothing (a protected-store operation shows no card in an elevated GUI).

## The report

`view(env, app, plan)` keeps a logged object only if all of these hold:

1. It exists and is plain: `paths::look_link` matches the kind, not a reparse point, and the path is canonical (a junction made with `mklink /J`
   in the test is never a row).
2. It is not protected (`safety::protected_reason`).
3. It does not touch the program's own folder (`scan::own_folder`) and does not overlap a plan candidate.
4. No other listed program covers it (`Anchors::covering`, data and derived dirs, `key_holding`, `key_inside`) and `lookalike::claimed_by` does not
   claim it for another program.
5. A depth-1 folder or key named like the publisher is skipped.
6. Chain rule: a folder or key that holds another surviving row is skipped unless it is named like the program (the inner objects are the rows).
7. More than 50 rows after every filter: the log is not used (`why = tooMany`), no rows.

If our own trusted trace of the program exists, the log is not shown (`why = ownTrace`, Q2: do not show): our own evidence is better.
The creation time of a folder or file is shown as a fact ("создано здесь ..."), not as a rule. Each row has "Показать в папке" for folders and files.
The card never has a checkbox, a `data-group` or a group toggle, so the group boxes and Ctrl+A cannot reach it (harness `sharedreviewsb`).

## Export

After a traced install that is linked to a program, the trace result has "Поделиться журналом…". The dialog lists the rows with checkboxes
(`export_preview`); the file holds only the ticked ones.

- Source: a linked, `trace::consistent` journal; Created, non-noise topmost objects, plus Created children of a topmost folder or key not named
  like the program. The longest root wins (`Local\Programs` before `Local`).
- Not exported, counted as "не вошло": paths in the program's own folders (`trace::app_dirs`), protected paths, keys deeper than two levels.
- Rows start **unticked** and say why when the path holds the user name, the profile folder name, the computer name or an `S-1-5-21-` SID (`user`),
  or looks like another listed program's (`other`). Nicknames and transliterations are not caught: the dialog says so.
- More than 500 rows: nothing is exported (`SHARED_TOO_MANY`). The file is created with `create_new` unless forced; the GUI save dialog already
  asks about replacing (Q6: export from the card, yes).

## CLI

`uni shared-log check <file> [--app <id>] [--json]`, `export <trace-id> <file> [--force] [--include-marked]`, `import <file> --app <id> [--replace]`,
`list [--json]`, `remove <id>`. `check` and `import` print no string from the file; `list` names the program by the matching local entry.

## Why removal was rejected (measurement S0a, 2026-12-12)

The first design (plan Revision 3) offered the logged objects as removable rows. The read-only test `real_system_shared_hostile`
(`cargo test -p uni-core --test real_system -- --ignored --nocapture real_system_shared_hostile`) measures the worst case: a hostile log that
names **every** first- and second-level folder of Roaming, Local (minus Microsoft, Packages, Temp, Programs), LocalLow, `Local\Programs`, the user's
Start menu `Programs`, and HKCU\Software keys one or two deep: 2,341 objects. It counts, for each of 102 registry programs of the measured machine,
how many of them survive a test-local copy of the blocks (other programs' folders and names, the publisher folder, the chain rule, reserved names).

| rule | median rows per program | worst program | programs over 3 |
|---|---|---|---|
| blocks only | 1,016 | 1,025 | more than half (not counted) |
| plus "created within 10 minutes of the program folder" (T) | 0 only because 60 of 102 programs have no install time and offer nothing; about 650 for the 42 that have one | 1,025 | 42 of 42 |
| T plus no keys (K) plus no entry in the folder older than the program (C) | 0 (same reason) | 874 | 41 of 42 |

Examples with T: 7-Zip 1,002, Chrome 1,015, Discord 1,025, Git 689, Telegram 665; with K and C: 7-Zip 843, Git 592, Telegram 570. Hollow Knight
and Dying Light 2 drop to 3 and 71. The gate was a median of at most 1 and no program above 3; it failed by two orders of magnitude. A hostile
log lists the children itself, so a rule on the folder's content (D) cannot help, and C removes little because folders created after the install hold
only newer files. Nothing in the file can be proven to belong to the program, so removal stays a **future item that needs a new gate** (for example
a signed journal, or a measurement of real friends' logs); it is not planned. The threshold was not loosened.

## Tests

- `crates/core/src/shared.rs` (unit, 10): round trip, schema table, limits N and N+1, component table, kind and root and depth table (every
  machine root refused), `expand` re-check, exact matching, hostile mutations (truncation at every offset, 20,000 byte flips, 5,000 token
  mutations), dates, `read` refusals (directory, pipe `\\.\pipe\x`, link).
- `crates/core/tests/shared.rs` (10): export roots and no overwrite, marks, import and the report, rows the scan already offers, hostile logs
  (ambiguous twin, tampered store), links and protected places and the program's own folder, more than 50 rows, stale and own-trace logs, store cap and ids,
  the plan invariant, the write guard.
- `crates/cli/tests/flow.rs::shared_log_commands`.
- Harness: `sharedsb` (preview card, import, replace, remove, refusals, the two strips), `sharedreviewsb` (review, Ctrl+A and group boxes never reach the card),
  `sharedexportsb` (export dialog, marked rows unticked).

## Owner's manual checks

On the real machine, in the real GUI: import a friend's log for an installed program (the Windows open dialog), see the card, export from a trace
result (the Windows save dialog, replace question), and check that an elevated GUI shows no card. None of it runs in the agent's session.

## Shortcuts

See the "Shared install logs" section of docs/shortcuts-reports.md.
