# Manual Epic inventory

[The reader](../crates/core/src/launcher/epic/inventory.rs) joins the [bounded parser](epic-parser.md)
to the [read-only comparison](epic-links.md). The package exposes no automatic scan, installer,
uninstaller, cleanup, game launch, account lookup, network request, registry mutation or update hook.

## Calling it

Call `launcher::epic::inventory::read(&env, apps, stop)` only for an explicit request. The core
provides `Env`. Pass a fresh in-process desktop slice as `Some(&apps)`, or `None` if unavailable.
An icon cache can retain registrations from earlier queries. Do not use it as a current snapshot.
Neither the snapshot nor a path, filename, drive, ID or command may come from the page.

Use the current read job's `AtomicBool`. Cancellation returns `READ_CANCELLED` and discards all
results, including completed rows. The caller must also reject late generations before publication.
The reader keeps no cache. No changes are made to program selection, ownership evidence, the
[shared-folder check](lookalike-names.md) or the [Steam wait](launchers.md).

## Response

The serialized object has `status`, `rows` and `issues`. A comparison row contains only
`source`, `title`, `version`, `incomplete`, `group` and `reason`. Escape the display strings.
A numeric source identifies a candidate in this request, including rejected candidates.
It is assigned in ascending UTF-16 filename order, starting at one. Never persist it as a game ID.

| Status | Meaning |
| --- | --- |
| `absent` | A fixed child directory was missing beneath a verified base. |
| `empty` | The inspected directory contained no candidate and had no inspection error. |
| `partial` | At least one issue affected the result. Keep readable rows and show the limitation even if no row survived. |
| `error` | The base or directory could not be trusted or enumerated. The result cannot establish an empty library. |
| `complete` | The bounded manifest read finished without issues. Association limits still apply to every row. |

Each issue contains `source` (an ordinal or `null` for the whole request) and a fixed `reason`.
No OS messages, hidden desktop details, paths, filenames, account fields or raw client identifiers
cross this boundary.

| Reason | Meaning |
| --- | --- |
| `unsafeSource` | The known folder, sandbox marker, directory type or verified location failed a check. |
| `unreadable` | Opening, listing, inspecting or reading failed, including sharing violations. |
| `unsafeEntry` | Unsupported name, directory, link, offline placeholder or ambiguous file. |
| `changed` | A handle no longer matches the observation, or the directory changed during the read. |
| `unsupported` / `corrupt` | The parser rejected the format or contents. |
| `entryLimit` / `fileLimit` / `totalLimit` / `timeLimit` | Respectively the directory cap, one record's limits, total bytes or time. |
| `desktopUnavailable` | Records were read without a desktop snapshot. The overall status is partial. |

A supplied desktop snapshot is always limited evidence. Even the test-directory reader cannot
manufacture an independent library ID from a manifest. Matching a location alone produces
`registrationUnverified`. No observation proves that a game has disappeared.

## Source and opening checks

1. Use the fixed [documented directory](launcher-epic-evidence.md) under ProgramData.
   On the system, require agreement between the raw and resolved known folder and the current
   [Windows folder lookup](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/ne-shlobj_core-known_folder_flag) with `KF_FLAG_DONT_VERIFY`.
   In a sandbox require its own scope, a plain single-link marker and its fixed `pd` folder.
   Failed checks never switch branches. Neither branch creates missing directories.
2. The [directory check](../crates/core/src/launcher/epic/links.rs) starts with
   [QueryDosDeviceW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-querydosdevicew).
   Accept only a local `\Device\HarddiskVolumeN` mapping with a canonical decimal suffix.
   Open the first root through [GLOBALROOT](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file).
   Verify [NTFS on that handle](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getvolumeinformationbyhandlew)
   and [fixed storage](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdrivetypew) using its
   [volume GUID](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew).
   Pin each ancestor through this GUID and compare its final DOS and GUID names and serial number.
   Stop if the initial mapping changes or cannot be verified. No directory open uses the drive letter.
   Continue using the opened volume's GUID and the literal components
   `Epic/EpicGamesLauncher/Data/Manifests`. Reject redirects and offline or recall attributes.
   Check final names and volume serials. Allow at most 32 path components including the drive and root.
3. Keep the final directory open without delete sharing. Enumerate it directly with
   [GetFileInformationByHandleEx](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex).
   Bounds-check each [directory record](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_both_dir_info) and its UTF-16 length in an aligned 8 KiB page.
   Only direct children are examined. Count all entries except the two dot entries, including unrelated
   files and directories. Seeing entry 513 terminates the listing before any manifest bytes are read.
