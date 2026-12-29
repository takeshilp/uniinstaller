# Window placement and appearance

## Maximized at close, normal on startup

- In 0.24.0, both copies saved `maximized: true`, yet the next window was normal. The installed one could reopen with the full monitor width at the old restored coordinates.
- On Windows, tao 0.37.2 implements a minimum-size change by setting the current inner size. That second call unmaximizes the window. Setup did this after both the plugin and the portable restore had requested maximization.
- Keep the plugin's normal save flags. Restore the normal rectangle first, fit it to the monitor once, then apply the saved maximize flag. The portable copy still uses only `portable-data/window.json`.
- A disposable Rust fixture ran the startup branches with a resize that clears zoom. Both maximized cases failed on the original code. Fresh, normal and maximized starts passed for both copies after the fix. The Tauri unit tests also passed.
- In Windows Sandbox, resize, maximize, close, restart and restore each copy. Verify the native zoom state, the close button and the restored rectangle. Include a second close while still maximized.

## The close button extended past the work area on narrow displays

- At a simulated work width of 683, 911 or 1093 pixels the right edge was eight pixels outside the work area at 96 DPI.
- The previous calculation allowed the client to occupy the entire work area. The native resize frame added 16 pixels horizontally and 9 vertically. Restored positions could also leave a partially off-screen window.
- Compute the available client area from the measured inner and outer sizes. Clamp the scaled minimum, size and position against the active monitor's work area before maximizing.
- `fit_includes_the_undecorated_window_frame` checks all four measured work areas. `fit_moves_only_as_far_as_needed_on_the_restored_monitor` covers an unchanged normal window, a negative monitor origin, a taskbar offset and a high-DPI minimum.

## The maximize button still announced Maximize after maximizing

- The button called the native toggle and changed its icon on resize, but its accessible name and tooltip stayed fixed. A restored maximized window could miss the first resize entirely.
- Subscribe before reading the native state. Update the existing button's name, tooltip and icon together. Ignore stale asynchronous answers and keep the native toggle for both directions.
- The headless `navsb` fixture starts maximized, restores from the button, then simulates a native maximize with two resize replies out of order. Three checks failed before the fix. All 19 passed afterward, including focus retention. `updateprogresssb` also checks the window controls during a pending update.
