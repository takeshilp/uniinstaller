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

## Starting a second window with different rights blanked one window

- In Windows Sandbox a normal window could lose its controls when a window with inherited administrator rights started. The opposite order also failed.
- Both WebView2 instances used the same user data directory. Changing only the second profile in a disposable guest preserved all 19 buttons in both windows.
- Keep the installed and portable ordinary profile paths. Put a window that already has administrator rights in the `elevated` subdirectory of its own profile root. This leaves helper grants, store selection and window placement unchanged.
- The profile test pins both roots. In Windows Sandbox check both launch orders, interact with Settings in each window and recheck the first window after the second exits.

## A saved dark theme briefly painted light

- One Windows Sandbox cold start sampled 255, 253 and 31 at the window center. In a separate headless fixture with the entry module withheld, the first computed background was light (`#FFFDFB`) even with dark stored.
- CSS used the default light palette until the entry module and all of its imports loaded. Load the small local `theme.js` script before the stylesheet and use its selection in the application. This keeps first-run Windows detection and introduces no timer, host call or additional storage key.
- The same fixture now reports `#211E1D` for dark, `#FFFDFB` for light and `#FFF3EA` for glass before the module runs. `theme.test.mjs` checks saved, missing, invalid and unavailable preferences. The headless theme, backdrop and forced-colors checks pass.
- Repeat cold launches in Windows Sandbox to check the native surface before the page paints. The headless fixture only verifies the page.
