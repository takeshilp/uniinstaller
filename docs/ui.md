# UI: screenshots, harness and style

How the GUI is checked and the style it follows. Split out of docs/development.md on 2026-12-07.

## Screenshots
Keep the script outside the repo. Capture only the app window: find it by title, `SetProcessDPIAware`, then `PrintWindow(hwnd, hdc, 2)` into a bitmap (it
renders the window itself, so windows on top of it do not leak into the image; `CopyFromScreen` of the window rect does include them).
Driving the sandbox GUI without touching the mouse: UI Automation (`System.Windows.Automation`) reaches the app window; buttons and checkboxes answer
`InvokePattern` and `TogglePattern` by name; the native file dialog is a child `#32770` whose list items answer `InvokePattern` (the file-name field does
not). The expandable group headers are plain `div`s without a pattern: post `WM_MOUSEMOVE`, `WM_LBUTTONDOWN` and `WM_LBUTTONUP` (or `WM_MOUSEWHEEL`) to
the `Chrome_RenderWidgetHostHWND` child with `PostMessage` (client coordinates of the screenshot).
Real-system screenshots: list, card, confirmation modal (opened and cancelled) and preview only.
Design checks of the UI: the headless-Edge harness in `tools/ui-harness/` (see "UI harness" below) with a mocked Tauri IPC renders any screen from `ui/` by name (`?shot=<name>&theme=dark|light`), in five sets: dark and light at 1280x860, forced colors (`--force-high-contrast`), narrow 900x620 (the window minimum) and wide 1920x1080. Three self-test shots (`focussb`, `keyssb`, `reskeyssb` for the result screen of per-item restore, with the mocks `rsel0 rsel1 rsel2 rlinks rmixed rintr rpurgeintr rbusy rhist`) press keys and print PASS/FAIL lines for focus, dialogs, the keyboard model, the menus, batch order and Mica; run them after any change of `render()`, `set()` or the keyboard block. Mica is not drawn by `PrintWindow`: capture it with `CopyFromScreen` of the window rect while the window is topmost, and discard the image if anything else shows at its edges.

## UI harness
`tools/ui-harness/` (dev only, never shipped, Python 3 and Microsoft Edge): renders the real `ui/` in headless Edge with a mocked Tauri IPC.
Output and scratch go to `target/ui-harness/`. Run from Git Bash in that folder:
- `python shoot.py <name> [w h] [shots...]` -> `target/ui-harness/<name>-<shot>.png`; env `THEME=dark|light`, `EDGE_FLAGS=--force-high-contrast`.
- `./sets.sh <tag> <shots...>` -> the five sets (dark, light, forced colors, narrow 900x620, wide 1920x1080) in `target/ui-harness/shots/`.
- `python selftest.py exportsb focussb keyssb reskeyssb bkupsb rpsb rprights` -> the PASS/FAIL lines of the list export, keyboard, focus, dialog, backup-settings and restore-point self-tests (195 PASS, 0 FAIL on 2026-12-09; `rpsb` 48, `rprights` 5; `rpsb` needs the per-shot budget in `BUDGET` of `selftest.py`). The restore-point shots: `rpdialogsb`, `rpneeds`, `rpfailsb`, `rpresultsb`, `rpresultfailsb` (the sandbox mock `RP-MOCK` in `mock.js` plays every outcome). Arrow keys on the period radios are emulated there (focus + checked + a synthetic `change`), because synthetic key events have no default action.
- `python evalshot.py <shot>` -> console errors of one screen; `python sheet.py <out.png> <cols> <png>...` -> a contact sheet.
- `python contrast.py` -> WCAG ratios of the palette; exit 1 when a pair is below its minimum.
`mock.js` holds the screens: `?shot=<name>` clicks through to one; a name ending in `sb` runs in sandbox mode. Test data only, no real names or paths.
When `app.js` gains a command, add its mock there, or the screen that calls it renders an error.

## UI style
Plain CSS in `ui/styles.css`, tokens in `:root` (dark, the default) and `html[data-theme=light]`. `app.js` sets `data-theme` from the stored choice (`localStorage`
key `uni-theme`: `light` or `dark`; absent means follow Windows, live through `matchMedia`). `localStorage` key `uni-restore-point` (`'1'` or absent) is the remembered choice of the restore-point box on the uninstall confirmation (docs/restore-point.md); the point phase is `running` with `runPhase: 'point'` (no Back, no stop), its failure is the dialog `pointfail` (focus on Cancel), and the result strip comes from `op.restorePoint`. Never write a colour outside the tokens.
- **Surfaces:** `--bg` window, `--surface` cards, `--surface2` raised layers (dialogs, popover, toast) and secondary buttons. Layers are separated by a 1 px
  `--stroke`, not by shadow; `--shadow` only on raised layers. Radii: `--r-sm` 4 px (buttons, inputs, checkboxes, pills), `--r-md` 8 px (cards, dialogs, tiles),
  `--r-full` only for the round "done" mark.