4. Accept a case-insensitive `.item` suffix and a plain, non-device stem of 1–64 ASCII letters,
   digits, underscores or hyphens. This restricted spelling is a local policy. Unsupported candidates
   remain visible as issues. Reject directory, reparse and recall attributes before requesting data.
5. [Open by file ID](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-openfilebyid) on that directory's volume, with read access,
   read sharing only, no reparse traversal and no recall. Do not fall back to a path open.
   Verify the handle's single link, physical volume, ID, exact final GUID path, size and write time.
   Recheck the directory handle and cancellation before the first byte. A moved or substituted file
   cannot pass by retaining the original length. Report a changed directory timestamp as partial.
6. Reserve the entire observed size before reading. A failed read consumes that reservation.
   Apply 16 KiB per file, 4 MiB total and one shared parser budget. Check a two-second deadline
   after opening each child directory, before declaring absence, between directory pages and records,
   before content reads, before normalization of each desktop entry and between comparisons.
   Empty input skips desktop processing. An interrupted comparison discards its unfinished rows.
   This deadline cannot interrupt a Windows call already in progress. A new request must supersede
   any late result. The inventory can change during observation.

## Verification

The [integration tests](../crates/core/tests/epic_inventory.rs) use temporary directories and test
registrations. They cover two libraries, stable order, a locked file, hard links and junctions,
retained valid siblings, absent and unreadable sources, all size boundaries and cancellation.
Visible and hidden desktop inventories, commands, sandbox files and registry data compare equal
before and after the report.

The two-library assertion reports only fixed issue codes and ordinals on a failed read.
A separate test denies sharing first on the sandbox ancestor and then on the manifest directory.
Each request must yield the exact serialized `error` result with an empty row list and a single
`unreadable` issue without a filename. Releasing either lock restores the original result.

An early reader retained restrictive [sharing modes](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew) on all ancestors throughout parsing.
The same-size replacement test exposed a sharing violation during an unrelated child rename.
The final reader releases broad pins as soon as the source handle is verified. The test exchanges
the child and observes rejection before parsing. Separate tests try to move the open directory and
its parent, move a listed file out of scope without charging a single byte, and cancel after one file.

The first revision reopened ancestors through the drive letter and checked its mapping only once.
The replacement test injects a changed mapping and records each open on the fixture volume.
Only the physical root and a GUID-bound child can be opened before the change stops the walk.
Unknown, mapped and substituted drives stop before any directory open. The test changes no OS mappings.

The original deadline checks let a late missing directory look absent and allowed a timed-out scan
to start comparison. A deterministic test supplies a late `NotFound` result to the directory check.
Another test interrupts a comparison and checks that even a supplied desktop entry is ignored
when the manifest list is empty.

One debug read of 256 invented 16 KiB manifests took 168.7 ms on this host.
Reading 512 invented 8 KiB manifests took 225.4 ms. Both reached 4 MiB. These local fixture
measurements leave room for variation within the two-second budget.

```text
cargo test --locked -p uni-core --lib launcher::epic::
cargo test --locked -p uni-core --test epic_inventory --test epic_manifest --test epic_links --test inventory --test launcher
```

The host cannot create a file symlink without extra privileges. Run the ignored symlink case in
an isolated guest that already permits symlinks. Build the test executable with
`cargo test --locked -p uni-core --test epic_inventory --no-run`, then pass
`--ignored --exact file_symlink_is_never_followed --nocapture` to that executable in the guest.
It must create the link, refuse its locked external target and read the plain control file.
Failure to create the link fails the case. This check passed in Windows Sandbox on the first revision.
Separately, run the same binary under a verified non-elevated medium-integrity token with
`--exact two_libraries_stable_ordinals_and_no_change_to_inventory_or_commands --nocapture`.
Each invocation must run exactly one case. No test accesses the system Epic library.

In the coordinator's first-revision tests a standard non-elevated token on the host could query
the fixture drive and read two invented libraries. A restricted Windows Sandbox token at medium
integrity received Win32 error 5 from `QueryDosDeviceW`. The reader correctly refused the source.
In that restricted guest alone run `--ignored --exact denied_drive_query_refuses_the_source --nocapture`.
The case requires a real access denial on the fixture drive followed by an exact `error` response
with one `unreadable` issue and no rows. A failed lookup grants no permission to probe the drive.
