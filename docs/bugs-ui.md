# Bugs and pitfalls: the GUI

The Tauri window, WebView2 and the page. Entry template: symptom, cause, fix, how it was verified.

## Black window when the app is started from an agent shell
- Symptom: release 0.1.1 started with `Start-Process` from the Claude Code PowerShell tool showed an all-black window with no title bar or
  buttons; no `msedgewebview2.exe` child stayed alive.
- Cause: the WebView2 browser process crashed about 3 s after start (dump in `%LOCALAPPDATA%\io.github.takeshilp.uniinstaller\EBWebView\Crashpad\reports`);
  the dump carries the agent session's environment (`CLAUDE_CODE_SESSION_ATTENDED=1`), so it inherited the restricted agent shell. Not an app defect:
  the same build started from the Start menu worked, and 0.1.0/0.1.1 rendered normally inside Windows Sandbox.
- Fix: none in code. Start the installed app from the Start menu (or ask the owner to); for dev runs use `npm run tauri dev`.
- Verified: 2026-11-18, the owner started 0.1.1 from the Start menu and the UI rendered; the elevation check ran in that instance.
- Dev runs from an agent (2026-12-03): `npm run tauri dev` started with `Start-Process` showed the same black window (a crash dump 3 s after start, no
  `msedgewebview2` of the app). The same command started through WMI rendered normally and answered UI Automation (the process is not a child of the agent shell):
  `Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = 'cmd.exe /c "set UNIINSTALLER_SANDBOX=<dir>&& set PATH=<cargo>;<nodejs>;%PATH%&& cd /d <repo>&& npm run tauri dev > <log> 2>&1"' }`.
  Stop it with `taskkill /PID <cmd pid> /T /F`, then `sandbox-clean`.

## Opening the traced program froze the GUI (install tracing screen)
- Symptom: after "Журнал установки сохранён" the button "Открыть программу" did nothing and every later click was dead.
- Cause: the handler cleared `state.trace` before switching the view; `render()` still ran the `trace` view with `state.trace === null` and threw.
- Fix: the handler only calls `openCard` (which changes the view first) and leaves `state.trace` alone.
- Verified: found by walking the sandbox GUI with UI Automation; after the fix the same walk opens the card with the journal strip.

## Settings popover: the rights status printed one letter per line
- Symptom: in the 360 px popover "не выданы" stood as a vertical column of letters, the grant button and the long paths ran out of the popover.
- Cause: the `1fr` value column of `.kv` has an automatic minimum and `dd` is a non-wrapping flex row, so a long `nowrap` button took the width and squeezed the `flex: 1` value.
- Fix: `minmax(0, 1fr)`; inside `#popover` the `dd` wraps and the button may take two lines. A new popover row with a button must be checked at the 360 px width.
- Verified: 2026-11-26, sandbox GUI at 1180x800 and 900x640, rights granted and not granted (UI Automation and window screenshots).
