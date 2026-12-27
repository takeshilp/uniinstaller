# Update offers and confirmation

The [native commands](../src-tauri/src/updates.rs) and [window](../ui/app.js) use the
[review dialog](update-offer-view.md). Startup and Settings both call `update_check`
with a [read key](../src-tauri/src/read_job.rs). A portable build skips the startup
check and hides the Settings action. Both commands also reject a portable installation
before contacting the feed.

## Data boundary

An empty check returns `null`. A successful offer contains only display fields.
For example, the following values are synthetic.

```json
{
  "current": "0.3.0",
  "offered": "0.4.0",
  "notes": "Review the selected programs before starting the batch.",
  "notesTruncated": false,
  "restart": "app",
  "waitReason": null
}
```

[The adapter](../src-tauri/src/updates/offer.rs) normalizes controls and limits the
plain-text description to 2,000 Unicode scalars. The page escapes the text, displays the
reported restart requirement and shows the reason for a disabled confirmation.
The update feed decides availability. The browser's connectivity hint cannot veto
a valid response from a local feed in an isolated test.

Each accepted response owns one frozen snapshot. A newer sequence or page invalidates
the old read. Leaving Settings also retires a pending manual result, including after
returning to the same section. A delayed startup cannot supersede a manual request.
The banner opens a review. The only confirmation control is inside that review.
Escape, the backdrop and the safe initial button return focus without invoking installation.
F5 cannot reload the window. A live blocker that disables the focused action moves
focus to the safe button and keeps the release notes at their previous scroll position.

## Native checks and retry

The page sends only `version` and `read` to `update_install`. Native state keeps the
download URL and signature private. The command serializes attempts, follows the
existing read and consumes its offer before the fallible second check. A mismatched
key cannot remove another read's offer. A rejected or withdrawn package cannot be
retried using the consumed key.

The [activity checks](../src-tauri/src/main.rs) run when preparing a display offer,
before the second check, before download and after the updater's verified download.
They cover portable mode, a starting or connected helper, a restore point, an active
batch even between programs, a trace, a running operation and a second process.
An offer already marked as blocked requires a new check after the restriction clears.
The read flag is checked again immediately before download and installation.
The updater still receives only the executable name for relaunch. Explorer paths
and extra switches remain excluded.

| Result | Window behavior |
| --- | --- |
| Changed version, displayed details, URL or signature | Reject the package, request availability once and require a new review, even for the same version |
| Withdrawn offer | Remove the confirmation and offer another check |
| Temporary native restriction | Show the localized reason and refresh availability once |
| Failed check or refresh | Keep the old offer unavailable and allow another check |
| Download, signature or installation error | Clear the busy state and show a fixed message without platform details |
| Unexpected Tauri rejection | Use a generic localized message and release the controls |

## Gaps found during integration

- Checking only the current portable marker allowed a portable launch to lose its
  restriction if the marker disappeared. Update checks, install boundaries and the
  Explorer menu now use both the startup mode and current detection. A disposable
  marker beside the test binary covered all four combinations, including a marker
  appearing between checks. Only two negative signals permit an update or menu write.
- During before/after snapshots, installer handoff and journal saving the trace
  session can leave the slot. A worker reservation now spans each of those phases
  and excludes concurrent trace commands. Fixtures exercised all three phases,
  an error and cancellation before and during work. Dropping the waiting future
  kept updates blocked until the worker exited. A cancelled worker could not
  republish a session.
- A window-only dismissal left the native read usable. The banner's Later action
  and abandoning a pending manual check now send `update_cancel` with that exact
  key. Closing only the dialog keeps the banner. Successful automatic closure of
  Settings retains its accepted result. Tests cover cancellation arriving before
  a read, during a check and after display. A delayed cancellation cannot revoke
  the next offer. Stale installation requests made zero attempts.

## Fixture checks

- The Rust update tests exercise read ownership, single use, blocked offers, helper startup
  before connection, changed fields, concurrent attempts and relaunch arguments.
  A separate portable guard test covers both outcomes.
- The [mock IPC cases](../tools/ui-harness/mock.js) `updatechecksb` and `updateoffersb`
  count checks and installation requests. Out-of-order responses, closing the review,
  F5, incomplete data, every native restriction and an unusual non-string rejection
  produce zero unapproved attempts. A failed refresh after a package change leaves
  no installation control. A fresh check alone never invokes installation.
- In headless Edge 159.0.4402.78 the integrated page passed 960 layouts across
  1180 × 800, 900 × 620, 720 × 496 and 320 × 496, five device scales from 100% to 200%,
  six modes and eight states. These combined light, dark, glass with and without a
  backdrop, forced colors and reduced motion with ready, empty notes, other instance,
  restore point, unknown restriction, missing version, batch and prerelease examples.
  At 320 px a single action row initially overflowed the banner. Wrapping the update
  actions kept the buttons inside the banner and the dialog fit at 296 px.
- Real keyboard events in the isolated page exercised Tab, Shift+Tab, arrow scrolling,
  Enter, F5 and Escape. One explicit confirmation produced one mock request.
  Cancelling, blocking, pressing Enter again during the attempt and retrying a failed
  check added none. No external resource requests or page exceptions were observed.

These checks use synthetic data without a running installer, signing credentials or
a live feed. Signed installation, restart, recovery and native assistive technology
remain separate release checks.
