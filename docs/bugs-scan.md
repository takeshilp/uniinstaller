# Bugs and pitfalls: detection and scanning

Finding leftovers, judging them, forced removal scans and reading other profiles. Entry template: symptom, cause, fix, how it was verified.

## Name variants ending with a dot are dropped
- `Acme, Inc.` is not usable as a folder-name variant (trailing dot is an alias vector); only the stripped `Acme` is kept. This is intended.

## `HKLM\...\CurrentVersion\App Paths` is mirrored between registry views (lab analysis)
- Symptom: `nsis-machine-svc` FAIL "apply report does not match reality": two ids vanished that no item reported, plus an "unclassified" hklm32 object.
- Cause: the guest inventory lists the key in both the 64-bit and the 32-bit view with identical content, because Windows mirrors App Paths.
  The product offers both views as separate candidates; removing the 32-bit one removes the 64-bit one too, and the second item ends
  `notFound` ("already gone"). The Run key is not mirrored.
- Fix: `analyze.ps1` folds `hklm32:...\app paths\...` ids onto `hklm64` (inventory, manifest, candidates, items). The duplicate offer itself is harmless and not a finding.
- Verified: `nsis-machine-svc` PASS after the change; the other scenarios unchanged.

## Registry of a nested app offered with the suite (lab `shared-suite`)
- Symptom: lab run `20261118-021251` ended RISK with 5 false deletions: the host suite's scan offered `HKLM\SOFTWARE\Lab Vendor\Lab Suite`
  (its tree holds a `Plugin` subkey with `InstallDir`), `App Paths\labplugin.exe` and the `Run|LabSuitePlugin` value without a block, and the
  `unblocked` policy removed the plugin's registry entries while the plugin was still installed.
- Cause: `scan::evaluate` checked registry targets only by shape (`registry_blocks`) plus `AppStillInstalled`. Nothing looked at what a key tree or
  a Run value points to, so entries that reference another installed app's folder passed. The shortcut-target check lived only in `scan()`
  (not in `evaluate`), so apply never recomputed it.
