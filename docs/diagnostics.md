# Private diagnostic export

0.20 F-3, local development. Choose **Другие инструменты → Диагностический отчёт** to request a fresh
read. The left pane shows the entire UTF-8 JSON text. A summary explains the version, coverage,
record counts and elapsed time. The panes stack on narrow screens. Select the text with the keyboard
or scroll it to check the contents. **Обновить отчёт** and F5 request a new preview.

**Сохранить JSON…** opens the Windows folder picker. Cancelling leaves the preview available.
Only a successful choice creates a file. There is no upload, automatic attachment, background capture
or change to a snapshot or operation. The user decides whether and how to share the file.
The existing program list, plan, operation and registry exports are separate detailed local reports.
They can contain names, paths and other sensitive information.

## File contract

Schema 1 is built in `crates/core/src/diagnostics.rs` as a fresh document. Each key is defined by a
struct, fixed enum or static counter name. The serializer never receives an operation, a source row,
an exception, a webview document or a saved filter. There are no per-record aliases because the file
has no individual records.

| Key | Allowed data |
| --- | --- |
| `schema` | Format number. |
| `build` | Three numeric components of the application version, Windows build or `null`, build architecture, debug and sandbox flags. |
| `durationsMs` | Elapsed milliseconds for the inventory and history reads, measured with a monotonic clock. |
| `sources` | Status and observed registration count for each of the seven [snapshot sources](snapshots.md). |
| `history` | User and protected history availability, number of operations read, item count, broken record count and totals by operation and upgrade state. |
| `errorCodes` | Occurrence counts under fixed keys. A single operation can contribute to several categories. |

A complete source can have a count of zero. Partial counts describe just the rows read. An unavailable
or undetected source has a null count. One application may have several registrations. History counts
describe readable records and carry the same scope as the existing history reader. An unreadable
operation is counted separately. The existing upgrade reader skips malformed upgrade files.

- Source and store codes are `SOURCE_PARTIAL`, `SOURCE_UNAVAILABLE`, `HISTORY_UNAVAILABLE` and `MANIFEST_UNREADABLE`.
- Operation codes are `OPERATION_FAILED`, `UPGRADE_FAILED`, `UNINSTALLER_MISSING`, `LAUNCH_FAILED` and `UNEXPECTED_EXIT`.
- Item codes are `ITEM_LOCKED`, `ITEM_FAILED`, `RESTORE_FAILED`, `RESTORE_CONFLICT` and `BACKUP_LOST`.

The file excludes account and computer names, program names and versions, package identities,
operation IDs, paths, command lines, registry keys and values, process details, absolute timestamps,
raw exit codes and error text. It also excludes hashes, backup sizes, backup bytes and quarantine metadata.
Build details, durations and counts can still describe a particular environment. Review them before sharing.

## Read and write boundaries

`diagnostic_preview` uses a separate generation in `read_job::Reads`. The inventory permit is released
before acquiring a history permit. The [snapshot reader](snapshots.md) supplies only per-source totals
to diagnostics and saves no snapshot. The existing combined history read handles both data stores.
No elevated helper is started. A new request, page or navigation retires the previous generation.

The backend retains the serialized document. The UI shows exactly that text and never posts it back.
`diagnostic_save` accepts the read key and localized picker title. No target path or file contents come
from the page. A duplicate picker is refused. The request is checked again after the native picker closes.
A successful write consumes the preview. Errors shown by this screen use fixed messages.

`paths::write_new_report` checks the chosen local folder and publishes a new file without overwriting an
existing file. The base name is `uniinstaller-diagnostics.json`. Occupied names receive a numeric suffix
starting at `-2`. See the [limit](shortcuts-reports.md#private-diagnostic-export). Only the resulting file
name goes back to the window. The name contains no account, operation ID or timestamp.

## Startup summary

The [startup journal](startup.md#change-history-022-h-1) has a separate schema 1 summary in `uniinstaller-startup.json`.
`startup_history` returns local rows and the exact preview from one read. The JSON contains `partial`, `total` and
`startup` groups with `states` and `count`. The closed fields in `states` are kind, scope, outcome, before, after, current
and reason. Stable ordering combines identical transitions and hides their chronological order. Entry names, programs,
commands, times, store paths, change IDs, raw settings, errors, hashes and undo tokens never enter the export.

Both screens share one backend preview slot and a monotonically increasing request key. Refreshing or navigating
away invalidates the previous preview. Saving uses the same native picker and new-file rules described above.
`startup_history.rs` compares the complete JSON, the saved bytes and the output after substituting private fields.

## Checks

```powershell
cargo test --locked -p uni-core --test diagnostics
cargo test --locked -p uniinstaller diagnostics::
python -B tools/ui-harness/selftest.py diagnostic20sb diagnostic20latesb diagnostic20errorsb
```

The Rust fixtures check the field names and seed hostile text, version strings, commands, path and registry data, backup bytes,
unknown metadata, misleading numbers and broken records. Replacing the hostile text leaves the parsed
report unchanged apart from timings. Tests also compare preview bytes with saved bytes, check both
stores, deny remote and invalid locations, preserve all 100 occupied names and exercise cancellation, late
publication, a page reload during folder selection and duplicate saves.

The Edge fixtures cover manual activation, visible source gaps, exact preview, failure, retry and late
replies. On 2026-12-26 the debug Tauri window ran in a seeded sandbox with an isolated WebView2 profile.
The native picker was cancelled first. The destination stayed empty. A second request saved the same
919 bytes shown in that run. After an application restart, selecting a view and reading two saved snapshots
left every field except timings unchanged. Saving to the same folder created `uniinstaller-diagnostics-2.json`
and preserved the original bytes. File size varies with the counts and timings.
