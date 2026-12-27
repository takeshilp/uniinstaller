# Native update events

[The update commands](../src-tauri/src/updates.rs) consume the confirmed [offer](update-offer.md) once.
Only the calling Tauri WebviewWindow can claim it. Rust binds the offer to its Windows handle and the
current page read. The install mutex rejects concurrent requests. A rejected request before consumption
has only a command result, so it cannot replace a running attempt's progress. A retry needs a fresh
offer and confirmation.

## Wire format

Listen for `update-progress` on the calling WebviewWindow before invoking `update_install`.
Use the explicit target `{ kind: 'WebviewWindow', label: appWindow.label }` and the
[page model](update-progress-view.md). Tauri also supports wildcard listeners. Never rely on event
routing for secrecy. The payload omits window handles, package metadata, paths, URLs, signatures and
updater error text. Drop the subscription when the command ends or the page is discarded.

`page` and `attempt` copy the checked `read.page` and `read.seq`. Event `seq` starts at one within
that pair. All counters fit JavaScript safe integers. An example with ten synthetic bytes follows.

```json
[
  {"page":4,"attempt":2,"seq":1,"phase":"checking","received":null,"total":null,"errorCode":null},
  {"page":4,"attempt":2,"seq":2,"phase":"download","received":1,"total":10,"errorCode":null},
  {"page":4,"attempt":2,"seq":3,"phase":"download","received":6,"total":10,"errorCode":null},
  {"page":4,"attempt":2,"seq":4,"phase":"download","received":10,"total":10,"errorCode":null},
  {"page":4,"attempt":2,"seq":5,"phase":"verifying","received":10,"total":10,"errorCode":null},
  {"page":4,"attempt":2,"seq":6,"phase":"preparingInstall","received":10,"total":10,"errorCode":null},
  {"page":4,"attempt":2,"seq":7,"phase":"installing","received":10,"total":10,"errorCode":null}
]
```

With a missing Content-Length the same verified body can proceed with `total: null` throughout.
An example where verification rejects the package after the last byte ends at event six instead.

```json
{"page":4,"attempt":2,"seq":6,"phase":"failed","received":10,"total":10,"errorCode":"UPDATE_VERIFY"}
```

## Boundaries in tauri-plugin-updater 2.14.1

1. `checking` starts the confirmed attempt. Run the activity gates, check the feed again, compare
   package identity and run the gates again.
2. `Update::download` calls the chunk callback with each chunk length and the parsed optional HTTP
   Content-Length before appending the bytes. [The counter](../src-tauri/src/updates/progress.rs)
   emits the first sample, coalesces intermediate samples over 100 ms and flushes any pending count at
   EOF or failure. A stalled request gets no synthetic byte increments.
3. At clean EOF the completion callback runs **before** the plugin verifies the buffered package.
   A consistent nonempty transfer enters `verifying`. A full counter alone never authorizes installation.
4. Only a successful `download` with the exact observed byte count can reach `preparingInstall`.
   Recheck native activity, announce `installing` and check activity, window and read validity again. The single
   `Update::install` call verifies the bytes again before handing them to the Windows installer.
   The plugin exits the process on hand-off. No success event or automatic rollback is promised.

During feed and download waits the native command checks the managed window, its handle and the read
flag at 250 ms intervals, on completion and before event delivery. Losing the binding drops pending
work. A synchronous plugin verification can finish before cancellation is observed. A failed emit
also stops the attempt. Event delivery has no client acknowledgement, so the page must handle command
rejection even when no terminal event arrives.

## Terminal results

| Phase | Code | Cause |
| --- | --- | --- |
| blocked | `portable`, `helper`, `operation`, `trace`, `batch`, `restorePoint`, `otherInstance` | A native gate refuses the attempt |
| failed | `UPDATE_CHANGED`, `UPDATE_WITHDRAWN`, `UPDATE_CHECK` | Mismatched release, withdrawn offer or failed feed check |
| failed | `UPDATE_DOWNLOAD` | Interrupted transfer, missing EOF, empty body, inconsistent length, unsafe count or buffer mismatch |
| failed | `UPDATE_VERIFY` | The plugin rejected a complete download after its EOF callback |
| failed | `UPDATE_INSTALL` | Hand-off returned an error, including a failed second verification |
| command only on lost binding | `UPDATE_CANCELLED` | The window, page read or event channel disappeared |
| failed | `unknown` | An unexpected internal reason was suppressed |

Run `cargo test --locked -p uniinstaller updates::` for fixture sequences and installation counters.
These tests use no network or installer. Verify real WebView delivery and Windows hand-off separately
in the isolated update lab.
