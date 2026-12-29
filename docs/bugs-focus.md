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
