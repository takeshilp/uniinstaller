# Bugs and pitfalls: the GUI

The Tauri window, WebView2 and the page. Entry template: symptom, cause, fix, how it was verified.

## F5 could drop keyboard focus in Programs and History (2026-12-20)
- **Symptom.** Refreshing from a row or the search field left focus on the document. Deep history rows also lost their scroll position.
- **Cause.** The loading view removed the active control. The next redraw had no key or text selection to restore.
- **Fix.** Carry the key, selection and scroll offset through consecutive keyboard refreshes. Only the current request
  on the same screen may restore them, and only while focus is still on the document. Fall back to the search field if the row is gone.
- **Verification.** `programs18sb` and `history18sb` failed for two quick refreshes, the selected search range
  and the last of 1,000 operations before the fix. All three pass, along with moving focus during the read.

## Export from History could use a previous preview (2026-12-20)
- **Symptom.** Open a preview, go directly to History, open a completed operation and export its report. The request
  could ask for a fresh plan for the previously selected program instead of the displayed operation's report.
- **Cause.** The export action chose a command from a preview flag that could outlive the review screen.
- **Fix.** Only a preview displayed in the review can export a plan. The result uses its operation ID. Ignore a
  duplicate click for the same object and show completion or failure only while that object is still displayed.
- **Verification.** `reads18sb` records the command and ID and holds both a failure and a success across navigation.
  Restoring the old command choice in a disposable copy failed exactly the report assertion.

## A scrolled list requested more icons from the old viewport (2026-12-20)
- **Symptom.** With four reads in flight, the next request could still be for a row at the top after a long scroll.
- **Cause.** The queue followed document order. An initial fix that reordered it on an animation frame still lost a race
  when a pending reply arrived first.
- **Fix.** Mark the queue dirty on scroll. When a slot opens, put the active program and visible rows ahead of the other
  IDs. A read belongs to one inventory. A result for a temporarily detached row can be used again in that inventory.
- **Verification.** `programs18sb` holds all slots, scrolls and releases just one. `icons16sb` filters and refreshes with
  outstanding reads. Both check request order and the four-read limit. Below 800 px the panel replaces the list,
  so the test also verifies that returning to the filtered row reuses the panel icon.

## Backup settings could issue a second history request (2026-12-20)
- **Symptom.** Opening settings while history was still loading could start a second full read of both stores.
- **Cause.** An unrequested history and a pending one both had a null result.
- **Fix.** Settings use the pending request. Explicit refresh still takes precedence, and only its generation can clear
  the pending flag or update the table.
- **Verification.** `reads18sb` holds the first response through settings, starts F5 and returns the old empty result last.

## Filtering hid an unreadable history store (2026-12-20)
- **Symptom.** The expiring filter and a name search could show apparently complete totals or an empty result after a read failure.
- **Cause.** The warning depended on the error row surviving the state and text filters.
- **Fix.** Derive coverage from the selected stores before matching text and states. An empty search names the limitation.
- **Verified.** `history17sb` reproduced both cases and checks that switching to the readable store clears the warning.

## Already missing objects were counted as removed (2026-12-20)
- **Symptom.** A completed operation could show that every object had been removed even if a path was already absent.
- **Cause.** The result counter grouped `notFound` with `removed` and `reverted` and reused that count for the success mark.
- **Fix.** The window, history and report use the core's separate removal and restore facts. Already missing objects
  have their own count and cannot contribute to the success mark.
- **Verified.** `report_history_and_journal_agree_on_mixed_outcomes_without_counting_a_missing_file` and `history17sb`.

## A delayed result refresh could replace the plan after F5 (2026-12-20)
- **Symptom.** The review showed fresh IDs but submitted the previous plan time. The core would refuse that stale request.
- **Cause.** The startup retention sweep refreshed a result by operation ID alone. A rescan preserves the ID and replaces the plan.
- **Fix.** Accept the read only while the same result object is still displayed. Verify that the selection index belongs to the
  current plan before submitting it.