- **Accent:** the Windows accent colour (CSS system colour `AccentColor`), set by `applyAccent()` only when it keeps 3:1 against `--bg-base` and `--surface` and
  a text colour reaches 4.5:1 on it (white first, then near black); otherwise the stylesheet's green stays. Not applied in forced colors (system colours rule there).
- **Meaning:** success green, info blue, warn amber, danger red; a strip has a 3 px coloured left edge and an icon (CSS `::before`), so colour is never the only cue.
  Accent colour is for actions and selection only, never for status.
- **Type:** four text sizes (12, 14, 20, 28 px: `--fs-*`) and two weights (400, 600); Segoe UI Variable Text up to 14 px, Display from 20 px; icon glyph sizes are separate.
  Sizes in columns use `tabular-nums`. Spacing is a multiple of 4.
- **Motion:** functional only, 83 ms fades (`--t-fast`), no press scale, no shimmer. A wait longer than 200 ms shows an indeterminate bar with what is loading
  (`loadingBlock`, the delay is CSS). Under `prefers-reduced-motion` the fades stay, movement stops.
- **Waiting and next steps:** every wait names the program (`Ждём деинсталлятор «…»`, `Ищем остатки «…»`); a step the core does alone (apply, restore, retry) is the screen `working` (`runOp(cmd, args, kind)`: title, program and item count, an indeterminate bar, no Back; an error returns to the previous screen). After an uninstaller that did not start or did not remove the program, the outcome offers the next steps (removal by path with the install folder as a hint, leftover preview, back to the list); the exit code is shown only when it is not 0.
- **Errors and numbers:** no English text of the core or Windows reaches the user. `humanError` (one place, `app.js`) maps fixed core texts (`S.errors`, `S.statusDetail`), OS errors by their number (`(os error N)`, `S.osErrors`; the number is the same on every Windows language) and any other English text to one generic sentence; the raw text stays behind a "Подробнее" disclosure (`moreBlock`, `strip(kind, text, btn, raw)`). Text that already has Cyrillic (a localized Windows message) is shown as it is. Dates `yyyymmdd` of the card are long dates; counts and sizes go through `Intl.NumberFormat('ru-RU')` (`N()` in `strings.js`, `nf` in `app.js`). The who-references field error is tied to the input (`aria-invalid`, `aria-describedby`), and one button ("Найти ссылки", "Проверить снова" after a result) runs the search.
- **Copy and density:** a strip is one sentence; the rest is a pair `[sentence, detail]` in `strings.js` and sits behind "Подробнее" (`strip(kind, text, btn, raw)`; the strips of the plan went from 666 to 243 visible words). Technical rows of the card (id, registry entries, commands) are behind "Технические сведения"; no score or registry hive is shown in plain lines (the points stay in the row tooltip). Dialog buttons say verb and object ("Удалить службы и задачи", "Вернуть значения"). Banners stack (at most 3, each with its own dismiss, actions never wrap). The list toolbar is one row: search, "Показать скрытые", "Выбрать несколько" and a menu "Ещё" (who references, removal by path, trace; `role=menu`, arrows, Esc returns to the button). Rows are 46 px; at a window height up to 760 px the subtitles hide (`.hideshort`), so 900x620 shows 8 programs or 3 review groups.
- **Review and result:** the review header is the selected size ("к удалению") with "из N найденного" muted; a preview has no checkboxes (rows are the Tab stops, Enter shows the file) and its primary action is "Запустить деинсталлятор" (confirmation on the card), export only in the header. A row shows all its evidence and the block reason as text (no hover needed). The result bar has one primary ("Готово"), "Восстановить всё" as the visible undo, and a menu "Ещё" (export, delete the backup in `danger`); `.btn.danger` is solid red with `--on-danger`, the purge dialog uses it. A per-item restore (roadmap) goes into the `.rowend` slot of a result row.
- **Settings popover:** a `role=dialog` (focus moves in, Tab stays inside, Esc returns to the gear). Rows: version, one "Права администратора" row (state and its button; "есть" when the program itself is elevated), data folder with a labelled "Открыть папку" button (long paths break after a backslash via `pathWbr`, never one letter per line at 360 px), the theme group (radios: Как в Windows, Светлая, Тёмная; applied live and stored in `uni-theme`, "Как в Windows" clears it), the "Клавиши" disclosure (the table `S.keys`, kept open over redraws), the backups group (switch "Удалять старые копии автоматически", period 7 to 3650 days, a total line and a message slot; see `docs/backups.md`, "Settings file") and the update check.
  The backups group is a form inside the popover and is edited without a redraw: its markup is built only from the stored `state.bk`; the draft lives in the DOM and in `state.bkDraft`, a `change` handler writes it, and the fixed slots `#bktotal` and `#bkmsg` are filled in place (`fillBkSlots`). After a real markup rewrite the focus returns by `focusKey`, falling back to `bkFocusFallback`, never to the heading.
  A confirmation dialog over the popover (`bk-confirm`, shortening the period or turning the switch off) makes `#popover` inert; the outside-click handler ignores `.overlay`, and on close the focus returns to "Сохранить" (`#bksave`) or the checked radio.
