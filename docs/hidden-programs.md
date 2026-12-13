# Hidden programs

What is listed as hidden, the hidden twins, the hidden confirmation and the shared-component warning (`inventory.rs`, `ops.rs`). Moved here unchanged from docs/safety.md on 2026-12-13 (that file was over 30 KB); the safety rules are in `docs/safety.md`.

## Hidden programs (`inventory.rs`, `ops.rs`)
- What is listed. `list_apps(env, include_hidden)` returns the programs Apps & Features lists; with `include_hidden` it adds entries with `SystemComponent=1`
  (`HiddenReason::SystemComponent`) and entries with a non-zero `NoRemove` DWORD (`HiddenReason::NoRemove`, roadmap 14 round 3, U2: Settings hides their remove
  button; `SystemComponent` wins when both are set; a REG_SZ `NoRemove` is not read; on the owner's machine 16-17 entries, Microsoft Edge the only visible one that
  moved to hidden; an older build lists an operation of such a program as `Broken`). Nameless entries, updates (`ReleaseType` update, hotfix, security update) and `ParentKeyName` children stay
  invisible and are not other apps. Measured on the owner's machine (read-only, 2026-11-18): 344 Uninstall keys, 94 visible programs, 188 `SystemComponent`
  entries (Visual C++ and .NET runtimes, SDK parts, Visual Studio MSIs, ASUS and RGB HALs, 19 NVIDIA components, Python and PowerToys MSIs, the WebView2
  Runtime), 62 nameless keys, no named entry with `ParentKeyName` or an update `ReleaseType`, no hidden twin of a visible program and no hidden folder equal to,
  holding or inside a visible app's folder.
- Twin rule. Visible entries are deduplicated first; a hidden entry equal to a listed program (name, version, uninstall command, folder) is dropped, so
  `list_apps(env, true)` is the default list plus hidden extras and ids and sources of visible programs never change.
- Callers. `true`: `find_app` (so `describe`, `preview`, `begin` see hidden targets), `ops::others` (scan and apply) and the verify step of `apply`.
  `false`: the GUI list unless the toggle is on, `uni list` unless `--hidden`, and `trace::link` (a hidden component installed alongside never links).
- Guard. `ops::begin(env, id, hidden_ok)` refuses a hidden entry unless `hidden_ok`; the GUI sends it only after the user ticks the confirmation. One
  confirmation for every hidden entry; no publisher rule (publisher text can be spoofed and is localized) and no bundle rule.
- GUI. The programs screen has a per-session "Показать скрытые" toggle; hidden rows carry a warning pill, the card a warning strip, and the uninstall
  dialog a checkbox that keeps "Запустить деинсталлятор" disabled until ticked.
- Looks like a shared component (roadmap 14, U3). `InstalledApp.shared_component` is set by `inventory.rs` from `installed_with::looks_shared` (name words such as
  runtime, redistributable, sdk, driver, java, directx, as `installed_with::why_not` uses them, plus framework, prerequisites, codec, Npcap and the .NET host and pack names, for the warning only), for visible and hidden registry programs alike. It is a hedged
  warning only, never a block and never a new checkbox: the single confirmation and the batch confirmation (a pill per row, one strip) say "похоже на общий
  компонент" and name no kind, because the rule also matches SDK rows and standalone words. When the dependents strip (`dependsOn`) already shows, the component
  strip is not added to the single confirmation. `uni prepare` marks the entry line. Packages, manager rows and forced targets keep `false`. Misses and false
  positives are in docs/shortcuts.md "Hidden confirmation".
- Bundles. A hidden MSI of a WiX Burn bundle leaves the bundle installed and visible, so the bundle's anchors block shared leftovers; the MSI's own folder
  children are offered at Review and never preselected. A hidden target that is itself a `ParentKeyName` parent: its children are not other apps and only
  `app.sources` are offered.
- Effect of counting hidden programs as other apps (real data, preview dump of the 94 visible programs before and after, 2228 lines): one candidate changed,
  the PowerToys (Preview) x64 settings folder `...\AppData\Local\PowerToys` went from Weak to Blocked (`SharedWithOtherApp`, it contains the install folder of the
  hidden PowerToys MSI); nothing else, no install-folder status changed. Preview of the 188 hidden programs: 929 candidates, 15 preselected (all Safe), no errors.
- Lab proof: `shared-suite-hidden` (the nested plugin hidden) was FAIL before the change (run 20261118-235415, 7 unblocked offers removed) and PASS after
  (run 20261119-000039).

Look-alike folders as candidates (docs/lookalike-names.md "Removal", switched off): the group `lookalike` is always Weak (`W_LOOKALIKE = 15`, below `REVIEW_AT`, a `const` assert), preselected like every unblocked row (D1), `--confirm-lookalike` is accepted and ignored; a folder another listed program names (equal name, tool-prefix parent, sibling token, a child named like it), another program's install or settings folder, the install folder's family, and Epic's install records block it; every read fails closed.
