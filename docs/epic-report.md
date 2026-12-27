# Manual Epic Games report

## Open the report

Choose the Epic Games report from the sidebar's additional tools menu. Opening this item starts a read.
Opening the menu, starting Uniinstaller, working with Programs and checking updates do not request the report.
The refresh button and F5 request a fresh report. Escape or Back returns to Programs.
Rows have no action, link, checkbox or application identifier. A queue selection made in Programs survives a visit.

## Reading and cancellation

The [commands](../src-tauri/src/epic_report.rs) accept only a read key from the page.
`epic_report` and `epic_report_cancel` use `{ read: { page, seq } }` on a dedicated [read lane](../src-tauri/src/read_job.rs).
Each fresh page invalidates the previous generation. A separate two-permit pool keeps these jobs out of the list and update pools.
The worker uses the Rust environment and the [bounded Epic reader](epic-inventory.md).
The page cannot choose the directory or pass an app ID, launch command or removal target.

The worker obtains a fresh sample of visible desktop registrations. The registry reader can skip inaccessible entries.
An unavailable or empty sample provides no comparison evidence. A nonempty sample can still be incomplete.
Neither a similar name nor the same folder proves a match. The current reader cannot independently confirm a game identity.
No row updates the Programs inventory, history, backups, queue or updater.

A new request discards the previous one. Leaving the report or unloading the page retires its outstanding request.
Cancellation is cooperative. A Windows call already in progress may finish. The [view](../ui/epic-report.js)
only accepts the active job on the same page and screen. The temporary page-hide listener is removed on completion or discard.
The UI shows fixed failure messages and never displays native exception text.

## What the report means

| State | Meaning |
| --- | --- |
| `loading` | A user request is outstanding. |
| `absent` | The reader found no manifest directory at the verified location. |
| `empty` | The inspected directory contained no candidate manifests and had no inspection error. |
| `partial` | Evidence is limited. Keep any usable observations and explain the gaps. |
| `error` | The source or response cannot be used. Offer a retry without reporting a zero count. |
| `complete` | The bounded read finished without a source issue. Each row still explains its own comparison limits. |

Each observation shows a source ordinal within this read, a title, an optional version, installation completeness and the reason for its group.
An ordinal can change between reads. It cannot identify a program or authorize an action.
The page checks the response shape, ordinal uniqueness, text bounds, reason and group combinations before rendering.
Names and versions are escaped. A malformed response discards the entire result.

## Leaving Programs, History or a trace

A late reply used to open a confirmation or a result after the user had moved elsewhere.
In particular, Delete waited for a program description and then looked only at the retained program ID and details.
An update could hide an unwanted confirmation behind its progress display. The stale reply never authorized removal.

The [UI](../ui/app.js) now binds those transitions to the originating screen and request.
Changing views, opening another dialog or starting busy work retires the request, even if the user later returns.
Program requests also check the card and list generation. History rechecks its existing sequence after reading
provisioning options. The preview of a shared export stays bound to its completed trace.
An expired result or exception cannot open a dialog, replace a screen or release an update lock.
The regular Delete path still checks the selected app and existing launch restrictions before asking for confirmation.

## Fixture checks

Run from the repository root with the [UI harness](ui-mocks.md) and synthetic data.

```powershell
node --test tools/ui-harness/epic-report.test.mjs
python -B tools/ui-harness/selftest.py epicreportsb programs18sb findersb
python -B tools/ui-harness/selftest.py epicguardsb epictransitionssb
cargo test --locked -p uni-core --test epic_links --test epic_manifest --test epic_inventory
cargo test --locked -p uniinstaller epic
```

The `epicreport` screenshot fixture shows a partial result. In `epicreportsb`, delayed responses exercise refresh, navigation,
page retirement and rejection of markup. The mock records ten explicit reads, four cancellations and zero unexpected commands.
It checks startup and report commands separately. Startup reads the interrupted queue once through `batch_interrupted`.
That existing read does not run a batch and must never be attributed to the report.

The basic `epicreportsb` scenario stands alone. The integration scenarios `epicguardsb` and `epictransitionssb`
require the update review and progress lock from K1-03 and K2-03. Check those dependencies before reverting either update task.
The `epicguardsb` fixture holds the program description during navigation, a second request for the same program,
list refresh, search edits and update review. It checks ordinary Delete and cancels the mock update before installation.
In `epictransitionssb`, the mock delays success and failure for provisioning facts, History options, a WinGet record and
a shared trace preview. Each case checks the Epic report, the update dialog and the progress lock. The trace is simulated in the harness.
Run both scenarios again with `SIZE=720,496`. Below 800 CSS pixels a window search can open a dedicated package card while
queue choices remain in memory. Its visible provisioning control still opens the usual confirmation with Cancel focused.
At wider sizes the queue occupies the panel and offers no actions from the hidden card.

For a WebView check use `#moremenu`, `#toolsmenu [data-act="epic-open"]`, `#epic-report[data-status]`,
`#epic-status`, `.epic-row`, `.epic-issue`, `#epic-refresh` and `#epic-back`.
Test on synthetic installations in an isolated guest. Never point a fixture at a personal library.

For rollback, revert just the GUI integration and the two IPC registrations as a single task.
The bounded reader and parser have no automatic entry point. Check Programs, search, the queue, History,
provisioning confirmations, trace previews and the updater again on the resulting tree.
