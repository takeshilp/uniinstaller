# Known shortcuts: scan side

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This file lists the ones of the scan side;
the index and the other areas are in `docs/shortcuts.md`. Moved here unchanged from docs/shortcuts.md.

- Other users (`profiles.rs`, `env.rs`, one comment per item): report only; the list is in docs/profiles.md.
- References (`references.rs`, `scan.rs`, `app.js`, one comment per item): report only, except the handler shells below; the list is in docs/references.md. An MSI without an install folder gets only literal Run commands for absent EXE key files on local NTFS. Extend on a measured miss. [Parallel class reads](references.md#parallel-class-views) cover the first two CLSID roots. Measure before adding workers for user roots.
- Handler shells (docs/handlers.md, one comment per item in `references.rs`, `safety.rs`, `scan.rs`, `ops.rs`): only handler shells are removable; both hives since 2026-12-04; shared Windows bases, SystemFileAssociations, `Directory\Background` and extension keys are no shape; a shell with another program's verb or other commands in the other root is blocked whole; only dangling commands are offered (a rescan offers the rest, a file-only forced target gets none); an existing shell of a removed item is left untouched at restore; compare then delete by name; the Explorer notification is not verified; a shell with a `ddeexec` verb is report only; the owner and user-dependent-text rules are for HKLM and the own root only; the system environment is read once per process (`expand.rs`).
- Rescan hint (`ops.rs` `rescan_may_find`, docs/handlers.md "Rescan hint"): the count is an upper bound (it does not judge K2's every-command rule or whole protocol keys), so the window shows no number; only `Block`s with a `path` (usage traces, firewall rules, handler commands) are counted, not Steam, MSI or package blocks; services blocked only by dependents this apply removed (`sysobj.rs`) are not counted; upgrade: judge a counted shell as K2 does if users see a hint that finds nothing.
- Who references this file (`who.rs`, `app.js`, one comment per item): report only; the list is in docs/who-references.md.
- Other volumes (`scan.rs`, `volume.rs`). A read-only probe must verify fixed local NTFS and a safe vault.
  Any unsupported drive stays blocked. See [0.19](volume-quarantine.md) and [legacy D2](no-copy.md).
- Your files (`launcher::doc_places`, docs/launchers.md): Documents places only (`Documents\<name>`, `My Games`, `Saved Games`), no Public Documents, no OneDrive copy when Documents is not redirected, no other drive; upgrade when users report files elsewhere.
- Look-alike folders (`lookalike.rs`, docs/lookalike-names.md): removal of `otherVendor` and `squashed` rows is on since 0.11 (Weak, pre-checked since D1), `suffix` and `noPublisher` are report only; the data warning is every `LocalLow` row plus the save marks, so a `Roaming` or `Local` folder that keeps user data under other names (a VPN client's configurations) is offered without it; the anchor side knows registry programs only (a portable tool or a mod manager with a game-named folder, and the publisher folder of a ProgramData row, are not anchors); a forged row is judged as `otherVendor` or `squashed` with empty remainders; the Epic records block reads `Data\Manifests\*.item` only (one launcher); `UserDataLikely` knows five folder names and `steam_autocloud.vdf`; the walk stops at 10,000 entries and a plan offers 20 rows; folders only (no registry key by look-alike name); two levels only; registry programs only (no forced removal, package, Microsoft or manager program); the suffixes `-updater` and `-desktop` only; the generic-word list and the tool-manager list come from one machine; Microsoft is recognized in English and Russian only (`scan::is_microsoft_any`); the sibling guard compares whole words of the other programs' names (`orphans::rules::tokens`, words under three letters are not compared), so a program whose name shares a rest word hides the row (fails closed).
- Launchers (`launcher.rs`, `native.rs`, `scan.rs`, one comment per item, docs/launchers.md): the bare `steam://` form (no exe) is not supported; a cancel in Steam's dialog is not seen (the wait ends on the user's stop or the timeout); completion is the acf plus a stable folder, not Steam's own event; an elevated process with Steam not running is refused (`STEAM_START_FIRST`); operations made before the feature get no Steam places; Steam's `.url` shortcuts, `compatdata` and other games' stale empty keys are not offered; saves are found by name in Documents only (see the "Your files" line above); secondary leftovers follow the [0.19 volume rules](volume-quarantine.md); the lab has no unelevated cold run.
- Browser extensions (`browser.rs`, `browser/list.rs`, `browser/list/sources.rs`, `browser/xpi.rs`, `ops/browser.rs`,
  [source reports](browser-extensions.md#extension-sources-022-h-2)).
  - Brave, Vivaldi, Opera, Yandex and Mozilla roots are unmeasured. Fork detection uses the known `StartMenuInternet`
    layouts. A running process is matched by executable name. Measure additional layouts and executable paths before extending this.
  - Policies are read in the 64-bit view and remain protected in both views. `ExtensionSettings`, `policies.json` and
    `ExtensionInstallAllowlist` are outside the parser. Add read-only associations when their formats are measured.
  - An external host manifest is left in place. Its key is offered only for an executable inside the program folder.
    Older records lack an ID tie. Protected operations ignore HKCU during capture. Registration backups exclude profile data.
    Normal claim checks reread hosts and keys. Consider a per-scan cache only after measuring that path.
  - Limits include 64 KiB per host manifest, 16 MiB per profile JSON, 64 local policy files of 4 MiB each, 5,000 names
    per registry root, 100 profiles per browser and 5,000 extensions per profile. An overflowing registry root disables
    manager changes. The report shows up to eight examples per source. Revisit paging with larger samples.
  - Firefox opens `about:addons`. The [bounded XPI reader](browser-extensions.md#firefox-archives) reads only a
    conventional profile archive. No distribution or installation-folder archives, other users' profiles, or profile edits.
    The manager has synthetic fixtures only. A dedicated guest profile scenario is still pending.
- Threaded walk (`paths.rs`): a tree over 500 entries with a read error, more entries than the limit or two uninstaller names is walked again sequentially (that order decides those results); make it order-exact if such trees are common.
- Aliased install dirs (`scan.rs`): 8.3, trailing-dot, junction or SUBST install paths are rejected.
- Shared references (`safety.rs`): registry text is matched as normalized text, so 8.3 and other alias spellings, folders reached through a junction or SUBST (anchors are canonical), comma-separated lists, a folder followed by arguments without a trailing backslash and unexpanded REG_MULTI_SZ items are missed; resolve each path-like token if a lab run or user report shows one slipping through.
- Shared containers (`scan.rs`): a key or settings folder shared with another app is blocked whole, so the target's own values and files inside it are not offered; add per-value and per-file candidates if lab recall asks for them.
- Shared apps without a folder (`scan.rs`): an app with no InstallLocation whose uninstaller and icon do not share a folder is not seen by the reference rule; a stale entry of an older version of the same product blocks the target's version-free settings (fail closed).
- Settings key case (`safety.rs`): `key_holding` compares with `RegPath::same` (ASCII case) and `below` (Unicode case), so non-ASCII names that differ only in case are not seen as equal; compare lowercased paths if one shows up.
- Scoring (`safety.rs`): weights and the DOC_EXT / DATA_DIR_NAMES lists are not calibrated.
- Windows Installer evidence (`msi.rs`, `scan.rs`, `ops.rs`, one comment per item in the code): the list is in docs/msi.md; MSI apps with an empty InstallLocation are covered only through it.
- Install tracing (`trace.rs`, one comment per item in the code):
  1. Attribution: none per process (no ETW or driver); background writes in scope enter the delta. Reverts need a reference to the program's folder and
     trace-only objects away from it score +50. Upgrade with ETW in the elevated helper.
  2. Session memory: the "before" snapshot stays in memory for the whole session (about 190 B per object), the second capture is streamed; an app restart or a
     reboot loses the session. Persist the "before" snapshot for installs that span a reboot.
  3. File comparison by size + mtime only; hash files in the install zones if a lab run shows a miss.
  4. Not captured: Classes, Services, scheduled tasks, `HKCU\Environment`, `SOFTWARE\Microsoft` (except Uninstall, Run, RunOnce, App Paths), desktop subfolders,
     protected trees, temp, other users, install folders outside the zones. Add with the stage-3 adapters.
  5. Noise rules are folder names below the capture root; there are none for the registry.
  6. Linking needs exactly one new visible Uninstall entry; updates, reinstalls and bundles stay unlinked.
  7. Hidden components make a journal untrusted only after the program's own uninstaller ran; the card and the preview do not check them.
  8. `find_for` parses every journal, newest first; add an index if users keep hundreds.
  9. Journals in the user store are user-writable and hold the previous data of attributable values in clear text: the checksum and the `Altered` check catch corruption and partial edits, not a same-user forgery that recomputes both (out of the threat model; an elevated process reads only protected-store journals). Upgrade: a keyed MAC with a DPAPI-wrapped key, together with the manifests, once either gets a reader with more rights than its writer (tracing through the helper).
  10. Revert shapes: named Run values, App Paths default values and vendor keys only, and only when the new text points into the confirmed install folder; no
      reverts without a confirmed folder.
  11. Modified files and deleted objects are report-only (no content backup); deleted paths are stored in lowercase.
  12. A trace-created folder that is blocked as a whole hides the heuristic children inside it (same class as "Shared containers").
  13. The weights +100, +50 and +50 are not calibrated.
  14. Lab coverage: one per-machine NSIS trace scenario; add traced MSI and per-user scenarios. Mark-of-the-Web is checked by hand only
      (`docs/development.md`).
  15. Downgrade: 0.1.x lists schema-2 manifests that use the new variants as Broken.
- Installed together (`installed_with.rs`, `app.js`, one comment per item in the code, docs/installed-with.md):
  1. `journal_mates` parses every journal on each call (as `find_for`); add an index if users keep hundreds.
  2. Scope: only installs traced through Uniinstaller give mates, and only journals the process may read (`store_guard`); untraced bundles are not found
     (the time rule was measured and rejected); a background install monitor (3q) would give the same evidence.
  3. Exclusions by name words: a driver or runtime named without them ("Realtek USB Audio") is suggested (never pre-ticked); upgrade: driver-store links or
     MSI UpgradeCode families.
  4. Microsoft is never suggested, even when a traced installer created it (VS Code bundled by another installer).
  5. `pub_key` has one suffix list; two spellings beyond it count as different publishers.
  6. A mate's key that a later, different install re-created under the same name is not detected.
  7. No block on the outcome, the card, the batch confirmation or a batch result.
- Store and MSIX apps (`msix.rs`, `inventory.rs`, one comment per item in the code, details in docs/store-apps.md):
  - Only [side-by-side frameworks](store-frameworks.md) have full-name selectors. Family lookups refuse ambiguity.
    Add read-only selectors for other package kinds if multiple ordinary registrations for the same user and family are observed.
  - WinRT lacks `NonRemovable`. System-signed packages are blocked by their signature. Two Store-signed families measured on build 26300 (`msix::NON_REMOVABLE`) get a warning on the card and in batch confirmation. Different builds or `Set-NonRemovableAppsPolicy` can make the warning unnecessary or leave it missing. Review the families against `real_system_packages` and lab rule 41.
  - Only the current user's packages are listed. Upgrade: with other users' packages (roadmap 11).
  - Dependencies and the App Installer source are read for one package (card, `find_app`), not for the list; dependents are computed when a removal is confirmed. Upgrade: if the list needs them.
  - [Registry and package rows](store-apps.md#parallel-program-list) are read concurrently since 2026-12-17. The source merge order and final sort stay the same.
  - Package logos are PNG files inside the package only (the plain or the first scale-qualified file); another format or a missing file keeps the letter tile. Upgrade: render other formats.
  - Package sizes are lazy. The GUI reuses sizes for the same family, full name and installation path until the session ends. Unknown sizes sort last. Revisit if changes in place are observed without a package update or move.
  - Every scan reads packages afresh. [Ownership checks](store-apps.md#ownership-read) skip app-list entries, logos and installation dates. The list still reads all presentation fields. Upgrade after [measuring](research-results.md#fresh-package-and-shortcut-reads) a slow scan on another machine. Keep live ownership checks before changes.
  - Not scanned (Windows owns them and removes them with the package): Start and taskbar pins, execution aliases, AppX ProgIDs and protocols, AppContainer firewall rules, packaged services and tasks. A package's shortcut is found by the family name only. Upgrade: read the Start layout if users report leftover pins.
  - The data folder is the only package place offered; `MutablePath` (ModifiableWindowsApps) is report only. Upgrade: if a lab run shows Windows leaving it.
  - A package removal this process did not record is treated as possibly still running for 15 minutes after `removal_started`, so its kept data is not rolled back sooner (`package.rs`). Upgrade: drop the floor if lab rule 26g shows `Servicing` alone tells.
  - The helper waits 15 minutes for a package removal and the client cannot stop it (`helper.rs`). Upgrade: a stop request on the pipe.
  - The start-up sweep of unsettled package removals reads the own store only; a protected one waits for the helper and for the card to be opened, its data safe in the backup (`main.rs`). Upgrade: a sweep through the helper.
  - `backup_bytes` does not count the fresh folder a package swap moved aside (`ops.rs`). Upgrade: walk `q`.
  - Bundles are removed by the main package's full name; not lab-proven (`msix.rs`). Upgrade: a bundle lab package.
  - The GUI repeats `ops::is_unsettled` to disable the purge item (the core still refuses); the App Installer source of a package is plain text with a copy button, never opened; dependents in the dialog come from the listed packages only (`app.js`). Upgrade: the core sends the flag; `AddPackageByAppInstallerFileAsync` after a confirmation; a lab package with an optional package.
- Protocols and file types (`references.rs`, `safety.rs`, `scan.rs`, docs/protocols.md, one comment per item in the code):
  1. `type_problem`: a protocol or ProgID key is offered only with a dangling shell; other values, subkeys, a bare-named icon, a live twin in the other root or a package declaring the scheme fall back to the shell. Upgrade per value if a measurement shows dangling keys with them.
  2. `package_declares`: the current user's package repository only (not other users', not provisioned packages).
  3. `scan.rs` K2: a blocked protocol or ProgID key is not listed; its shell is.
  4. Not touched: `ApplicationAssociationToasts` values, `UrlAssociations\...\UserChoice`, `FileExts\.ext\UserChoice` and `OpenWithProgids` values in other extensions.
  5. `ext_problem`: an extension that cannot go whole loses only its default value; system extensions are never offered; a ProgID with a `@` FriendlyTypeName falls back to its shell. `SYSTEM_SCHEMES` is a fixed list: a scheme Windows adds later is protected only by the other rules.
- Usage traces (`usage.rs`, docs/usage-traces.md): the places read are MuiCache, the Compatibility Assistant store, Layers and UserAssist, exact path, no 8.3; UserAssist and FeatureUsage names with a GUID outside `KNOWN_FOLDERS`, UFH\SHC, CloudStore, BAM, jump lists and toasts are not read (the AUMID places are read since 13a, next item). At most 5,000 values read per place and 300 kept (`MAX_READ`, `MAX_KEPT`); upgrade: raise them or page the group when a machine hits them.
- Shortcut paths at begin (`ops.rs` `begin`, `usage.rs`, docs/usage-traces.md): only the Start Menu and desktop shortcuts into the program's folder (`own_folder_raw`: the InstallLocation, else the uninstaller's and icon's folder), at most 50; matched for UserAssist and FeatureUsage values only; a failed read records none. Upgrade: more link places when measured.
- Usage traces by AUMID (roadmap 13a, `usage.rs`, docs/usage-traces.md): Electron's runtime ID is derived from the exe stem, generic stems are skipped, the `productName` in `app.asar` is not read (upgrade: a bounded asar-header reader when a measured app differs; an untrusted-file parser, so it gets its own critic); an ID set only at run time (`SetCurrentProcessExplicitAppUserModelID`) without a shortcut or pin is not recorded (upgrade: read the window AUMIDs of the program's processes at begin, `finder::window_aumid`); Microsoft products' own IDs (VS Code, PowerToys) are never offered, also when that product is removed (upgrade: tie them through `safety::ms_product`); an ID another program uses without any shortcut or pin is not seen, and another Electron app whose `productName` equals the stem of this exe but whose exe has another name is not seen (upgrade: read the asar `productName` or other programs' window IDs when a false tie is reported); the emptied parent keys of a path tree (`W~D:\2Programs`) stay, they hold no value (upgrade: never); a tree with a file (or the install folder itself) still present is blocked whole, not offered key by key (upgrade: offer the gone keys when measured); at most 20 IDs per operation; the FeatureUsage subkeys read are the four measured ones.
- Microsoft products (`safety.rs` `MS_PRODUCTS`, `scan.rs` F2, docs/safety.md): only OneDrive, PowerToys and Teams; the whole product key is offered, never a value or a subkey, and only for its own Win32 program; a product with no measurement is not offered. Upgrade: one line per measured product.
- Firewall rules (`firewall.rs`, `scan.rs` K3, docs/firewall.md, one comment per item in the code):
  1. The unit is one rule of the local store, by id; only rules whose every field the WMI create can set are removable: local port lists and ranges are removable (`PORT_LISTS`, on since the lab run 20261212-073909); remote-port lists and ranges, addresses, ICMP types, `LPort2_20`, `RA42`/`RA62`, `TTK*`, `LUOwn`, `LUAuth` and `LPort=RPC` are report only. Upgrade: map them when the lab shows the create keeps ids and bodies.
  2. The local persistent store is written; the Group Policy and MDM stores are read and reported, never candidates (the MDM path is unverified: absent on the measured machine); the active store is not read and a rule Windows regenerates is not detected. Upgrade: measure a managed machine.
  3. Retired 2026-12-12: a created rule that reads back differently is now deleted again and the item is `Failed` (docs/firewall.md).
  4. Per-user operations cannot tick firewall rows (no administrator rights, docs/elevation.md); they show as rows that need rights.
  5. `PORT_LISTS` (`firewall.rs`) is `true` since lab run 20261212-073909 proved the three port shapes; setting it to `false` makes those rules `Unsupported` on the real system again.
  6. An equal rule re-created under another id (the program was reinstalled) is not detected at restore; the old id is created too. Upgrade: skip it when users report duplicates.
  7. Size limits: a rule text over 4096 characters or more than 64 port values is report only (`MAX_TEXT`, `MAX_PORTS`). Upgrade: raise them if a real rule needs it.

## Inno Setup logs (docs/inno.md)
- `ops.rs` (`begin`): a failed read or check of the log leaves the operation without a manifest, exactly as before roadmap 7; upgrade: show the reason on the card.
- `inno.rs`: versions outside 1048-1055 and the ANSI string forms (marker `0x00..0xFD`, positive `0xFE`) give no evidence; upgrade: add a version or a form when a measured log shows it.
- `inno.rs`: at most 5,000 paths and 4 MiB of path text, the rest in log order is dropped; upgrade: raise them if `real_system_inno_counts` nears the cap.
- `inno.rs`: an AppId that is not ASCII or fills its 128-byte field gives no evidence; a path with `~` anywhere is dropped (8.3 spellings, 0 measured).
- `inno.rs`: a path any of whose records carries a flag outside the whitelist is dropped whole (18,826 such records measured, all inside the install folders).
- `inno.rs`: registry, INI, run, shared-count and association records are never evidence; upgrade: a `browser.rs` shape for 3-level native-messaging keys (`HKCU\Software\Mozilla\NativeMessagingHosts\ShareX` was missed in the measurement).
- `inno.rs`: a read blocked inside the kernel (an oplock held by another process) blocks `begin`; only a slow read is cut by the 5 s deadline; upgrade: an overlapped read with cancellation, if a user reports a hang.
- `inno.rs`: the DACL of the log's folder is not read (a writer who can delete and recreate the file through the folder without a right on the file itself); the third tier keeps only name-bound folders directly in the AppData roots.
- `scan.rs` (section N): a logged folder of another name that later holds user data is offered at Weak 35, pre-ticked; `.url` files in the Common Start Menu are not offered (protected `ProgramData\Microsoft`).
- Doc only: forced removal never reads a log; the Inno caps reuse `W_MSI` and `W_MSI_FOLDER`, which are not calibrated.
