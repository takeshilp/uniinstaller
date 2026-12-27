# Update progress in the window

[The update commands](update-events.md) own package identity, verification and the final hand-off.
[The page](../ui/app.js) accepts progress only for the current [confirmed offer](update-offer.md).
A second confirmation needs a new offer read even when the version is unchanged.

## Lifecycle

- Move focus from the confirmation to `#modal .update-progress`. Keep the main view, banner, sidebar,
  footer, popovers and undo toast inert. The title bar retains its window controls.
- Await `T.event.listen('update-progress', receive, { target })` with the explicit target
  `{ kind: 'WebviewWindow', label: appWindow.label }`. Recheck the read and activity gates before
  invoking `update_install` once. If subscription fails or a helper starts during registration,
  revoke that read and release the controls.
- [The progress model](../ui/update-progress.js) filters by page, attempt, increasing sequence and
  phase order. Each subscription also captures the exact attempt object. A delayed callback from an
  old subscription cannot drive a new attempt. Dispose the listener and pending paint on command
  completion and on `pagehide`. A subscription resolving after disposal is removed immediately.
- Paint phase changes and terminal errors immediately. Coalesce same-phase counters over 50 ms.
  Keep the live phase separate from the byte counter. The overlay survives unrelated redraws.
- On refusal, restore focus to the fresh check or to dismissal. A click while a check is pending
  keeps focus and sends no extra request. The earlier changed-offer and legacy busy responses still
  refresh availability once. Neither path retries installation.
- An `installing` event, `UPDATE_INSTALL` or a returned hand-off without a refusal disables retry in
  the banner and Settings for this document. The installation result is unknown. A document restored
  from the browser cache retains the hand-off lock. Portable mode also disallows retry.

## Window controls during a download

The progress screen used to prevent every keydown. Tab could not leave the panel, and even a
focused window button ignored Enter and Space. The delegated click handler also accepted a
programmatic click on an inert Settings button.

During an attempt, Tab cycles from the progress group through minimize, maximize or restore, close
and back. Shift+Tab reverses the order. The browser activates an enabled title-bar button with
Enter or Space through the same click handler as the mouse. Activation on the panel, other actions,
F5 and Escape stay blocked. At narrow widths the disabled appearance control gives the mode badge
and the three window buttons enough room. Their focus ring stays inside the window.

`updateprogresssb` checks both directions, the blocked shortcuts and clicks outside the allowed set.
With mock window commands, Edge keyboard input produced one call per button for Enter and one for
Space. A mouse click per button added exactly three calls. The update command count remained one.
At a width of 320 CSS pixels the sandbox badge used to push the close button past the right edge.
The corrected header fits all three badge texts across the tested scale factors.

## Observations for the isolated lab

| State | Evidence in the window |
| --- | --- |
| Review | `[data-act=update-review]` opens on `#mcancel`. Only `#update-confirm` starts the attempt |
| Active | `#modal .update-progress` has the current `data-phase`. `#update-phase[role=status]` names the meter |
| Known length | `#update-meter[max="100"]` has a value. `#update-bytes` gives the percent and exact byte counts |
| Unknown length | The meter has no value attribute. The byte count remains visible without a percentage |
| Refusal | `#banner .strip:has([data-act=update-later])` gives the reason. A permitted `[data-act=update-refresh]` starts a fresh read |
| Handoff | No retry button. Settings shows `#updatesoff` if control returns to this document |

Within the safe integer range, integer division of `received * 100` by `total` gives the exact floor.
BigInts stay local to the calculation. The client never infers successful verification from 100%.

## Fixture checks

```powershell
node --test tools/ui-harness/update-progress.test.mjs tools/ui-harness/update-offer.test.mjs
python -B tools/ui-harness/selftest.py updatechecksb updateoffersb updateprogresssb updatefailuresb batchwaitsb finder22sb
```

| Simulated sequence | Observed outcome |
| --- | --- |
| 29,000,000 of 100,000,000 bytes, then 501 counters in one burst | 29%, then 58% in one counter repaint and no repeated phase announcement |
| Last block at 100%, then network loss | Download refusal, no success or automatic retry |
| Unknown length, then signature rejection | Indeterminate meter during download. Signature refusal is distinct from a network failure |
| Delayed registration, double click, late event | One invocation on the live window. Old events have no effect |
| Helper during registration, or an active waiting queue | Zero install requests. The queue retains its stop button and focus |
| Explorer target while busy | The fixture discards the path once and never maps it after the update |
| Handoff followed by rejection or page disposal | No second request or retry action |

Headless Edge 159.0.4402.78 used disposable profiles with mock IPC. The layout check covered
1180 × 800, 900 × 620, 720 × 496 and 320 × 496 at device scale factors 1, 1.25, 1.5, 1.75 and 2.
Light, dark, glass with a simulated backdrop, glass fallback, forced colors and reduced motion
covered ten states per combination. The narrow progress panel measured 296 CSS pixels. A separate
pass covered the pending and failed replacement check. The lowest text contrast measured on the
opaque progress panel was 6.81 to 1. The reduced motion panel had no running animation.

Tab, Shift+Tab, Enter, Escape, ArrowDown and F5 preserved the expected focus and request counts.
The accessibility tree exposed the phase and byte count, with a value only for a known length.
Real WebView delivery, Narrator and the signed Windows transition remain separate lab checks.
