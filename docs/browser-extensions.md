# Browser extensions (roadmap 3d)

Two parts. Part 1 finds what a removed program left in the browsers' registry places (never reads a browser profile). Part 2 is the manager
(tab "Extensions"): it lists extensions per browser and profile, read only, and deletes registry and policy entries with a backup.
Code: `crates/core/src/browser.rs` (places, shapes, ties, blocks, policies), `crates/core/src/browser/list.rs` (the manager read),
`crates/core/src/ops/browser.rs` (the manager delete), tests `crates/core/tests/browser.rs`, lab scenario `browser-ext` (rule 30,
`docs/lab-scenarios-managers.md`).

## Preselection (D1)
Removing an extension key or a forcelist value makes the browser uninstall the extension and, for most browsers, its data on the next start. So the
groups `Browser` (extension keys, Firefox values) and `Policies` (force-install values) are preselected like every unblocked row since D1 (`safety::default_selected`
returns false for them, like Data, Revert, Services, Handlers, Package, Traces and Firewall). Native messaging host keys are the exception:
they stay in `Group::Registry` and follow the ordinary rule (Safe is preselected), because removing one only stops a browser from finding the
program's host.

## The places (`browser::ROWS`, `BROWSERS`)
Per browser the registry rows are: external extensions (`...\Extensions\<id>`, values `path` or `update_url` and `version`), native messaging hosts
(`...\NativeMessagingHosts\<name>`, default value = manifest path), Firefox sideload values (`Mozilla\Firefox\Extensions`, value name = id, data = path)
and the policy list (`...\ExtensionInstallForcelist`, values `1`, `2`, ... = `<id>;<update url>`). Browsers: Chrome, Edge, Chromium, Brave, Vivaldi,
Yandex, Opera, Firefox. A root is `verified` when its key was measured (Chrome and Edge); the others come from the vendors' documentation and memory
(`// shortcut:` in the file). Views: HKCU is read once (the `Software` key is the same in both views, a second read would offer every key twice);
HKLM is read in both views; policy roots only in the 64-bit view. A shape matches only at the exact depth (`browser::shape_of`): the id key, not its
children, not a sibling such as `Microsoft\Edge\Other`.

