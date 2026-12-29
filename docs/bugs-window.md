# Window placement and appearance

## Maximized at close, normal on startup

- In 0.24.0, both copies saved `maximized: true`, yet the next window was normal. The installed one could reopen with the full monitor width at the old restored coordinates.
- On Windows, tao 0.37.2 implements a minimum-size change by setting the current inner size. That second call unmaximizes the window. Setup did this after both the plugin and the portable restore had requested maximization.
- Keep the plugin's normal save flags. Restore the normal rectangle first, fit it to the monitor once, then apply the saved maximize flag. The portable copy still uses only `portable-data/window.json`.
- A disposable Rust fixture ran the startup branches with a resize that clears zoom. Both maximized cases failed on the original code. Fresh, normal and maximized starts passed for both copies after the fix. The Tauri unit tests also passed.
- In Windows Sandbox, resize, maximize, close, restart and restore each copy. Verify the native zoom state, the close button and the restored rectangle. Include a second close while still maximized.
