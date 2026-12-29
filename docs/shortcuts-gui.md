# Known shortcuts: GUI

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This file lists the ones of the window, themes, icons, the
Explorer menu and the portable copy; the index and the other areas are in `docs/shortcuts.md`. Moved here unchanged from docs/shortcuts.md on 2026-12-13 (that file was over 30 KB).

## Program views

- [Saved filters](program-views.md) use at most 40 local entries, names of up to 60 UTF-16 code units and
  queries of up to 512. Revisit these limits with a searchable library.
- A recent date only means that Windows has a recent installation date. Use two manual snapshots when
  installers keep the original date on update.
- Multiple versions are hints based on a reported name and publisher, package family or manager ID.
  Adopt verified product families when available. A sibling supplies no permission to remove anything.

## Other window limits

- Icons (`icon.rs`): monochrome icons get the letter. An MSI program without `DisplayIcon` shows the `ProductIcon` of its `Installer\Products\<squished code>` key (since R3; measured 2026-12-13: 8 of the 26 visible MSI entries have one), a local file only, read as data; an MSI program whose `ProductIcon` is missing still gets the letter.
- Icon cache (`main.rs`): it lasts the session, an updated program shows its old icon until restart.
- The updater (`updates.rs`, `main.rs`, `release.yml`) binds the shown version, URL and signature and rechecks activity before installation.
  Automatic rollback remains unavailable. Revisit after a tested recovery across journal versions. The old manual 0.1.0 to 0.1.1
  transition predates these checks. A [new signed transition](development.md#release) is still required.
- Window (`src-tauri/src/main.rs`, `tauri-plugin-window-state`): the custom maximize button has no Snap Layouts flyout (Windows draws it only for the native button). Upgrade: when Tauri exposes `HTMAXBUTTON` hit-testing for undecorated windows. The saved state covers size, position and the maximized flag only; a window restored onto a monitor that is gone is moved by the plugin to a visible place, not verified here.
- Mica backdrop (`main.rs` `apply_backdrop`, `app.js` `applyTheme`, `styles.css` `html.backdrop`): the backdrop exists only on Windows 11 build 22621 or newer (an own `DwmSetWindowAttribute` call; older builds and Remote Desktop get the opaque cream Прозрачная). Upgrade: none planned for Windows 10.
- Mica floor (`tools/ui-harness/contrast.py`): the glass contrast is measured over the cream window colour and a stand-in floor `#CBCBCB`, not over the real backdrop, which follows the wallpaper. Upgrade: measure over a real dark wallpaper (owner's check in `docs/manual-checks.md`) and add its colour to the script.
- First frame (`tauri.conf.json` `backgroundColor`, `main.rs` `window_theme`): the window layer has one fixed colour until the page applies the stored theme, so a dark first frame is possible before a light theme (Светлая or Прозрачная). Upgrade: write the theme into a small file the shell reads before it creates the window.
- Window minimum (`main.rs` `clamp_to_work_area`): the minimum size is clamped to the work area once, at start; a later move to a smaller monitor is not re-clamped. Upgrade: on `ScaleFactorChanged` or a monitor change.
- Narrow layout (`app.js` `wide()`): below 800 px the detail panel is a focused view, not a side panel; the 720x496 window (the minimum at 125 % text) is only checked by screenshots. Upgrade: a measured layout for the 1366x768 at 150 % case, when the owner's check finds a cut row.
- Explorer menu (`open.rs`, `src-tauri/src/main.rs`, `src-tauri/nsis/hooks.nsh`, [hand-off](explorer-menu.md#the-command-line-and-the-hand-off)).
  - A test keeps the Rust verb and NSIS text equal. The server handles one client at a time with a two-second
    exchange limit. Secondary windows retry ownership every 500 ms. Consider a waitable notification if that delay matters.
    While the page starts, the newest selection replaces the previous one. An acknowledgment confirms transfer only.
  - Empty parent keys under `HKCU\Software\Classes` remain after uninstall. Silent uninstall keeps the off marker
    unless the user deletes application data. Only the classic Windows 11 menu is supported. A top-level entry
    requires a separate decision and a signed sparse package.
  - A mapped DLL may survive the five-second cleanup window as an unregistered temporary file. Setup
    leaves it in the private temp directory or, if that rename failed, in the original installation folder.
    Revisit if long holds are common and the owner approves a longer wait or deferred cleanup.
  - Explorer may shorten long paths to 8.3 names. The pipe accepts at most 65,534 bytes of UTF-16LE.
    The startup watchdog bounds waiting for a window. An acknowledged click still needs the receiving page to start.
- Portable copy (`portable.rs`, `main.rs`, `release.yml`, docs/portable.md, one `// shortcut:` each where the code is the limit): (1) only the exact name `portable` is a marker; (2) a network or read-only folder refuses to start, no temporary profile; (3) operations, quarantine and backups stay on the machine (including the [secondary vaults](volume-quarantine.md)); (4) every SID outside {me, SYSTEM, Administrators, TrustedInstaller, OWNER RIGHTS} is a writer, foreign SIDs on NTFS sticks included; (5) "Run as administrator" on a portable copy is not gated; (6) the location rule applies to portable copies only (`portable::rule_applies`, one line to widen, owner Q2); (7) a marker in the installed folder makes it portable and the NSIS uninstall leaves `portable-data`; (8) the signature AppContainer profile is left behind; (9) a profile with a "Domain Admins" full-control ACE reads as Shared; (10) a mounted volume is judged through its outer path components down to `X:\`; (11) the release zip is attached after the release is public, unsigned, its SHA-256 in the release text, so a short window exists where the release page has no zip (`release.yml`; upgrade: a draft release published after the upload, or a signed zip).