- Fix: `Anchors::referenced_in` (`safety.rs`) checks every REG_SZ, REG_EXPAND_SZ and REG_MULTI_SZ text of a key tree and of a Run value against other
  apps' install dirs, in `scan::evaluate`, so scan and apply share it. Exemptions: the target's own Uninstall entry (a launcher's uninstaller
  may live in another app's folder; the real-machine check showed Visual Studio Build Tools hit this), an app whose folder holds ours, and drive
  or protected roots. Other apps without InstallLocation are seen through a derived folder (uninstaller's folder when the icon sits beside it); using
  their file anchors instead would block Steam's own key. The shortcut-target check moved into `eval_path` and fails closed (`Unverifiable`)
  when the link cannot be read.
- Verified: tests `nested_app_registry_is_shared`, `nested_app_without_install_location_is_shared` and `broad_install_location_does_not_claim_references`
  (`tests/scan.rs`) and `apply_recomputes_shared_blocks` (`tests/ops.rs`: two apps registered between scan and apply, the offered key and link
  ended `Removed` before the fix and `Blocked` after). Before the fix the first two failed at their first assert with `[]` (no blocks) and the ops
  test with `left: Removed, right: Blocked`; the third guards the root exemption (it fails when the exemption is removed). Read-only run of every real
  app's preview before and after (92 apps, about 2250 candidates): no candidate changed. Lab runs `20261118-141244` (`shared-suite,two-versions`)
  and `20261118-141622` (all eight): `shared-suite` PASS, 0 false deletions, 4 found, 1 missed (the key's own `InstallDir` value, inside a key that is
  now blocked as a whole), 4 removed; the other six rows and their Candidates tables equal run `20261118-021251`.

## Version-neutral settings offered while another version is installed (lab `two-versions`)
- Symptom: lab run `20261118-021251` ended RISK with 4 false deletions: for "Lab Editor 1" the scan offered `%APPDATA%\Lab Vendor\Lab Editor` and
  `HKCU\Software\Lab Vendor\Lab Editor`, which "Lab Editor 2" uses, and the `unblocked` policy removed them.
- Cause: `scan::name_variants` strips the version, so "Lab Editor 1" and "Lab Editor 2" both derive the name `Lab Editor`, and sections E/F turn it into
  a settings folder and key. `anchors_of` only knew other apps' install folders, uninstaller exes and icons, so nothing said that another installed app
  derives the same location.
- Fix: `anchors_of` adds every other app's existing settings folders and Software keys, derived with the target's own rule (`scan::name_pairs`,
  shared by sections E/F). `covering` blocks a path that equals or holds such a folder, `Anchors::key_holding` a key that equals or holds such a key.
- Verified: tests `version_neutral_settings_are_shared` (`tests/scan.rs`, failed at `shared(neutral)` with `[]` before the fix), `anchors_settings_rules`
  (`safety.rs`) and the key part of `apply_recomputes_shared_blocks`; no real candidate changed (see above); lab run `20261118-141622`:
  `two-versions` PASS, 0 false deletions, 5 found, 2 missed (files and a value inside the now-blocked shared folder and key), 5 removed.

## Hidden programs were not other apps (lab `shared-suite-hidden`)
- Symptom: with the nested plugin registered as `SystemComponent=1`, lab run `20261118-235415` ended FAIL: the suite's scan offered the plugin's Run value, its
  App Paths key, both links and the suite key holding `Plugin` without a block, and the `unblocked` policy removed them (7 RISK lines), plus the emptied
  `Lab Vendor` Start Menu folder.
- Cause: `ops::others` used the Apps & Features list, so `list_apps` never showed hidden entries and their folders, settings and Uninstall keys were no anchors.
- Fix: `list_apps(env, true)` in `ops::others` (scan and apply); hidden entries are listed on request and need `hidden_ok` to be uninstalled.
- Verified: `hidden_app_is_another_app` (`tests/scan.rs`) failed at its first `shared(...)` assert with `[]` and `apply_sees_hidden_apps` (`tests/ops.rs`) with
  `left: Removed, right: Blocked` before the fix. Real data before and after (94 programs, 2228 lines): one candidate changed, PowerToys' settings folder Weak to
  Blocked. Lab run 20261119-000039: `shared-suite-hidden` PASS and its Candidates table equal to `shared-suite`.

## Forced removal: the language folders of Windows components appear and vanish right after an MSI install (lab `force-msi-bare`)
- Symptom: the first run of `force-msi-bare` (a scenario that must change nothing, the force check says `listed:installer`) was FAIL "a failed begin changed the system (6 differences)":
  `...\Windows Media Player\en-us`, `...\Windows NT\TableTextService\ru-ru`, `...\Windows Defender Advanced Threat Protection\en-us`, `...\Common Files\Microsoft Shared\MSInfo\ru-ru`
  (both Program Files folders). It repeated on a second run (runs 20261119-124815 and the single-scenario rerun); a later full run (20261119-125520) did not show it.
- Cause: not the product (`uni-lab force` exits 3 right after the read-only check). These are the unreadable language folders the guest inventory already lists as `e` lines (see "Lab observations");
  right after an MSI install the inventory lists them as folders in `s1` and not at all in `s5`.
- Fix: the s1/s5 comparison of an `expect_force` scenario (`analyze.ps1`, rule 16e) skips ids the inventory reported as unreadable. Re-analysing the same run: PASS.
- Verified: `lab/analyze.ps1 -RunDir` on the failing run gave PASS; the other three `force-*` scenarios were unaffected.

## Forced removal: the component scan is slow in a debug build
- Symptom: the read-only probe took 9 to 14 s per check that reached the Windows Installer rule (budget 3 s) on the owner's machine (25,087 component keys, 25,418 values).
- Cause: `winreg` and `windows` are unoptimised in the dev profile; the same code takes 1.8 s in a release build (2.3 to 2.7 s for a whole check). Opening the component keys with `KEY_QUERY_VALUE` instead of `KEY_READ`
  and decoding the enumerated values instead of reading each one again saved about 15 %.
- Fix: none beyond that; the shipped app is a release build. The GUI shows a spinner while it checks. Cache the scan per session if it ever matters (shortcut 6 of "Forced removal").
- Verified: `real_system_force_probe` on `C:\Program Files\nodejs` and `...\MSBuild`, debug 9.5 s, release 1.9 s.

## Machine-wide commands were judged in the user's environment
- Symptom: found by the planner and the critic before the HKLM shells were built, not reported by a user: an HKLM file-type command such as `"%ProgramFiles%\Vendor\app.exe" "%1"`
  was expanded with the process environment, so a `ProgramFiles` (or any other name) set in `HKCU\Environment` could make a live command look dangling, and a per-user variable
  (`%LOCALAPPDATA%`) meant a different file for each user. The same held for service images, task actions, HKLM Run values and App Paths.
- Cause: `registry::val_text`, `expand_env` and `sysobj::image_text` all used the process environment.
- Fix: `expand.rs`: the system environment block (`CreateEnvironmentBlock` without a token, minus `USERPROFILE` and `USERNAME`, which hold the Default profile and SYSTEM) for machine-wide
  text, the principal for a task, and `expand_agreed` for a removal decision (a variable whose value depends on the user is `Unsupported`); the store's `env_mismatch` also checks the six Program
  Files names against HKLM. Windows' expansion rule was measured with a test: an undefined `%name%` stays as typed and its closing `%` may open the next pair (`%nosuch%SystemRoot%` expands
  `SystemRoot`).
- Verified: 2026-12-04, unit tests (the table of expansions, agreement with `ExpandEnvironmentStringsW`, the Program Files rows), `services_and_tasks_expand_by_their_principal`, and the read-only
  `real_system_expansion` on the owner's machine: 0 of 1,054 service texts and 0 of 172 task texts expand differently, 441 HKLM shells with a command, `expand_agreed` failed on none (docs/handlers.md).

## An application hive refuses a copy of a real NTUSER.DAT
- Symptom: `RegLoadAppKey` returned os error 1009 (`ERROR_BADDB`) on a byte-exact copy of a signed-out user's `NTUSER.DAT`; hives the tests made the same way loaded fine.
- Cause: confirmed only by exclusion: not the zero-length logs, not a damaged file (healthy base block, `offreg.dll` reads it); most likely the one-security-descriptor rule of application hives.
- Fix: none shipped; the feature (A2) was abandoned, see docs/profiles.md. A fixture hive is no proof that a real hive loads: measure on a real one in the lab first.
- Verified: lab guest runs 20261126-000810 and 20261126-145938.

## Steam games: the scan ran before the game was gone, and the emptied entry kept the game "installed" forever
- Symptom: after "Запустить деинсталлятор" on a Steam game the scan started at once and "Failed: program still installed" appeared before the user confirmed in
  Steam; later, with Steam done, every rescan still said "the program is still installed"; with no Steam running the wait ran until "Не ждать дальше".
- Cause: `steam.exe steam://uninstall/<id>` hands the request to the running Steam and exits (or becomes Steam and never exits), so the process-tree wait says
  nothing about the game. Steam deletes the game later and empties its `Steam App <id>` key but leaves it (53 such keys on the owner's machine); `steam.exe`
  always exists, so the entry state stayed `Present` and the own key was blocked `AppStillInstalled` forever.
- Fix: a launcher branch in `native::run_uninstaller` that waits on the library's own files (the acf in any current library, then a settled folder), an entry
  state that reads an emptied key as `Gone`, and the own-key block that follows the library instead of the exe (docs/launchers.md).
- Verified: `crates/core/tests/launcher.rs` (the wait, the entry-state table, a moved library, the Steam root as a folder, a closed window); the lab scenarios
  `steam-handoff` and `steam-cold` are written and not yet run.

## HKCU read in both registry views offers every key twice (browser extensions, 2026-12-11)
- Symptom (found while designing 3d, asserted in `tests/browser.rs` `hkcu_is_one_root_and_hklm_has_two_views`): scanning the browser places in both views listed each HKCU key twice.
- Cause: `HKCU\Software` is one key in both views (the 32-bit view is a redirect only for `HKLM\Software` and a few classes keys); a second read returns the same key.
- Fix: HKCU roots are read once, in the 64-bit view; HKLM roots are read in both. The lab analyzer rule 30 also fails when a candidate id appears twice (`Norm-Id` already folds `hkcu32` onto `hkcu64`).
- Verified: `cargo test -p uni-core --test browser`; the lab scenario `browser-ext` is written, not run yet.

## A path that is not valid Unicode crossed the finder (Explorer menu, 2026-12-11)
- Symptom: found in the design of `--open-path`: `finder::from_path` accepted a path with an unpaired surrogate and its answer then failed to serialize for the GUI.
- Cause: the mapping used `to_string_lossy` facts and never asked whether the path was valid Unicode.
- Fix: `from_path` refuses it first: `Refused BadPath "not valid Unicode"`, facts without an exe.
- Verified: `cargo test -p uni-core --test finder` (`a_path_that_is_not_unicode_is_refused_and_serializes`).

## A junction in a program's InstallLocation passed the extension-id capture gate (3d, found 2026-12-11)
- Symptom: a program whose `InstallLocation` was a junction (or symlink, or 8.3 alias) to a folder holding a native-messaging host manifest had that manifest's extension ids captured at `begin`, although `dir_problem` rejects such a folder everywhere else.
- Cause: `ops::begin` judged `scan::own_folder(..)` with `dir_problem`, but `own_folder` already returns `canon_if_exists(..)`, so the gate saw the resolved target and the alias in the raw path was invisible. (`links` right above it judged the raw InstallLocation and was fine.)
- Fix: `scan::own_folder_raw` returns the path as the program wrote it (`own_folder` is now `own_folder_raw` plus the canonical form); `begin` runs `dir_problem` on the raw path and reads the canonical folder only when it passes. The other callers (`ops::others`, `quiet_run::quiet_folder`, `startup`) keep the canonical form: they want containment, not a gate.
- Verified: `cargo test -p uni-core --test browser` (`an_install_location_that_is_a_junction_yields_no_extension_ids`: fails without the fix, passes with it, and the same program with the real folder does capture the id).

## 3j: a live uninstaller of another program demoted a gone program (found 2026-12-12 on the owner's machine)
- Symptom: `Zed` in Local and Roaming (group A in the owner's script) landed in group C ("moved") in the product.
- Cause: the demotion "a run record's exe basename equals an existing record's basename" matched `unins000.exe`, which every Inno Setup program has.
- Fix: `rules::generic_exe` skips installer, updater, helper and launcher names (`unins*`, `setup`, `update`, `helper`, `launcher`...) for this test only.
- Verified: real-machine run, group A 11 of 11 like the script; unit test in `rules.rs`.

## 3j: `.claude` squashed to `claude` made a gone program look moved (2026-12-12)
- Symptom: `music-transfer` was demoted to C because a record under `.claude` seemed to equal a listed program's name.
- Cause: the stem of a name starting with a dot was squashed to the part after the dot; .NET's `Path.GetFileNameWithoutExtension` returns an empty stem there, which the script uses.
- Fix: `rules::run_parts` mirrors .NET (a leading-dot name has an empty stem).
- Verified: the real-machine run matches the script's A set; unit test in `rules.rs`.

## 5c: the signature worker died at start with 0xC0000142 (2026-12-12)
- Symptom: the Low worker exited at once with `STATUS_DLL_INIT_FAILED` under the child-process policy.
- Cause: `CREATE_NO_WINDOW` gives a console exe a console host, which is a child process, and the policy refuses it.
- Fix: `DETACHED_PROCESS` (`sig/proc.rs`); the worker needs no console.
- Verified: found by toggling the creation-time policies one at a time; `tests/sig.rs` starts the test exe, `uniinstaller.exe` and `uni.exe` as workers under all of them.

## 5c: catalog signatures failed under restricting SIDs (2026-12-12)
- Symptom: with restricting SIDs the worker verified embedded signatures but `cmd.exe` and every other catalog-signed file came back as no signature (`CryptCATAdminEnumCatalogFromHash` 1062, `ERROR_SERVICE_NOT_ACTIVE`).
- Cause: the catalog lookup talks to the cryptographic service, which a restricted token cannot reach, for every SID set tried (Everyone/Users/RESTRICTED, plus Authenticated Users, Interactive/Local/Service, the logon SID).
- Fix: no restricting SIDs (cut order item 4); the canary turns a missing catalog into `unchecked/catalogUnavailable`, never `none`. The threat model says the worker can read the user's files until the AppContainer worker.
- Verified: measured on the owner's machine; the canary test in `tests/sig.rs`.

## 5c: the Microsoft flag by one root policy missed half the files (2026-12-12)
- Symptom: with `CERT_CHAIN_POLICY_MICROSOFT_ROOT` and the application-root flag, every Windows file was untrusted; with flag 0 Edge and PowerToys (Microsoft Corporation, 2011 root) were not Microsoft.
- Cause: the two flags cover different Microsoft roots.
- Fix: the policy runs twice (0 and `CHECK_APPLICATION_ROOT`); either passing counts.
- Verified: on 117 valid startup files 79 are Microsoft and no file with a Microsoft name lacks the flag.

## 7: a folder whose only content is a shared file was kept in the Inno manifest (2026-12-12)
- Symptom: lab `inno-keep`: the manifest held `{PD}\LabV Shared`, the folder of a `sharedfile` whose own record was correctly dropped (`0xC08`, SharedFile); the scan would offer that folder whole, shared file included, at Weak 35.
- Cause: the flag whitelist judged each path alone; a logged folder (0x81, clean flags) that holds a flagged path passed. A folder that holds a shared file or an ExistedBeforeInstall file is not the program's alone.
- Fix: `inno::read_paths` drops every logged folder that is an ancestor of a path with a flagged record (ancestor keys are collected once, no quadratic walk). Unit test `capture_filter_table`.
- Verified: unit test; the 9 real logs keep the same paths (counts unchanged in `real_system_inno_counts`); lab rerun of `inno-keep`.

## 7: the folders that hold the install folder were kept in the Inno manifest (2026-12-12)
- Symptom: lab `inno-user` manifest held `%LOCALAPPDATA%\Programs` (the parent of the install folder, created by the installer), `inno-keep` held `C:\Program Files\Lab Vendor`. The scan skipped them only because `near_dir` knows the confirmed folder; with an unconfirmed folder `Local\Programs` would have been offered at Weak 35 with other programs inside.
- Cause: only the install folder and what lies inside it were dropped at capture.
- Fix: capture also drops the ancestors of the install folder and of the uninstaller's folder (`read_paths`, `skip`). Unit test `capture_filter_table`.
- Verified: unit test; lab manifests no longer hold them (`absent` in the scenarios).

## 7: lab expectations that guessed Inno's behaviour wrong (2026-12-12)
- Symptoms: `inno-keep` ERROR "control object missing after the native uninstaller" (`{PF}\Lab Vendor`, the shared file); FAIL "manifest holds a.json"; `inno-user` FAIL "innoLog points 30 expected 50".
- Cause (the scenarios and the analyzer, not the product), read from the guest's `inno-log.dat` with an independent reader: the second install does not log `a.json` again (only the shared file, `0xC09` with ExistedBeforeInstall), so `a.json` has one clean record and belongs in the manifest; the two installs count the shared file twice, so the uninstaller deletes it and its folder; Inno removes the empty vendor folder it created; the log only tops up (docs/inno.md), so the program-named folder found by name (exactName 20) gets innoLog 30 and the total is the cap 50.
- Fix: rule 38 checks the candidate's total score (`scores`) and the presence of the evidence; the two objects are no controls; `a.json` is expected in the manifest; the ExistedBeforeInstall drop is proven by the unit flag table and the shared file's records.
- Verified: raw records of `inno-log.dat` (24 records, two installs) and the s1/s2 snapshots; the scenarios rerun.

## Who references: the golden test failed when the whole `who` binary ran (2026-12-12)
- Symptom: `who_find_unchanged_on_seed_who` failed in `cargo test --workspace` and in `cargo test -p uni-core --test who`, but passed alone; the diff was only the `spellings` line, `C:\...\Temp\TMPYH4~2\suspect\agent.exe` instead of `<8.3>\suspect\agent.exe`.
- Cause (the test, not the product): the golden normalizer accepted only the `~1` short name of the sandbox folder; parallel tests create several `.tmp*` folders with the same six-letter prefix, so Windows gives the later ones `~2` and up.
- Fix: the normalizer takes any `~<digits>` short name of the `TMP*` segment.
- Verified: before the fix the binary failed on the first run; after it 12 runs out of 12 passed.

## A first draft of the canonical-port rule refused Zoom's own firewall rules (firewall.md, 2026-12-12)
- Symptom: the uncapped read-only mapping test (`real_system_firewall_mapping`) listed two `airhost.exe` rules of Zoom as refused by the port rules, although they were the very shape the work was meant to remove.
- Cause: the draft refused "duplicate or overlapping" port values after folding `LPort2_10` into `LPort`; Zoom's rules hold `LPort=8888` next to `LPort2_10=7200-17210`, an overlap that mpssvc itself stores. The earlier mapping run was capped at the first 60 rules and never reached them.
- Fix: only an exact duplicate value is refused; an overlap is allowed (the lab rule `LabMix` has one: `7400-7410` with `7405`). The mapping test lost its 60 cap, reads string arrays and compares port lists sorted.
- Verified: the uncapped run on the owner's machine, read only: 155 rules equal, 10 of them with several local ports or a range, 0 refused by the port or size rules; unit test `ports_must_be_canonical`.

## Parallel `CreateAppContainerProfile` calls failed with four different errors (signature worker, 6b)
- Symptom: `cargo test -p uni-core --test sig` on the host: five of 19 tests failed, the worker fell back to the Low worker (`isolated: false`) with 0x8007000A, 0x80070020 (sharing violation), 0x800703FA (key marked for deletion) and 0x80070057.
- Cause: several checkers created or looked up the one per-user profile at the same moment; Windows does not serialize the registry and folder work of the profile.
- Fix: `sig/proc.rs` `ProfileLock`: creation and removal take a named mutex `Local\Uniinstaller.SigWorker.Profile` (10 s, then go on without it); a failing first start still falls back, once.
- Verified: the suite 19 passed, `cargo test --workspace` 876 passed 0 failed.

## An RH oplock on a file we share read only does not break for a conflicting open (offline hives, roadmap 10, 2026-12-12)
- Symptom: the item 10 plan said "the user's own sign-in breaks our hold and wins"; in a host test a child process that opened the held file with write access or deny-read sharing (what the kernel's hive load asks for) failed at once with a sharing violation (0x80070020, after 6 ms), and our hold stayed for the whole copy.
- Cause: the share modes of the open handle are checked first; an oplock breaks only for an open that does not conflict with the holder's share (read access with sharing waited for our close).
- Fix: none within the rule "never write or delete-share another user's file"; the owner dropped the feature (docs/profiles.md "A2: abandoned"). Do not rely on an oplock to yield a file to a conflicting opener.
- Verified: 2026-12-12, `an_open_that_breaks_the_hold_wins_and_one_that_conflicts_does_not` on the shelved branch `claude/offline-hives` (fbead71), Windows 11 26300.

## A Russian Windows names Microsoft "Корпорация Майкрософт" (look-alike folders, 2026-12-12)
- Symptom: `uni lookalikes` on M3 listed `Local\csdevkit\copilot` for the Copilot app, though Microsoft programs are excluded from look-alike rows.
- Cause: `scan::is_microsoft` compares the publisher with English "microsoft" only; the Copilot entry's publisher was localized.
- Fix: `scan::is_microsoft_any` also takes "Корпорация Майкрософт" and "Майкрософт"; used where Microsoft is excluded (look-alike rows, installed together). The allow list of Microsoft keys keeps the English-only check, so a localized name never opens a reserved key (fail closed).
- Verified: unit test `microsoft_in_russian_is_excluded_but_never_opens_reserved_keys`; `cargo test --workspace` 2026-12-12.

## Look-alike removal (roadmap 13 S2b): pitfalls found while building it
- **A far `TraceCreated` lifted by the new evidence.** Symptom (by design review, then `heuristic_ignores_lookalike`): `heuristic(evidence)` counted every evidence code that is not a trace, so a look-alike row would have counted as heuristic evidence and a far trace candidate could have been lifted by it. Fix: `scan::heuristic` excludes `Lookalike` as well as `TraceCreated`. Verified: the unit test, and the real dump is byte-equal with the switch off.
- **A sandbox test that read the report saw nothing.** Symptom: `tests/scan.rs` (the old report-only test) failed once the build offered rows in the sandbox: the rows moved from `Plan.lookalikes` into candidates. Cause: `offering(env)` is true whenever `env.sandbox` is set. Fix: the test now reads the rows through `lookalike::rows(app, plan)` (report rows plus offered candidates) and compares the non-look-alike candidates; a separate test (`tests/lookalike.rs`) covers the switch off. No safety rule or threshold changed.
- **A vacuous tamper test.** Symptom: the test that rewrites a stored row to depth 3 or into Program Files passed with status `Changed`, not `Blocked`, so it proved nothing about the apply-time judgement. Fix: the test asserts `ItemStatus::Blocked`; a mutation check (removing the `problem` call) fails three integration tests.
- **A read that cannot finish is not "no".** `read_dir_max`, `keeps_records`, `data_marks` and the link look all treat a read error, a link or too many entries as a block (`Unverifiable`) or as data, never as "nothing there". Verified by `problem_reads_fail_closed` (a mutation that returns `Ok(false)` for a link makes it fail).

## Launchers inherited game records in the eligibility simulation (2026-12-17)
- Symptom: the first read-only measurement marked seven consent and error-reporting records of removed games as Steam's own. Adding GPU preferences exposed seven more Steam entries and one RecompLauncher game. No plan or registry data changed.
- Cause: the game paths were below the launcher folder and their former owners were absent from the installed-program inventory.
- Fix: reject a path whose portion below a confirmed folder contains a `steamapps` or `RecompLibrary` component. A confirmed game's own folder starts below that component.
- Verified: the `games_are_not_the_launcher` unit test, the sandbox GPU preference fixture and a repeat of the installed-program measurement (docs/mentions.md).

## A simulated 32-bit machine value could not be reviewed (2026-12-17)
- Symptom. The report found the correct vendor value in view 32 but predicted `no: outside table`.
- Cause. A sandbox HKCU subtree has no WOW64 redirection. The logical report path also names the physical 64-bit twin. Only the user's Software branch was checked.
- Fix. Keep the physical test address from the walk for vendor values, and the logical view for display and expansion.
- Verified. `mention_rows::the_32_bit_vendor_row_edits_only_its_physical_stand_in` checks prediction, selection, removal and exact restore with distinct twin bytes, a sibling, reserved and foreign vendors, and a literal user Wow6432Node.

## An unconfirmed registry value looked safe and could be selected in bulk (2026-12-17)
- Symptom. An unticked vendor value with no publisher link scored 80, appeared in a Safe group and could be added by Ctrl+A or the group checkbox.
- Cause. A confirmed folder counted as evidence for ownership of a different vendor's key. Bulk selection only considered blocks.
- Fix. Withhold `InstallDirCorroborated` from an untied row. The missing target scores 45 (Review). Mark the row for manual selection in the window and CLI. Bulk selection can clear it but cannot add it, even on an earlier plan.
- Verified. `mention_rows`, `only_a_manual_registry_mention_has_a_publisher_note`, `mentrowsself` and Rule 49 cover the score, explanation, selection and unchanged control.

## A cancelled registry search could finish and reach the cache (2026-12-17)
- Symptom. A seeded search started with cancellation set still read 98 keys and 99 values, then appeared complete. Leaving review immediately could also start an unwanted search.
- Cause. The walk sampled cancellation only every 256 keys. The window could send cancel before the worker registered or as its result reached the cache.
- Fix. Check cancellation while enumerating keys and values and before returning the classified report. Reserve a ticket before dispatch, retire it on exit, and publish under the same lock as cancellation.
- Verified. `a_short_search_observes_cancellation_before_and_during_the_walk` and the window export test reproduced the missed flag. `mention_slot` and `mentionscancelself` cover late tickets, queued requests, publication and reopening the same plan.

## Shared Classes root (2026-12-17)
- Symptom. `real_system_references` failed on a registry value.
- Cause. A shell-only assertion predated MuiCache, whole file types and selection rule D1.
- Fix. Check each [supported shape](references.md#reference-coverage), its missing file and its selection. Reject unknown edits.
- Verified. Two runs stopped on MuiCache before the change. Fixtures reject a selected blocked shell, a foreign key, a live target and an orphan extension.

## A missing inventory source looked like program removals (2026-12-20)
- Symptom. Comparing the [manual snapshots](snapshots.md) showed two missing programs when the synthetic Store returned nothing and a registry display name had the wrong value type.
- Cause. A successful empty package enumeration was accepted as complete. A malformed display name was treated like an absent field.
- Fix. Mark a Store reply with no packages before visibility filtering as unavailable. Mark unreadable registrations as partial. Compare only complete sources and retain each affected source's status in both directions.
- Verified. `empty_store_reply_and_invalid_registry_names_do_not_count_as_disappearances` reproduced both false changes before the fix and passed afterward. The 5,000-package test preserves an independent update. A successful read of only hidden packages still gives a known empty list.
