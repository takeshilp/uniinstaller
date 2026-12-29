# Keyboard and review regressions

## Startup and Extensions lost focus during F5

- The loading state removed the search field and group controls. Both tabs bypassed the refresh code that saved
  focus in Programs and History.
- Give all four tabs the same focus, selection and scroll handling. Restore only after the current read and only
  if the user has not moved to another control or screen.
- `startupkeyssb` and `browserkeyssb` reproduced four failures. They now pass for two fast refreshes with a
  selection in the search field, one refresh of a group and moving to the sidebar during a read.

## Down did nothing in extension search

- The search-to-list map skipped the Extensions field and looked for the history list.
- Route Down from `#bq` to the current tab stop in `#blist`.
- `browserkeyssb` failed on Down before the fix. It now checks entry and return to search with Up.

## Clearing a search with Escape lost the row

- Escape correctly cleared the query but rebuilding a filtered list detached its focused row.
- Restore the same control and scroll it into view if the redraw left focus on the document. Use search
  if that row is no longer available. Leave an already focused field alone.
- `keyssb` now passes for both the search field and a previously filtered program moving down the list.

## 2026-12-29 — Batch selection lost its keyboard position

- Starting selection removed the opener. Leaving it replaced the active checkbox with a program button. Neither control had a surviving focus key.
- Start at the current list tab stop or the search field. When the old control disappears on cancel, focus the same program by ID or the selection opener. Keep controls that retained focus.
- Reproduced three failures in `keyssb`. Covered the first Escape clearing a filter without losing a check, the second returning to that program and the button path returning to the opener.

## 2026-12-29 — Rights changes focused the backup retention setting

- Grant temporarily removed the focused button. Grant completion and revocation also replaced it with a different action. The settings fallback then focused the backup policy.
- Keep the focused rights row available during startup and transfer focus to its enabled action as the state changes. Respect focus moved elsewhere before an answer.
- The mock helper reproduced all three jumps in `focussb`. Grant, revoke and a delayed answer now leave focus on the intended control. No system rights are requested by this check.

## 2026-12-29 — A blocked selection row only explained itself on hover

- Windows exposed the reason on a parent group. Keyboard users skipped the disabled checkbox and could miss the explanation entirely.
- Keep the native checkbox disabled. Link its name and reason to the visible text. The explanation is a note that participates in the same roving list, so arrows reach it without another Tab stop.
- `keyssb` checks the linked name, visible reason, arrow navigation, refusal to toggle and return to the same program. Actual Narrator speech still needs a listening check.

## 2026-12-29 — Rescan reselected objects the user excluded

- F5 restored three defaults after one of them was explicitly unchecked. Entering the loading view released the selection and its intent together.
- Track only explicit exclusions by stable target ID during one review. Rechecking clears the exclusion. Apply fresh defaults, current permissions and whole-record eligibility before accepting a choice. See [cleanup review](review.md#plan-and-command-boundaries).
- `review16excludesb` reproduced four failures. It checks hidden exclusions, reordered records, a changed first member, a missing comparison, expired overrides and the exact IDs passed to mock apply.

## 2026-12-29 — Arrows stopped before a noninitial explanation

- With the full list present, a blocked row after an enabled row could not receive focus. A filtered list containing only the blocked row worked.
- A plain span reports a tab index of minus one before it is focusable. The list skips writing unchanged indices. Give the note an explicit `tabindex="-1"` so it accepts focus before it becomes the list tab stop.
- `keyssb` reproduced the two failed transitions. Down now moves from a checkbox to the explanation and on to the next enabled checkbox.
