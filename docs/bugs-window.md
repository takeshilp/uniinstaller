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
- The headless fixture only verifies the page. A separate native timing issue remained on Windows 11.

## The native surface could flash white before a dark page appeared

- With a light Windows theme and a saved dark palette, the center of the foreground window sampled pure white three times in 128 observations across two launches, even after the page fix above.
- The shell enabled Mica during Tauri setup. DWM could paint the system palette before the page sent the saved theme to the native window.
- Send `window_theme` first. Enable the backdrop in `app_info` and return its actual result. Keep an opaque fallback on unsupported builds.
- The `themesb` fixture checks the call order. It failed before the change and passed afterward. In a separate Windows Sandbox build with only that startup change, four dark launches on light Windows produced no white centers in 260 observations. Sampling cannot exclude a frame between observations.

## The window picker could leave the main window minimized on timeout

- Symptom. A two-minute idle pick once ended at 130.3 seconds without restoring the maximized main window. A separate attempt returned normally after 121.1 seconds.
- Cause. Mouse messages could reset the idle clock at an unchanged screen position. The timer then raced a watchdog with the same absolute deadline. Queued input could also delay the timer.
- Fix. Count actual pointer movement, check elapsed time on input and timer messages, and start normal cancellation at 120 seconds idle or 128 seconds total. Keep the 130-second watchdog.
- Verified. Rust tests cover both limits and identical positions. In accelerated Sandbox probes with 4- and 7-second limits, the watchdog fired on all 13 mouse trials before the fix. With both picker fixes it did not fire in 14 trials, including continuous input, repeated coordinates and an idle control.

## A queued picker restore could take focus back from another application

- Symptom. The user had already switched to a different window when the main window restored and became active.
- Cause. A check on the picker thread could be stale by the time the main thread handled the callback. A timed-out request remained in the queue.
- Fix. Give the callback the same one-second deadline as its caller. Check the foreground overlay before restoring and recheck before requesting activation. Cancel without restoration on deactivation or session lock.
- Verified. Unit tests cover a different foreground, expiry and picker-thread failure. A Sandbox probe held the callback for 1.65 seconds while transferring focus to a fixture. The original stole focus in three of three attempts. The corrected build left the fixture active and the main window minimized in all three.

## The native frame appeared before the webview was ready

- Symptom. A light, empty area could remain visible for most of startup with a saved dark palette. One 53 ms white sample was inconclusive. The first screen capture can still contain the window underneath.
- Cause. The configured window could become visible before its webview existed. The portable builder also showed a window immediately when no saved placement existed.
- Fix. Create the window hidden in both paths. Show it after native setup, size, position and maximized state have been applied. Report readiness only after showing it succeeds.
- Verified. On a patterned background in Windows Sandbox, the webview was absent from the first observation on 16 of 16 retained-theme launches before the change and present on all 16 afterward. The median interval from the first sample free of the background pattern to a dark center fell from 379 to 41 ms. Median launch-to-dark time was 467 and 475 ms respectively. This sampled comparison cannot rule out individual frames.
