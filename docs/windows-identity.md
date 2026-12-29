# Windows identity and upgrades

From 0.24.0 the application, window, installer, Explorer command and new shortcuts use **Uninstaller**.
The old spelling **Uniinstaller** still appears in Windows paths. Leave those paths in place.
For a portable copy, keep `portable-data` and the empty `portable` marker alongside the original executable names.
See the [portable storage rules](portable.md) before replacing any files.

## Stable values

| Purpose | Value or rule |
| --- | --- |
| Per-user installation | `%LOCALAPPDATA%\Uniinstaller` by default. A recorded custom location takes precedence. |
| GUI and companion | `uniinstaller.exe` and `uni.exe`. Old links, command lines and sibling lookups keep working. |
| Registration under HKCU | `Software\Microsoft\Windows\CurrentVersion\Uninstall\Uniinstaller`. Only the displayed name changes. |
| Install location and menu preference under HKCU | `Software\github\Uniinstaller`, including the `ExplorerMenu` opt-out |
| Explorer verb | `shell\Uniinstaller` for each of the [three classes](explorer-menu.md). The caption reads “Удалить через Uninstaller”. |
| Profile and app ID | `io.github.takeshilp.uniinstaller`. Keep the WebView profile, protected store, quarantine prefixes, mutexes and AppContainer names. |
| Updates | `takeshilp/uniinstaller`, the existing production verifier, platform keys and feed. From 0.24.0 use `Uninstaller_<version>_x64-setup.exe`, its `.sig` and `Uninstaller_<version>_x64_portable.zip`. |

Existing journals retain their exact bytes. The UI recognizes earlier message keys while showing the new name.
[History compatibility](history-compatibility.md) has separate rules for newer data formats. Avoid running older
versions against a live store after an upgrade.

## Installer maintenance

Tauri derives the default path and the two registry keys from `productName` before installation hooks run.
The [custom NSIS template](../src-tauri/nsis/installer.nsi) separates `PRODUCTNAME` from `INSTALLIDENTITY`.
It keeps the legacy WiX lookup and Run value name and never deletes an executable named by a registry value.
Only per-user installs with the existing executable, manufacturer and flat Start menu are supported.

The [hooks](../src-tauri/nsis/hooks.nsh) check ordinary shortcuts against the full executable path.
They move a matching old link only if the new name is free. If another application owns that name, its link
and the old working link stay in place. A plain install creates a private link and copies it with no replacement.
An update keeps missing links absent. A full uninstall checks both names and leaves unrelated targets alone.
Pinned, manually renamed and redirected links remain outside this migration.

The baseline is the [Tauri Windows installer template](https://v2.tauri.app/distribute/windows-installer/#installer-template-1)
in `tauri-bundler` 2.10.5, used by `@tauri-apps/cli` 2.12.5. The upstream file
`src/bundle/windows/nsis/installer.nsi` has SHA-256 `d00089d3b1a2c4a30d7b6e098079100cb8f25e980f84d4515aca4597b95e967d`.
Keep the [MIT notice](../src-tauri/nsis/LICENSE-MIT). When the CLI changes, compare its bundled template and
`utils.nsh` with the baseline, port the identity, shortcut and [classic handler](explorer-menu.md#current-registration) changes, check the generated script
and rebuild both packages. Retain the UTF-8 BOM in `hooks.nsh` for Cyrillic strings.

## Verification

- Run `nsis_hooks_match_the_core`, the Node branding tests and the release checker fixtures. Check both name prefixes
  with the host launch fixtures. Verify the PE product name, installed binary marker, portable contents and signatures.
- In the disposable [own-menu scenario](lab-scenarios-managers.md), check the single legacy registration, both links,
  the disabled menu, an occupied new name, a foreign legacy link and a deliberately removed shortcut.
- Repeat the [signed handoffs](update-compatibility-lab.md) with the actual candidate in fresh guests.
  Verify settings, history, both stores, relaunch arguments and interrupted-update repair. The old 0.15.0 sender
  can forward a previous Explorer selection once. Cancel it and check that nothing ran or reappeared.
- To undo the source change before publication, revert the rename as one commit and invalidate its package evidence.
  Never replace a published tag or roll back live data by installing an older reader.
