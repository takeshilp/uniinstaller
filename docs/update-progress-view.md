# Update progress model

[The presentation module](../ui/update-progress.js) has no updater, event subscription, timers or install command.
Its input is a single explicit installation attempt following a successful offer check. To retry, fetch and display
a new offer, then ask for confirmation again. The native offer check, activity gates and signature verification
remain authoritative. A progress event cannot trigger any of them.

## Event contract

Use `startUpdateProgress(read)` with the same positive integer pair as [the native reader](../src-tauri/src/read_job.rs).
Pass the payload of each `update-progress` event to `advanceUpdate(state, payload)`. The window is the event target.
The payload repeats `read.page` as `page` and `read.seq` as `attempt`. Within one attempt, event `seq` starts at one
and strictly increases. An ignored event returns the original state object. Unsubscribe at the end of the command
and on page disposal. Null out the state on disposal. A new page can reuse a previous sequence number.

```json
{"page":4,"attempt":2,"seq":7,"phase":"download","received":4194304,"total":null,"errorCode":null}
```

| Phase | Meaning | Integration behavior |
| --- | --- | --- |
| checking | The confirmed offer is being checked again | Announce the phase. Keep other actions blocked |
| download | Cumulative bytes from the transport | Update bytes separately, show percent only for a consistent total |
| verifying | The download callback reported its end | The updater must still accept the signature |
| preparingInstall | Verification returned successfully | Recheck the live page and every activity gate |
| installing | Hand-off to the updater | No retry button and no claim that installation succeeded |
| blocked or failed | Terminal refusal for this request | Show the reason, then offer a fresh check only when allowed |

With updater 2.14.1 the completion callback runs before signature verification. An absent intermediate phase
is allowed. The transfer can reach 100% and still fail. A missing, changed or invalid total, a decreasing count
or an unsafe integer suppresses the percentage for the remainder of the attempt. A valid new byte count remains
visible. Discard out-of-order events, other pages and any message after a refusal.

## UI hand-off

Insert the fixed `progressMarkup` once. Populate `#update-phase` with localized text only on a phase change.
Keep `#update-bytes` outside the live region. Remove the meter's value attribute for indeterminate progress.
Use a static presentation for reduced motion. Batch visual counter updates without delaying a failure.
Keep the existing control locks and return focus to the next safe control. Never display raw error text.

Use the phase names for `S.updatePhase`, the recognized codes for `S.updateReason`, and provide
`S.updateBytes`, `S.updateRetry` and a generic reason in [the Russian catalog](../ui/strings.js) at integration.
A failed command may need a refusal even if its final event was lost. Unrecognized reasons become `unknown`.
Only a new check is eligible for retry. A hand-off error or portable mode cannot restart installation.

Run `node --test tools/ui-harness/update-progress.test.mjs` for the
[synthetic sequences](../tools/ui-harness/update-progress.test.mjs). No installed package is involved.