- **Verification.** `review16latesb` holds the old read until after a rescan of the same operation. The timestamp assertion failed
  before the fix. Both the exact new timestamp and the new registry value ID now pass.

## A fresh icon queue revisited the whole list for every reply (2026-12-20)
- **Symptom.** With 2,000 letter tiles, even a batch of instant misses visited 4,002,000 DOM elements in WebView2.
- **Cause.** Each reply called `loadIcons`, which queried every pending tile. A successful read walked the same list again to find its targets.
- **Fix.** Index current tiles by program ID once per redraw. Rebuild the remaining queue from the new DOM, keep up to four pending reads,
  and only fill current, connected tiles. Discard replies from before an inventory refresh.
- **Verification.** `icons16sb` holds responses through search, F5 and opening a panel. The [same WebView2 fixture](review.md#webview2-measurements)
  now visits 2,000 elements once and renders the expected number of images.

## Missing explanation when Chocolatey could not be read (2026-12-20)
- **Symptom.** After a failed inventory read, the scan could show every choice unchecked without explaining the missing source.
- **Cause.** `ops::note_unread` clears defaults for either inventory. The review only checked `packagesUnread`.
- **Fix.** Report `managersUnread` too, preserve the empty selection and mark an incomplete comparison.
- **Verification.** `review16resetsb` checks both failed inventories and a stale plan. The Rust comparison test covers a missing manager.

## The wide keyboard test assumed a side panel at minimum size (2026-12-20)
- **Symptom.** Forcing `keyssb` to 720 by 496 failed its page-length and open-card assertions, including on the unchanged development baseline.
- **Cause.** A short viewport fits fewer rows and below 800 px the card replaces the list with a focused detail view.
- **Fix.** Keep the wide test at its normal size. Exercise the small work area independently in `smallkeyssb`.
- **Verification.** PageDown, PageUp, Delete, Escape, Alt+Left and Ctrl+F pass at 720 by 496. `panelnarrowsb` also checks the scroll position.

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
- The 2026-12-11 Windows Sandbox result had a different cause. See [the guest runtime mismatch](bugs-lab-scenarios.md#webview2-in-windows-sandbox).

## Two dialogs when the WebView2 Runtime is unavailable (2026-12-20)
- Symptom. Starting 0.15.0 in the guest showed the English “Could not find the WebView2 Runtime” dialog immediately and a second Uniinstaller timeout after 30 seconds.
- Cause. Tauri's release build opens a blocking dialog when the loader cannot resolve a runtime. Our timer was still waiting for `setup`, which could never run while the dialog was open.
- Fix. The GUI probes the same loader before building the window. One thread handles both known startup errors and timeouts. Its localized message comes from `nativeStartup`.
- Verification. `cargo test -p uniinstaller watchdog` covers unavailable, slow and successful starts, including a result arriving while the timeout box is open. `own-menu` step 5a checks the native box and exit code inside Windows Sandbox.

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

## Window finder: icons missing, a drop on the wrong tab, a spinner that never ended
- Symptom: the back chevron, the row chevrons and the drop-zone icon of the finder screens were empty; a file dropped on the History tab opened the finder; a reply with an old request number left the "Ищем программу" spinner up.
- Cause: (1) Segoe Fluent glyphs are private-use characters; pasted literally into `app.js` through an editor they were lost, leaving `ic('')`; (2) `dropOk()` tested the view but not the tab; (3) the stale-reply branch of `finderMap` only cleared `busy`.
- Fix: glyphs written as `\uE76B`, `\uE76C`, `\uE8E5` escapes (grep `ic('')` after editing icon code); `dropOk()` also needs `tab === 'programs'`; a stale reply calls `finderIdle()`. A finder reply that opens a card must not leave `view: 'finder'` with `finder: null` (render throws): set the state in the same tick as `openCard`.
- Verified: 2026-12-09, harness `findersb` (31 checks) and the finder shots in dark, light, forced colors and 900 px.

## A missing self-test result looked successful (2026-12-17)
- Symptom. `selftest.py mentrowsself mentionsself` printed "NO SELFTEST OUTPUT" twice and exited with code 0.
- Cause. Both Edge headless modes returned code 0, zero bytes on stdout and zero bytes on stderr. The harness just printed the missing result. The cause inside Edge is unknown.
- Fix. On an empty successful Edge response only, try installed Chrome with a disposable profile. A nonzero browser status, a missing test result or a FAIL line fails the harness. A returned page is never retried.
- Verified. Both registry self-tests printed PASS lines in Chrome. The ordinary `list` shot has no assertions and returned exit code 1 as expected. Edge still rendered all three screenshot themes.

## The headless Edge harness prints nothing from `--dump-dom` (2026-12-10)
- Symptom: `python selftest.py <shot>` printed "NO SELFTEST OUTPUT" for every shot, old ones included; the page itself ran.
- Cause: transient. `msedge --headless=new --dump-dom` returned an empty document on 2026-12-10, most likely while Edge 158 was updating; it worked again on 2026-12-11 (Edge 158.0.4370.61, every flag combination probed).
- Fix: none needed. If it recurs, rerun after Edge finishes updating; meanwhile a self-test can be read from a screenshot (`VT=30000 THEME=dark python shoot.py st-<shot> 1280 1500 <shot>`, then view `target/ui-harness/st-<shot>-<shot>.png`: the PASS/FAIL lines are painted over the page).
- Verified: 2026-12-10 the nine older self-tests and `startupkeyssb` read from screenshots, all PASS; 2026-12-11 `selftest.py exportsb` prints its PASS lines again.

## A switch with the `disabled` attribute loses focus while it works; a reload cleared the retry strip (startup tab, 2026-12-10)
- Symptom: the keyboard focus fell to the body while a switch was busy; after "access denied" the retry strip vanished on the first reload.
- Cause: a `disabled` button cannot keep focus; `loadStartup` reset `sdenied`, the state the strip is drawn from.
- Fix: the busy switch gets `aria-busy` and is ignored while busy; `loadStartup` leaves `sdenied` alone (the retry or a success clears it).
- Verified: `startupkeyssb` (focus stays on the switch, the strip survives the helper-state reload).

## `std::env::args()` panics on a non-Unicode argument (Explorer menu, 2026-12-11)
- Symptom: found in the design review of `--open-path`: a path with an unpaired surrogate, which NTFS allows, made the process panic at startup before any window.
- Cause: `std::env::args()` panics on a non-Unicode argument; `%1` is the file's path verbatim.
- Fix: `main()` uses `args_os()`; `--helper` arguments that are not Unicode exit `helper::exit::REFUSED`, `--open-path` values go through `open::open_values`, and `finder::from_path` refuses a path that is not valid Unicode (`BadPath`), since the reply must serialize.
- Verified: `cargo test -p uni-core --test finder` (`a_path_that_is_not_unicode_is_refused_and_serializes`), `cargo test -p uni-core --test open`.

## A shot named `popmenuuser` did not open the popover in the harness; `findersb` ran out of its budget (2026-12-11)
- Symptom: the new shot `popmenuuser` printed the bare list; after the new checks `findersb` printed "NO SELFTEST OUTPUT".
- Cause: unknown for the name (the `user` substring matched nothing we could find; renaming to `popmenuacct` fixed it); the finder self-test now plays more steps than its virtual-time budget.
- Fix: the shot is `popmenuacct`; `BUDGET['findersb'] = 30000` in `tools/ui-harness/selftest.py`.
- Verified: `selftest.py ... findersb menusb` all PASS.

## Quiet-uninstall mock calls logged twice; `selftest.py` crashed on output on a cp1251 console (2026-12-11)
- Symptom: a self-test saw every `uninstall` and `batch_run` call twice in `window.__calls`; `selftest.py` died with a `UnicodeEncodeError` printing a Russian check name.
- Cause: the `RP-MOCK` block of `mock.js` already wraps `uninstall` and `batch_run` and logs them, so a second mock that logged them again doubled the list; the Windows console code page is cp1251.
- Fix: the QUIET-HANDLERS block does not log those two calls; run the harness with `PYTHONIOENCODING=utf-8`.
- Verified: `selftest.py quietuac quietslowsb` and the 13 older sets (328 PASS, 0 FAIL).

## A tick inside a dialog dropped the keyboard focus; a tall dialog ran off a short window (2026-12-12)
- Symptom: ticking a checkbox in a confirmation dialog (found while building the "installed together" rows) moved the focus to the page, so the next Tab started from the top; with the new block the uninstall dialog at 900x620 was taller than the window and its buttons were out of reach.
- Cause: `renderModal` rewrites the dialog markup and `render()` returns before `refocus` while a modal is open; `.dialog` had no `max-height`.
- Fix: `renderModal` refocuses the control that had the focus after a rewrite (`focusKey`/`refocus`); `.dialog` has `max-height: calc(100vh - 32px)` and `overflow: auto`.
- Verified: harness self-test `iwsb` ("the tick kept focus") and the shots `iwdlgon` at 900x620; the 15 older sets (393 PASS, 0 FAIL with `iwsb`).

## The Mica flag was true on every build; a popover focused a disabled button; the list offset was lost on a redraw (redesign, 2026-12-12)
- Symptom: `app_info.backdrop` was true even where no Mica could be drawn (an older build, Remote Desktop), so a transparent root could show a see-through window; during a running step the settings popover opened without taking the focus; in the headless harness a selection or a theme change reset the list to the top, and "Назад" in the narrow view lost the scroll offset.
- Cause: Tauri 2.12 `set_effects` drops its result, so the flag `true` was set by the call, not by the effect; the popover focused its first `button`, which a running step marks `disabled`; the list offset was kept only by a `scroll` listener, and a scroll event is not delivered between two redraws in every host (the headless Edge with a virtual time budget never delivers it).
- Fix: `main.rs` `apply_backdrop` calls `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)` itself, only for build 22621 or newer, and reports its real result; the page keeps the root opaque unless `html.backdrop` (glass, a real backdrop, no forced colors, no reduced transparency). The popover focuses the first usable control. `render()` reads `#list.scrollTop` back before it rewrites `#main`; the places that mean "start at the top" call `topList()`.
- Verified: self-tests `themesb`, `themebackdropsb`, `themeforcedsb` (the root is opaque with the flag in a contrast theme), `navsb` (the settings popover during a running step takes the focus), `progsb` and `panelnarrowsb` (the offset survives a selection and "Назад"). `cargo test --workspace` and clippy for the Rust part. The real Mica look is an owner's check (`docs/manual-checks.md`).
- Also: the harness `describe_app` answers with the requested program for the redesign shots; the old mock answered `Blue Notes` for every id, which left the panel on "Читаем сведения" for any other row.

## A button that redraws itself while it reads facts loses the focus its dialog returns to (provisioned packages, 2026-12-12)
- Symptom: after the dialog "Не ставить … новым пользователям?" was closed with Escape, the focus did not return to the card button (found by the self-test `provkeyssb`).
- Cause: the first version set `busy` while `provision_info` ran; `busy` redraws the card with the button disabled, so the control that had the focus was gone when `renderModal` remembered it (`modalReturn`).
- Fix: `provAsk` keeps a module flag (`provAsking`) instead of the redraw; the dialog opens in one `set`.
- Verified: `provkeyssb` ("Escape closes it and focus returns to the card button") and `pkgprovkeyssb` ("Escape returns focus to the strip button"); 448 older PASS lines unchanged.

## The trace result screen threw on every render; a button disabled by a busy flag stayed disabled (shared logs, 2026-12-12)
- **`views.trace` done phase.** Symptom: after "Готово" the page stayed on "Сравниваем с тем, что было..." (found by the new `sharedexportsb` self-test; the old `tracedone` shot showed the same). Cause: `const strip = link.type === ... ? `${strip('info', ...)}`` declares a local `strip` that shadows the helper `strip(kind, text)` and reads it in its own initialiser (temporal dead zone, ReferenceError), since the commit "Add install tracing to the GUI". Fix: the local is `linkStrip`. Verified: `sharedexportsb` and the `tracedone` shot render the result. Check any `const x = ... x(...)` in a view when a screen stays on its previous state.
- **A busy flag in a re-rendered button.** Symptom: after a refused import the import button stayed disabled (self-test `sharedsb`, the second refusal did not dispatch). Cause: `disabled` was rendered from `shBusy`, and the catch branch calls `set` (a render) before `finally` resets the flag, so nothing redraws it afterwards. Fix: the guard is in the handler only (`if (shBusy) return`), the button is never disabled by it.
- **An answer that arrives after a screen change dropped the heading focus.** Symptom: `focussb` ("a change of screen puts focus on its heading") failed once the preview loaded its card by itself 100 ms after the screen opened. Cause: `focusKey` keys on an id or `data-*`; the heading has neither, so a redraw of the same screen (`main.innerHTML`) left the focus on `body`. Fix: `render` notes `onHeading` before the redraw and calls `focusHeading()` again when the screen is the same. Verified: `focussb`, `keyssb`, `reskeyssb` and the three `shared*` self-tests all PASS.

## The second footer button of the detail panel was cut off (found 2026-12-13)
Symptom: on a Store package card at the owner's window size (1534 wide) "Удалить приложение…" ran past the panel's right edge. Cause: `#panel .pfoot` put both buttons in one row with `flex: 1`, and `.btn` has `white-space: nowrap`, so neither could shrink below its text. Fix: `flex-wrap: wrap` on `.pfoot`: when both do not fit, the second goes to its own full-width row. Verified: shots `provcard` (stacked, both whole) and `card` (one row, as before) at 1534x800; self-tests panelsb, navsb, progsb 42 PASS.

## Narrow window: buttons past the edge, text squeezed into a column, names cut to a few letters (found 2026-12-13)
Symptom (shots of 30 screens at 900x620, the minimum, and 720x496, the minimum at 125 % text): the bottom bar of a result and of "Найти по окну" pushed its last button past the edge; a strip with a button squeezed its text into a column ("Часть / объектов"); the "Упоминания в реестре" header squeezed its description to two words a line; a list row with pills cut the name to "Audi…". Cause: these flex rows never wrapped, and their buttons, summaries and pills are `nowrap`. Fix (`styles.css`): `#bar` and `#bar .acts` wrap (buttons right-aligned); `.strip` wraps once its text would be under 240px (the button goes to its own line, right-aligned); `.group-toggle` wraps once the title block would be under 240px (summary and badge right-aligned); `.prow .nameline` wraps into a clipped second line, so pills that do not fit beside the whole name are hidden (the card still shows them). Verified: the same screens reshot at both sizes and at 1180x800 (one line as before); self-tests of 19 sets 412 PASS, 0 FAIL.

## Registry mentions from two hives shared one heading (2026-12-17)

- The report counted the same top path under HKCU and HKLM as one row in the same view. Opening the HKCU row also showed machine values.
- The grouping and expansion key contained the group, view and path, omitting the hive. Both now include the hive.
- `mentionsself` initially failed both new checks with one HKCU path and two machine views. It now renders three headings, and opening HKCU leaves both HKLM rows closed.

## A review arrow wrapped to the left on its own (2026-12-17)
- Symptom. At 720×496 the arrow for a two-item usage group appeared alone beneath the tile, far from the status on the right. The registry report also failed at some widths.
- Cause. The badge and arrow were separate children in the wrapping header. Sometimes only the last item ran out of space.
- Fix. `groupStatus` keeps both in one right-aligned flex item. The summary and group name still wrap independently.
- Verified. `mentrowsself` and `mentionsself` check the registry, usage and report headers from 460 through 780 px in 8 px steps. Both tests reproduced the failure. Checked light and dark at 720×496, glass and high contrast at 900×620.

## Scrolling to a lower report moved the entire window (2026-12-17)
- Symptom. Scrolling a registry summary into view in a 1180×800 window moved the title bar and sidebar 345 px up.
- Cause. Absolutely positioned screen-reader descriptions inside the scrolling content had no local containing block. They extended the document to 1758 px for a 705 px viewport.
- Fix. Position `#main` relative to itself so the descriptions scroll with the content.
- Verified. `mentionscsvself` reproduced the extra scroll. Now the main pane scrolls and the window, title bar and sidebar remain at zero. Checked light, dark, glass and high contrast.

## Window controls moved to the left without a mode indicator (2026-12-17)
- Symptom. In a normal session the minimize, maximize and close buttons appeared next to the sidebar.
- Cause. Hiding an empty mode indicator left a single item in a flex row with `space-between`.
- Fix. Give the window control group an automatic left margin.
- Verified. The right-edge check failed in the normal review before the change. `mentionscsvself` and `mentrowsself` cover the ordinary and sandbox windows at full and narrow widths.

## Store refresh and missing source filter (2026-12-17)
- Symptom. When a refresh lost the last Store package, the active filter hid desktop programs and its menu disappeared. Overlapping refreshes could also leave the wrong warning, size or broken-entry marker.
- Cause. Menu choices came only from the latest rows. The package warning used a second enumeration. Responses shared a hidden-program flag across refreshes and sizes were keyed by family alone.
- Fix. Keep the chosen source available, pair rows with their actual read error, and ignore older list and detail replies. Reuse a size only for the same full package name and location. Show the Windows error behind «Подробнее».
- Verified. `pkgrefreshsb` reproduced the missing menu and the untranslated warning. It exercises two rapid F5 requests, stale success and failure, slow sizes, a move, an update, Win32 and WinRT errors, switching back to all sources and retrying. Core and Tauri tests cover the serialized response and the native lookup order.

## Side-by-side Store frameworks and stale cards (2026-12-17)
- Symptom. Several hidden versions shared a selection, folder and size. F5 could also leave the old card and its actions visible after a package moved, changed version or disappeared.
- Cause. A family identifies several framework registrations. The card took the first one. F5 refreshed rows without checking the selected package against the new list.
- Fix. Use [read-only full-name selectors](store-frameworks.md) for sibling frameworks. Recheck the selected package against the current list, including its folder and provisioning, before showing actions. Ignore answers for older cards.
- Verified. Three simulated builds used to have one ID. The Rust fixture now checks each version, its own size, provisioning and operation refusals. Four F5 assertions in `pkgsiblingssb` and `pkgrefreshsb` failed before the refresh fix and passed afterwards. The unchanged package keeps its card. If the app changes between the click and the live lookup, the list refreshes with a notice and a fresh click opens the new build.

## Status badges clipped in high contrast (2026-12-17)
- Symptom. At 960 × 681 the lower border of a badge next to the program name was cut off.
- Cause. The clipped first line allowed for text but missed the extra height of the borders in forced colors.
- Fix. Reserve the height of a padded badge with both borders. Keep wrapped badges below the clip.
- Verified. The original size check failed under forced colors. `pkgsiblingssb` checks each first line and a long name that wraps the marker. Both standard and forced colors passed.

## Stale program filters and dates (2026-12-26)
- Symptom. A reset could leave typed fields on screen. A short editor could scroll away from its focused button. A late size could leave a card for a row that no longer matched. An invalid date could appear as a day in a different month.
- Cause. Live input values differed from the cached markup. A redraw replaced the scroll container. The size reply arrived while the list was inert. JavaScript normalizes out-of-range calendar days.
- Fix. Invalidate the editor markup after typing, retain scroll position, recheck the selected row when the unknown-size view returns and validate calendar dates for the comparison, order and card.
- Verified. `views20sb` checks reset, keyboard focus and both sort directions. `views20latesb` resolves the size while the dialog is open. `filters.test.mjs` checks malformed dates and leap days.

## Late dialogs after navigation (2026-12-27)
- Symptom. A delayed Delete could open over the [Epic report](epic-report.md) or replace an update prompt.
- Cause. A retained program ID survived navigation.
- Fix. Bind confirmations and result views to the active request and screen.
- Verified. `epicguardsb` and `epictransitionssb` cover late replies, errors and ordinary confirmation.