## What ties a key to the removed program
1. A `path` value (or a host manifest path, or a Firefox value's data) that lies inside the program's folder.
2. An extension id. At `begin` (and `begin_forced`) the native host manifests in the program's folder are read once and their `allowed_origins`
   (`chrome-extension://<id>/`) and `allowed_extensions` ids are stored in `Operation.ext_ids` (`extIds` in the manifest, absent when empty, at most
   `MAX_IDS` = 100). A key with no `path` of its own whose id is stored is tied. A key that has its own `path` outside the folder is never tied by id.
3. A trace (`TraceCreated` on the key) lifts the "untied" block the same way as a path would.
Capture is trusted-only when the operation runs in the protected store or in an elevated process: only machine-wide keys (HKLM) feed the ids there
(an unelevated user could otherwise plant an HKCU key to tie a foreign extension).
A key with neither tie is not offered; if it is reached some other way (a manager entry, a trace) it carries the block `Unsupported` with the text
`UNTIED` until evidence lifts it (`browser::untie`).

## Blocks (`browser::problem`, same code for scan and apply)
- Claimed by another program: a live host manifest outside the folder names the id; the same id has another extension key whose `path` lies outside;
  the host exe lies in another program's folder (`points_into(ctx.theirs())`). Block `SharedWithOtherApp`.
- Windows' own: a file in the Windows folder or under `ProgramData\Microsoft` is never offered for a host.
- Policies (group `Policies`): a value is `Unsupported` with a reason when the machine is managed (domain, Entra, MDM enrollment, discovery or token
  authority, a GPO history entry with an `LDAP:` path), when local Group Policy holds the key (a `Registry.pol` of `GroupPolicy\Machine` or `User` or
  `GroupPolicyUsers\*`, searched as UTF-16LE case-insensitively, at most 4 MB per file and 64 files; unreadable gives `Unverifiable`), when the value is not
  the highest number (a gap breaks the numbered list), when another hive's list of the same browser would take over, and when the data is not an id.
  Policy roots always need administrator rights, also in HKCU (`needs_admin`).

## Manager operations
The manager's operation has a synthetic app id `browser:<ms>` (`browser::MANAGER_ID`). It skips the tie rule and the claims (the user chose the entry
by hand) and `scan::evaluate` skips `tree_refers` and `value_refers` for it. All other blocks (hard blocks, policy rules, Windows' own) apply.

## Shared helpers added with this slice
`paths::read_capped(path, max)` (opens with `OPEN_REPARSE_POINT`, refuses links, directories and multi-link files, caps the size) and
`paths::show_text`; `command::quote_arg` (`CommandLineToArgvW` rules, test with the real parser); the windows feature
`Win32_NetworkManagement_NetManagement` (`NetGetJoinInformation`).

## Sandbox stand-ins and tests
`Env.browsers: BrowserPlaces { roots, gp, managed, internet, running_fake, launched }`. In the sandbox the roots live under
`HKCU\Software\uniinstaller-tests\<tag>\Browser\{hkcu,hklm64,hklm32}\<path>`; fixtures: `<root>\gp\GroupPolicy`, `<root>\gp\GroupPolicyUsers` and
`<root>\browser\launched.txt`. `sandbox-seed` also calls `sandbox::seed_browser`. Tests (`tests/browser.rs`): key into the folder offered, never
preselected, applied and restored exactly; id tie from a host manifest and `op.ext_ids`; another program's manifest blocks; a same-id key from another
path blocks; host key with a gone manifest Safe 80 and preselected, with a live manifest Review; host exe in another app's folder; Windows' own
file; exact-depth shapes; HKCU one root and HKLM two views; machine paths expanded in the system env; trusted capture ignores HKCU; the forced begin
captures; forcelist offered only as the last number; a numbered-list gap; another hive's list; the managed-machine table; local Group Policy.

## Lab
Scenario `browser-ext` (rule 30): see `docs/lab-scenarios-managers.md`.

## The manager (part 2)
- Read: `browser::list(env)` (CLI `uni browser`, Tauri `browser_list`). Browsers come from the table (`BROWSERS`) when their data folder or their `StartMenuInternet`
  program exists, plus forks found by `StartMenuInternet` with a portable layout beside the program (`User Data`, `..\Data`, `..\profile`). Chromium profiles:
  `Local State` `profile.info_cache` (at most 100, each folder name checked by `valid_profile_dir`), then `Secure Preferences` and `Preferences` merged by id
  (`extensions.settings`: location 1 store, 2 and 3 external, 6 and 8 policy, 4 unpacked; 5 and 9 are built-in and hidden). Firefox: `profiles.ini`, then
  `extensions.json` (type `extension`; built-in locations hidden). Files are opened without following a link, capped at 16 MiB, parsed into typed structs
  that skip every other field. A file that cannot be used gives `unread` (`tooLarge`, `io`, `notFound`, `parse`, `link`, `elevated`): never "no
  extensions". An elevated process reads no profile at all.
- Registry entries: the four shapes, each with state `ok` / `broken` (the file it names is gone) / `empty` (a key with nothing in it), readers, scope,
  `needs_admin`, the owner (the installed program whose folder holds the file), blocks and a `seen` hash. Blocks come from `ops::judge`, the same
  `scan::evaluate` an apply runs, as the synthetic manager app (no program ties).
- Delete: `ops::begin_browser(env, [SeenEntry])` (1 to 200 entries; every id must be in the live list, deletable, with an equal `seen`, else
  `BROWSER_CHANGED` or `BROWSER_REFUSED:<reason>`), then the ordinary `apply` and `restore`. The candidates are Browser, Registry or Policies group, never
  preselected; the only evidence is `TargetMissing` +15 for a broken or empty entry. The operation is `Operation.browser` (`BrowserOp`), recognised by the
  app id `browser:<ms>` too (`ops::is_browser_op`); History shows a `browser` pill.
- Rights: a policy root and every HKLM place need administrator rights. The GUI routes with `startup_route` by the entry's scope: this process when
  elevated or for user places, the helper (`Request::BeginBrowser`) for machine places, else it asks for rights. The helper accepts only entries whose
  place `needs_admin` (`BROWSER_SCOPE` otherwise), reads them again, recomputes the blocks and never reads a profile. A mixed selection is two calls (the
  dialog refuses a mix).
- Opening: `browser::page_launch(env, browser, profile, id)` is checked against the live list (browser listed, profile listed, valid id, program exists):
  Chromium `--profile-directory=<dir> -- <scheme>extensions/?id=<id>`, Firefox `about:addons`. `browser::launch` refuses in an elevated process
  (`BROWSER_ELEVATED`), writes `launched.txt` in a sandbox and refuses in a debug build outside a sandbox: no test ever starts a browser. Removing a user's
  own extension is the browser's own button; Uniinstaller never edits a profile file.
- GUI: fourth tab "Extensions" (Programs, Startup, Extensions, History): a group per browser with its profiles' extensions and "Open in browser", then
  "Registry entries and policies" and "Links to programs"; a delete dialog with nothing ticked; the review shows a usage line (`browser_usage`: where the
  extension ids of the offered Browser candidates are installed). Tests: `tests/browser.rs` (manager part), `tests/helper.rs`
  `begin_browser_through_the_pipe_takes_machine_places_only`, UI self-test `browserkeyssb` and the shots `browser*sb`, `reviewbrowsersb`.
- Measured (read only, 2026-12-11, `real_system_browser`): Chrome 1 profile and Edge 1 profile read without error, 31 registry entries (7 extension keys,
  24 host keys, no forcelist), 3 broken, 2 empty, 5 blocked, 584 ms for the whole list.

## Cut from the first release (recorded, not hidden)
- S7: other users' signed-in profiles are not read for extensions (the plan's section I).
- S8: Firefox `.xpi` files in the install folder and `distribution\` are not offered.
- S9b: the lab steps `uni-lab browser list` and `delete` and the fixture-profile check in the lab. The manager is covered by sandbox tests with fixture profiles only.
- The lab scenario `browser-ext`: run 20261211-210838 PASS after the lab fixes in docs/bugs-lab-scenarios.md (15 found, 0 missed, 0 false deletions, one expected gap).

## Known limits
Every limit is a `// shortcut:` comment in `browser.rs` and is listed in `docs/shortcuts-scan.md`, section "Browser extensions".