- **Batch order:** while picking, a ticked row shows its number (the tick order); on the confirmation screen the rows are one Tab stop with up/down buttons and Alt+Up/Down. The core accepts only the exact shown order (`batch::confirmed`), so a move calls `batch_prepare` again with the new order and the screen shows what it returned (no Rust change).
- **Mica:** `html.mica` makes only `--bg` transparent; cards, dialogs and the popover keep opaque surfaces, so their contrast numbers hold. Text directly on the window colour has no measured number (see `docs/shortcuts.md`).
- **Forced colors** (Windows contrast themes): the last block of `styles.css` maps every token to a system colour, so meaning rests on borders, icons and shape: strips keep their
  icon and a thick edge (danger thicker), pills and badges get a border, the selected tab and the primary button are `Highlight` with `HighlightText`, checkboxes are native.
  Chromium paints a Canvas plate behind text on a non-Canvas system colour, which hides `HighlightText`: those two elements use `forced-color-adjust: none` with their own pair.
  Check with the harness flag `--force-high-contrast` (see Screenshots), never by guessing.
- **Redraw and focus:** `set()` redraws `#main` and `#bar` completely, so never keep a node across it. `render()` remembers the focused control by id or `data-*` attributes
  (and the caret of a text field) and refocuses it; after a change of screen the focus goes to the new `h1`. The popover, dialog, toast and banner go through `setHtml`, which
  skips markup that did not change (focus, scroll and a running fade survive). Every confirmation uses `dialogHtml` (focus on Cancel, the page behind is `inert`, Tab wraps,
  Escape closes, focus returns to the control that opened it). A group of the review is `h3 > button[aria-expanded]` with its checkbox beside it, not inside it.
  Status for screen readers goes through `announce()` (polite `#live`, assertive `#alert`); a toast is announced, stays while hovered or focused, and has a close button.
  The harness self-test `?shot=focussb` (`tools/ui-harness/selftest.py focussb`) checks these rules.
- **Keyboard:** a list is one Tab stop (roving tabindex, `data-rove` holds the item selector, `data-before` the field above): the program list (`#list`), the history
  (`#hlist`) and the review (`#revlist`: group checkbox, group button, row checkbox). The shortcuts live in one place, the block "keyboard" of `app.js`, and are
  listed to the user in `S.keys` (the settings popover): Ctrl+F or any letter (search on the list and the history), arrows, Home, End, PgUp, PgDn, Enter (open; on a
  review row show the file), Space (tick), Right and Left (open and close a review group), Ctrl+A (tick a group), Delete (uninstall confirmation for the focused
  program), Esc (dialog, popover, search text, selection mode, then back), Alt+Left (back), Alt+Up and Alt+Down (move a program in the batch queue on the confirmation screen), F5 (reload list or history; the page itself never reloads). Screens that wait
  for something or hold a running step (loading, running, a trace between snapshots, the forced check, a running batch) do not go back by key.
  The list order (name, size, install date; a second press reverses it; missing values last) is stored in `localStorage` key `uni-sort`.
- **Cursor:** the arrow for buttons, the hand only for `.link`.
- **Focus:** `:focus-visible` only, a 2 px `--focus` ring plus a 1 px ring in the window colour; never removed.
- Status texts are stored in capitals in `strings.js` and shown as sentences by CSS.
- **Contrast (measured with `tools/ui-harness/contrast.py`, which reads the tokens from `styles.css`; WCAG ratios; text needs 4.5, control borders and UI 3):** dark: text/bg 15.5, muted/surface 5.9, muted/surface2 5.3,
  faint/surface2 4.8, on-accent/accent (green) 11.6, `--stroke-strong`/surface 4.4 and /surface2 3.9, success/info/warn/danger text on surface 8.9/7.2/9.0/5.5, and on
  their tints 6.8/5.7/6.8/4.5 (lowest). Light: text/bg 15.5, muted/surface 6.6, muted/bg 6.0, faint/bg 5.1, on-accent/accent (green) 6.3, `--stroke-strong`/bg 4.6,
  success/info/warn/danger on surface 6.3/6.1/5.9/6.6 and on their tints over bg 5.0/4.8/4.7/5.1 (lowest). `--stroke` is decorative (1.3 to 1.5 against its surface).
