# Reviewing an update

[The offer view](../ui/update-offer.js) renders a single response from the
[native adapter](../src-tauri/src/updates/offer.rs). It owns no IPC, network requests,
event listeners or installation state. [Node tests](../tools/ui-harness/update-offer.test.mjs)
exercise the model and escaped markup with synthetic data.

## Host contract

1. Keep the existing read key for each check. Ignore responses for an inactive page or check.
   Call `prepareUpdateOffer(data, read)` **once** for an accepted response. Store the frozen
   result as `latest`. A `null` response clears it. No dialog is needed in that state.
2. On the user's review action, keep `shown = latest` for the lifetime of the dialog.
   Pass `reviewUpdateOffer(shown, latest, activeRead, blocked)` to
   `updateOfferHtml(view, { S, esc })`. Supply the application's HTML text escaper.
   The renderer only emits escaped text, including for URLs and Markdown in release notes.
3. Recompute the review for each render and immediately before handling the click.
   Use the current page and sequence for `activeRead`. A replacement object, withdrawal,
   page change or new sequence invalidates the review even for the same version.
   Keep the original versions visible until the user closes the dialog and reviews again.
4. Only accept the current, enabled `#update-confirm` button in the open review, with
   `view?.canInstall === true`. Consume the review once. Pass only
   `{ version: view.offered, read: view.read }` to the host's install command.
   Native code remains responsible for package identity, version eligibility and final safety checks.
5. Use the existing modal focus trap and inert background. Focus `#mcancel` on opening.
   Tab reaches the explicit confirmation when enabled. Shift+Tab reaches the scrollable notes.
   Escape, the backdrop and `modal-cancel` discard the review and return focus to the opener.
   Never route a generic Enter key to confirmation.

If a redraw disables the focused button, the shared focus helper cannot restore it.
In the host's modal renderer, fall back to `#mcancel` when focus restoration fails in this dialog.
Preserve the scroll position of `#update-notes` when repainting the same review.
The standalone module emits markup only.

## Strings and states

Reuse `S.later` for the safe action and `S.unknown` for an unavailable version.
Add the following keys under `S.updateOffer` in [the string catalog](../ui/strings.js).
The host supplies localized text for every entry.

| Keys | Meaning |
| --- | --- |
| `title`, `current`, `offered` | Update heading, installed version, available version |
| `notes`, `shortNotes`, `noNotes` | Changes heading, heading marking truncation, neutral empty description |
| `restart.app`, `restart.system`, `restart.unknown` | Application restart, Windows restart, unspecified restart |
| `install` | Explicit download and install action |
| `wait.portable`, `wait.helper` | Portable build or elevated helper session |
| `wait.operation`, `wait.trace`, `wait.batch` | Active operation, install trace or batch |
| `wait.restorePoint`, `wait.otherInstance` | Restore point creation or another running instance |
| `wait.offline`, `wait.unknown` | Known local connectivity issue or unrecognized restriction |
| `wait.invalid`, `wait.changed` | Incomplete details or expired review requiring a fresh check |

A valid display snapshot and two clear gates are required. The native `waitReason` and
the host's live `blocked` code use `null` for clear. The live gate can also report `offline`.
Any other code outside the contract disables the action with a generic explanation.
Missing required fields, invalid keys and equal versions disable confirmation.
A legitimate `restart: "unknown"` or `notes: null` is displayable.
Notes preserve line breaks and stop at 2,000 Unicode code points after control filtering.
The section title indicates truncation reported by either the adapter or the display limit.

## Isolated verification

The fixture used the application stylesheet, modal rendering and keyboard helpers with
a test string catalog, a local action counter and a fresh headless Edge 159.0.4402.78 profile.
External resource loads were blocked. No IPC bridge or installer was present.

- At 1180 × 800, the ready 0.15.0 to 0.15.1 example showed both versions and the restart notice.
  Initial Enter closed the dialog with zero actions. Focusing confirmation and pressing Enter
  incremented the synthetic counter exactly once.
- At 720 × 496, literal image and button markup, direction controls and a 2,400-character word
  produced plain, scrollable text with a truncation label. The other-instance warning was visible
  and confirmation disabled. There were zero external requests.
- At 320 × 496, standard dialog margins initially pushed the second action below the fold.
  Narrower outer margins, responsive version and button sizing, and keeping the warning icon
  beside its text let both actions fit in a 296 px dialog.
- The three viewports above plus 900 × 620, five device scales from 100% to 200% in 25% steps,
  six modes (light, dark, glass with and without backdrop, forced colors and reduced motion)
  and eight states gave 960 layouts without clipped controls or horizontal overflow.
  The states covered a normal offer, absent notes, hostile text, offline, unknown restriction,
  missing version, replacement and a prerelease with build metadata.
- Focus indicators were visible in all six modes. Reduced motion retained only the opacity fade.
  Tab, Shift+Tab, arrow scrolling, Enter, Escape, backdrop dismissal and a guarded F5 were
  exercised. All blocked and stale clicks, including clicks before repaint, left the counter at zero.
  The focus fallback above was validated in the fixture. The integrated window, native screen
  reader and installer require separate checks.
