# RedirectionGuard (roadmap 9, research 2b)

The elevated helper turns on the Windows process mitigation RedirectionGuard before it reads or moves anything. A junction (mount point) made by a process without administrator rights is then "untrusted":
any path that crosses it fails with error 448 (`ERROR_UNTRUSTED_MOUNT_POINT`). A same-user program can no longer plant a junction that an elevated Uniinstaller follows.
The cost is that "cannot look" becomes a third answer next to "there" and "not there", and every site that used to fold it into "not there" had to be found and decided (the site table below).

## Facts (Windows 11 build 26300, measured)
- `SetProcessMitigationPolicy(ProcessRedirectionTrustPolicy = 16, &u32, 4)`: bit 0 enforce, bit 1 audit. `elevation::redirection_guard()` sets 1 and reads it back (`Guard::On`, or `Guard::Unavailable(code)`).
- **Irreversible**: turning it off gives error 5 (`the_guard_is_on_and_stays_on`). **Inherited**: a `cmd /C type` child of a guarded process fails on the same junction (`children_inherit_the_guard`).
  Research assumed children do not inherit; they do, and that is why the GUI is never guarded.
- A junction made by an administrator (an elevated process) is trusted; only a standard user's junction is refused. Deleting an untrusted junction itself still works (`linkRemovable`).
- Events: channel `Microsoft-Windows-Security-Mitigations/KernelMode`, Id 32 (blocked) and Id 31 (audit); the fields `ProcessId` and `OperationPath` (no drive letter, the junction's path). The system limits the events per process, so the test traverses in a fresh child process (`a_blocked_traversal_logs_event_32`).
- What the crate's calls do, a junction made without rights as the final component (`j`) and inside it (`j\x`) (`measured_table_of_the_crates_calls`, unelevated, guarded):

| call | `j` | `j\x` |
|---|---|---|
| `fs::metadata` | 448 | 448 |
| `fs::symlink_metadata` | ok | 448 |
| `fs::read_dir` | 448 | 448 |
| `fs::canonicalize` | 448 | 448 |
| `File::open` | 5 | 448 |
| `fs::create_dir_all(j\a\b)` | 448 | 448 |
| `paths::file_id` | ok | 448 |
| `paths::is_reparse` | ok | 448 |
| `paths::canonical` (the resolver) | ok | ok |
| `DirEntry::metadata` of the parent's listing | ok | - |
| `Path::exists` | false | false |
| `force::owner_sid` | some | none |

  `Path::exists`, `is_file`, `is_dir` fold 448 into `false`: that is the whole problem. Not measured: symlinks and other reparse tags (shortcut).

## Where it runs, and why not the GUI
- `src-tauri/src/main.rs`, the `--helper` branch: the first statement after the arguments are parsed, before `helper::run_main`. A build without the policy runs the helper unguarded (shortcut). No switch, no environment variable.
- `uni-lab`: `helper_serve` after `check_guest`, and `run()` right after `lab_env()` for the commands in `GUARDED` (a table test classifies every command of the usage text; the commands that start programs of the guest or turn the guard on themselves are not guarded).
- Never the GUI and never `uni`: the GUI starts uninstallers, installers and tools, and children inherit the guard. An elevated GUI ("Run as administrator") therefore applies and restores unguarded (shortcut).
- The helper runs no program of the user's. Its one child path was the Restart Manager restart in `ops::close_and_retry`: **decision**: a guarded or elevated process does not call `RmRestart` (`ops::restart_allowed`, table test).
  Measured in lab `nsis-user` (run 20261212-141044): a holder registered with `RegisterApplicationRestart`, closed by a guarded elevated `close-retry` after 65 s, was not restarted; `RmRestart` answered `Сбой операции перезапуска (os error 352)`.
  The restart's token and policy were therefore not observed, and the safe answer stays: no restart, `Closed.restart_error` empty, the "closed" list in the result is the truth. The lab piece was removed again (it measured nothing once the restart is skipped); to measure, restore `restartable` in `lab/apps/lockholder.cs` and call `RmRestart` from a guarded lab process.

## The tri-state look (`paths.rs`)
- `enum Look { Absent, File, Dir, Unknown }`. `look(p)` follows links, `look_link(p)` does not; `present(p)` is `look != Absent`, `absent(p)` is `look == Absent`, `present_link` and `free(p) -> io::Result<bool>` are the link-less and id-loop forms, `read_dir_opt(p)` is `Ok(None)` only when certainly not there.
- Absent is only the raw codes 2, 3, 123, 161, 206 and 267. Everything else (5, 448, 53, ...) is Unknown. A junction counts as `Dir` by its attribute.
- `crates/{core,cli,lab}/clippy.toml` and `src-tauri/clippy.toml` ban `Path::{exists, is_file, is_dir, try_exists, is_symlink, metadata, symlink_metadata, canonicalize}` and `fs::{canonicalize, exists}` (the tests allow them per file). The source scan `paths::tests::no_metadata_existence_idioms` also refuses `metadata(..).is_ok()` and `File::open(..).is_ok()` shapes; its allow list holds two reasoned lines (`store.rs` create-if-absent, the `finder.rs` bounded read).

### Classes
- **A, presence protects: Unknown means present.** Protected roots and anchors, `program_protected`, `AppStillInstalled`, data folders.
- **B, presence grants** (a command, a launch, an exe, a "gone" verdict, an icon): Unknown means refuse. `command::split_command` returns `Err("cannot look")` on the first Unknown prefix and never tries a shorter one (`X:\link\app\unins.exe /S` must not become the exe `X:\link\app`); callers show no TargetMissing, keep AppStillInstalled and offer no quiet command.
- **C, id loops** (`while exists { n += 1 }`): Unknown is an error, not an endless loop (`paths::free`).
- **D, quarantine payload and kept data:** Unknown is `Failed` or keeps the record. "Was not moved" needs the original certainly present; "Missing" needs both certainly absent; the kept-data record is dropped only when its folder is certainly absent (`CANNOT_LOOK_BACKUP`, `CANNOT_LOOK_ORIGINAL`).
- **E, cannot list = empty:** per site. Where "empty" removes a protection (protected roots, the user-profile listing, History, batch and retention listings, finder and force checks) it is an error or a block. Where it only offers less (see shortcuts) it stays.

## The link resolver (`paths::canonical`)
A path behind an untrusted junction cannot be canonicalised by the system. `canonical()` handles error 448 with `resolve_links`: for each prefix from the drive root it asks the oracle `read_mount_point` (open with `READ_ATTRIBUTES`, `OPEN_REPARSE_POINT`, `FSCTL_GET_REPARSE_POINT`; error 4390 is "not a link") and substitutes a mount point whose substitute name is `\??\X:\...`.
At most 63 substitutions (then error 1921) and at most 8 resolver rounds. Everything else is refused with 448 before anything is opened: other tags, `\??\UNC\`, `GLOBALROOT`, `Volume{`, `RPC Control`, `.` and `..` components, trailing dot or space, an empty or unparsable buffer (`resolver_table`, `mount_point_data_is_parsed_strictly`, `canonical_resolves_an_untrusted_junction`, `canonical_refuses_other_targets`).
It is not a bypass: destructive steps still act on checked handles, and `is_canonical` still refuses a path with a link in it. Unguarded processes never take this path.

## Interaction with stage 2 (elevation.md)
- `move_checked` opens the object without following; a path behind an untrusted junction is error 448 (not "changed"), nothing moves; a junction item itself moves as itself (`move_checked_behind_an_untrusted_junction_moves_nothing`).
- `restore_path`: a parent chain behind such a junction fails with `REDIRECTED_DETAIL` and creates nothing, also when the junction is the parent itself (`create_dir_all` reports "exists", caught through `is_reparse`). Elevation shortcut 10 is closed for junctions made without rights, and stays for links an administrator made.
- `force::owner_sid` through a junction gives none, which blocks a service: fail closed. `startup::windows_place` is fail-closed the same way.

## Side fix: elevated holders (`rm::block`)
`rm::block` had no elevated check (its comment and `docs/shortcuts.md` claimed one): an elevated window program was offered for closing in the elevated helper. It now takes `elevated: bool` (`holders_of` reads it from `elevation::process_info`, an unreadable token counts as elevated) and an elevated main-window or other-window holder is `NeedsForce` ("close it yourself"). Ours, the uninstaller, critical, service, Explorer and console reasons keep priority. Lab: the guest is one elevated administrator, so `lab/guest/run.ps1` now starts the lock holders with a standard user's token (`uni-lab spawn-medium`), and `nsis-user` still closes exactly one program (rule 19).

## Site table
File:line are at this change's working tree. "Test" names a test that feeds Unknown.

| Site | Class | Decision | Test |
|---|---|---|---|
| `ops.rs:64` `lock_op` | A | unreadable folder is not "absent" | `cannot_look_is_present` |
| `ops.rs:135` `exists` | A | only `File` counts | `cannot_look_is_present` |
| `ops.rs:498`, `ops.rs:900` id loops (`create`, `quarantine_slot`) | C | `free(..)?`, error | `cannot_look_is_present` |
| `ops.rs:816` `target_exists` | A | `present_link`: Unknown is there | `cannot_look_is_present` |
| `ops.rs:852` `recover_in_progress` | D | done only when `File` or `Dir` | `cannot_look_is_present` |
| `ops.rs:1337` purge `on_disk` | A | `present_link`; `is_plain_dir_at` then refuses | `ops` backups tests |
| `ops.rs:1427` `history`, `retention` listings | E | `read_dir_opt(..)?`: an unreadable folder is an error, not an empty history | `cannot_look_is_present` |
| `ops.rs:1587..1638` `restore_one` | D | `Failed` on Unknown backup or original; "was not moved" needs the original certainly present; Missing needs both absent | `restore` tests, `restore_behind_an_untrusted_junction_fails_and_creates_nothing` |
| `ops.rs:1765` `restore_links` absent containers | D | `look_link == Absent` only | `restore` tests |
| `ops.rs:1795` `restore_links` `exists` closure | A | returns `Look` | `restore` tests |
| `ops/package.rs:192,300..319` kept data, `restore_data_item` | D | Unknown is an error: the data is not lost, the record stays | `msix_ops` tests |
| `ops/package.rs:421` `reconcile_locked` | D | the record is dropped only when `look_link == Absent` | `msix_ops` tests |
| `ops/package.rs:468`, `batch.rs:123` listings | E | `read_dir_opt(..)?` | `batch` tests |
| `batch.rs:88`, `trace.rs:456`, `startup.rs:976`, `manager/winget.rs:424` id loops | C | `free(..)?` | per module |
| `command.rs` `split_command`, `resolve_bare`, `parse_with` | B | closure is `&dyn Fn(&Path) -> Look`; first Unknown prefix gives `Err(CANNOT_LOOK)` | `unknown_look_refuses_instead_of_trying_a_shorter_prefix` |
| `quiet.rs:232` `registered` | B | no quiet command on Unknown | `quiet` tests |
| `sysobj.rs:137` `service_binary_in` | B | Unknown is a refusal | `sysobj` tests |
| `scan.rs:189` data dirs | A | `present` | `scan` tests |
| `scan.rs:382` `data_volume` | A | `absent` | `scan` tests |
| `scan.rs:462` AppStillInstalled | B | `present`: kept | `scan` tests |
| `scan.rs:988,1035,1051,1079` TargetMissing evidence | B | `paths::absent`: never "missing" on Unknown | `scan` tests |
| `scan.rs:1009,1088` run values and tasks | B | `split_command` error `CANNOT_LOOK` gives `missing = false` | `scan` tests |
| `scan.rs:950,972,1354` install-dir children, icon, shortcut targets | A/B | `Look` comparisons | `scan` tests |
| `env.rs:86,98` `Folders::build` | A | `present` | `env` tests |
| `env.rs:115,154` user-profile listing | E | unreadable listing is an `Err`; Unknown stays in the protected trees | `env` tests |
| `env.rs:535,538` `from_sandbox_var` | A | `look == Dir/File` (stricter) | `env` tests |
| `safety.rs:469` `program_protected` | A | `present(bin)`; an unreadable owner is a block | `a_program_that_cannot_be_looked_at_is_protected` |
| `safety.rs:522` `canon_if_exists` | A | `present` | same |
| `startup.rs:168,177` `file_state` | B | `Look` closures; `Unavailable` state | `guard_diff` (`orphalias`) |
| `startup.rs:232` `windows_place` | A | fail closed: not absent and (unreadable owner or TrustedInstaller) | same safety test |
| `trace.rs:400` `installer_launch` | B | `look != File` refuses | `trace` tests |
| `finder.rs` | B | "Gone" only for an absent error; else `refused("cannot look at the path")` | `finder` tests |
| `force.rs` `check` | A | Unknown path is `BadPath` "cannot look at the path" | `force` tests |
| `inventory.rs:181` | A | Orphaned only if absent | `inventory` tests |
| `launcher.rs`, `msix.rs`, `icon.rs`, `browser.rs`, `browser/*`, `manager/*` | A/B | `present`, `absent`, `look == File/Dir` per use | module tests |
| `crates/lab/src/main.rs` `check_guest` marker, `op-rescan.json` choice, `dataFolder` | B | `look == File`, Unknown refuses | `uni-lab` tests |
| `src-tauri/src/main.rs:720,931,1355` `package_data`, `package_left`, `open_in_explorer` | A | `look`, `present` | build |
| `store.rs`, `sandbox.rs` marker and manifest checks, create-if-absent | allowed | `#[allow]` with a reason | the source scan allow list |
| `references.rs`, `usage.rs`, `firewall.rs` | - | already tri-state, unchanged | their own tests |
| `force.rs` `top_exes`, `uninstallers_in`, `shortcuts::list_links`, `rm` blockers, the `scan.rs` folder reads, `trace::journal_ids`, `startup::read_changes`, manager places | E, offers less | keep "empty on error" (shortcut) | - |

## Tests
- `crates/core/tests/guard.rs`: every test of the binary runs in a guarded process (`fixture()` turns the guard on, skipped with a note on a build without it): the contract, the measured table, event 32, inheritance, the resolver, restore and move behind a junction, and a whole helper session through the pipe (Begin, Native, Scan, Apply, Restore).
- `crates/core/tests/guard_diff.rs`: the differential test. The same seeded sandbox (the basic seed plus the startup, managers, Steam, quiet, orphans and browser seeds, which hold junctions made by the test process) is read by an unguarded and a guarded child of the test binary (`ops::preview` of every program, the startup list), and the lines must be equal except for `EXPECTED_DIFFS`: one entry, a Run value behind an untrusted junction that is `Present` unguarded and `Unavailable` guarded.
- Real machine (read-only): `UNI_PREVIEW_DUMP=<file> UNI_TEST_GUARD=audit|enforce cargo test -p uni-core --test real_system real_system_preview_dump -- --ignored --exact --nocapture`. The `UNI_TEST_GUARD` knob exists in that test only (the policy is irreversible for the process: run it alone). Results of this change: the unguarded dump is byte-identical to the dump of the base commit (102 programs, 2604 lines); the audit run is identical and logged no event 31 for the test process; the enforce run is byte-identical too. So on this machine (102 registry programs, no junction made without rights on any program's path) the guard changes nothing, as it should; the junction cases are covered by `guard.rs`, `guard_diff.rs` and the lab.
- `uni-lab`: `every_command_is_classified_for_the_guard`, and `crates/lab/tests/refuse.rs` for the new commands.

## Lab (rule 39, scenario `guard-junction`)
Scenario `guard-junction` is the `force-portable` shape: the drop is installed, then `%APPDATA%\Lab Vendor` is moved to `C:\LabGuardTarget\Lab Vendor` by the administrator and replaced by a junction made with a standard user's token (`uni-lab plant`: `mklink /J` run under a Medium primary token of the same user, the plan's fallback shape, because every guest process is elevated).
The scan, apply and purge run guarded (`uni-lab`'s `GUARDED` commands), the restore goes through a guarded helper (`helperGuard` is read from the server's policy), and after the last snapshot:
`guard-probe` (two junctions, one made by the user and one by the administrator, to the same folder: before and after the guard the user's read gives 448 and the administrator's reads fine, `Look` is `Unknown`, `canonical` resolves, the junction can be removed, the guard cannot be turned off, a child of the guarded process is measured as INFO `childRead`),
a helper started through a user junction (`%LOCALAPPDATA%\LabGuardExe` to an administrator's copy of the lab folder) that must still say Hello, and `guard-events.json` (events 31 and 32 since the start).
Rule 39 judges them (see `lab/analyze.ps1`); rule 21 also checks `helperGuard == 1` in every helper scenario.
Results (2026-12-12): runs 20261212-141816 (ERROR: the plant by `cmd /C mklink` under the Medium primary token died with 0xC0000142, a console program under that token does not start in the guest; `plant` now makes the junction in process, `paths::make_mount_point`), 20261212-142015 (FAIL, the useful one: every other check held, see the D7 finding below), **20261212-142506: PASS**: `guard-probe` (user junction reads fine before the guard, 448 after; the administrator's junction reads fine after; `Look` Unknown; `canonical` resolves it; the junction is removable; the guard cannot be turned off; `childRead` 448, so a child of the guarded process inherits it), events 32 at `Roaming\Lab Vendor\Lab Portable` (and in `guard-probe`) were logged by the guarded scan and apply, `helperGuard` 1, the helper started through the user junction says Hello with `helperGuard` 1, restore exact, control `C:\LabGuardTarget` unchanged. The planted `%APPDATA%\Lab Vendor` is a known gap (not offered: nothing behind an untrusted junction is looked at).

Other scenarios with the guard on (helper and `uni-lab` commands guarded; `helperGuard` 1 in the helper ones): run 20261212-142552: `crash-resume` PASS (17 found and restored, resume ok), `force-portable` PASS (7 leftovers, restore ok, purge), `nsis-user` PASS (closes exactly one holder, bystander alive: rule 19 holds with the holders started by `spawn-medium`); `nsis-machine-svc` FAILED there by the known inventory noise (6 empty `en-us` and `ru-ru` folders under Program Files flicker between snapshots, docs/bugs-lab-scenarios.md) and **PASSED on its own rerun 20261212-142849** (20 found, 13 removed, restore ok, six rules of the program restored, restore point created, `helperGuard` 1). Run 20261212-141044 (`nsis-user` with the restart measurement) FAILED by the same flicker (rescan and restore differences in those folders only); its measurement is the `RmRestart` row above.

### Finding D7: a guarded helper started through an untrusted junction
Lab run 142015: the helper started from `%LOCALAPPDATA%\LabGuardExe\uni-lab.exe` (a junction made by the standard user to an administrator's copy) turned the guard on, then died with exit 1 and no message: the loader's probe of the exe's folder for `profapi.dll` (a lazy load) failed with 448 (event 32, path `...\LabGuardExe\profapi.dll`) instead of "not found". Fix: `elevation::system32_dlls_only()` (`SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`) before `redirection_guard()` in the `--helper` branch and in `uni-lab`'s `helper_serve`: DLLs loaded by name come from System32 only. After it the same session serves (run 142506). Side effect: DLL planting next to the exe no longer works for anything the helper loads by name. On the owner's machine the install folder `%LOCALAPPDATA%\Uniinstaller` is a real folder; the manual check below asks whether it is behind a user-made junction (then the helper must still start).

## Owner's manual check (not done by an agent)
On a real machine with UAC: after "Выдать права администратора", create a junction as a standard user into a folder holding a fake program, run a forced removal that names a path behind it, and read `Microsoft-Windows-Security-Mitigations/KernelMode` for events 32 of `Uniinstaller.exe`. The lab guest has UAC off and a single elevated administrator, so a real split token and a real installed helper (the exe in `%LOCALAPPDATA%\Uniinstaller`) are not exercised.

## Shortcuts
Listed in `docs/shortcuts.md` ("RedirectionGuard": the line and the section at the end), and as `// shortcut:` comments: an unavailable policy runs the helper unguarded; an elevated GUI is unguarded; no `RmRestart` in a guarded or elevated process; the resolver reads then canonicalises (a swap in between is not seen) and knows mount points only; the "less" lists stay empty on error.
