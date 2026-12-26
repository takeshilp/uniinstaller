# Known shortcuts: reports (snapshots, orphans, signatures, registry mentions, shared install logs)

Every known limit is a `// shortcut: <the limit>, <when to upgrade>` comment in the code (CLAUDE.md rule 4). This file lists the ones of the report-only features;
the index and the other areas are in `docs/shortcuts.md`. Moved here unchanged from docs/shortcuts-scan.md on 2026-12-13 (that file was over 30 KB).

## Manual program snapshots

- [Snapshot files](snapshots.md) hold at most 25,000 visible records and 16 MiB. Introduce streaming and large-file fixtures before increasing either cap.
- Each Scoop source checks at most 2,000 directory entries and Chocolatey checks 5,000. Each manifest is limited to 1 MiB and each manager source to 64 MiB of manifest data. A cut makes the source partial. Revisit the budgets with a larger package tree.
- Scoop versions require a validated `current` target. Keep the version unknown when it is missing until Scoop provides an authoritative alternative to folder dates.

## Private diagnostic export

- [Diagnostics](diagnostics.md) uses a fixed local file name and numeric suffixes up to 100. If a folder
  already holds that many reports, choose another folder. Consider a native name picker for larger collections.

## Orphans (docs/orphans.md)
- `orphans.rs`: depth 1 only; a container folder is owned whole (18 depth-2 rows on the owner's machine, no orphan among them); upgrade when the owner's machines show orphans one level down.
- `orphans.rs`: only the seven known folders of the current user are scanned; other drives, drive tops, Documents and other users' profiles are not; upgrade on the owner's word.
- `index.rs`: matching is lexical and permissive (prefixes cut at spaces, at most 16 per component and 32 occurrences per text, counted in the facts); it can only remove rows, never add; upgrade when the counts show cuts.
- `disk.rs` (`walk_light`): recency is max(mtime, ctime) of the folder and its entries; a walk cut by the cap, the deadline, an error or a cloud placeholder counts as recent.
- `rules.rs` (`KNOWN_*`): the allow list is by name per root, from three machines; upgrade as the owner's labelled machines add entries.
- `orphans.rs`: run records are MuiCache, Compatibility Assistant, Layers and UserAssist only (BAM needs rights), matched by path-component names; a portable program never run here looks orphaned and B and B2 say so.
- `orphans.rs`: tasks hidden from a standard user are not seen; the `rights` line is shown; upgrade: a second run as administrator by the owner.
- `orphans.rs`: signed-out users' per-user programs are not seen (only loaded HKU hives are read); machine-wide rows get the shared pill when other profiles exist.
- `orphans.rs`: the vendor-key walk is depth 6, 300,000 keys, string values only; a cut makes the report incomplete; roadmap 13b's whole-registry walk replaces it.
- `orphans.rs`: GUID folders are matched to Uninstall key names, MSI product codes and dependency providers only.
- `orphans.rs`: process images of elevated processes are unreadable without rights (counted, not incomplete).
- `orphans.rs`: no cache between passes: each search reads everything again (2 to 6 s), one pass at a time (`OrphanSlot`); upgrade when it is slow on an owner machine.
- `app.js` and `orphans.rs`: report only, no checkbox and no removal; groups B and B2 are a count until the ship condition passes (`SHOW_NONE_GROUP`); removal is a later hand-off to the forced removal.
- `orphans.rs`: excluded rows are kept up to 2,000 and the rest counted per reason.
- `rules.rs`: the group A demotion knows moves by exe basename and renames by listed names only; a program moved and renamed at once and never run again stays A ("Похоже").
- `orphans.rs`: the deadline is 60 s per pass, fixed (Q10); upgrade when a measured machine nears it.

## Signatures (docs/signatures.md)
- `sig.rs`: revocation is never checked; a stolen, later revoked certificate shows valid; upgrade: an online check on an explicit click, after the owner's word.
- `elevation.rs` (`worker_token`): no restricting SIDs (the catalog lookup fails with 1062 under every set tried); the Low token is now the base of the AppContainer worker and the fallback when no container starts (roadmap 6b done).
- `sig.rs` (`start_session`): a first worker start that fails makes the checker use the Low worker (no container: network and the user's files reachable), shown as `isolated: false`; after a container worker has passed hello and canary the checker never falls back. Upgrade: none.
- `sig.rs` / `sig/proc.rs`: all workers of one user share the one profile container `Uniinstaller.SigWorker` (a SID that was only derived does not start: 0x80070002), so a compromised worker can open another worker of the same user; only the pipe name, first instance, pid check and fail-closed keep checkers apart. Upgrade: per-worker SIDs if Windows ever accepts derived ones.
- `sig.rs` (`open_for_check`): a folder swapped for a junction after the walk is followed by Windows when the file is opened (caught after the fact by the final-path check); only a program already running as this user can win that race. Upgrade: none.
- `sig/proc.rs` (`ProfileLock`): a process of the same user holding the profile mutex delays the first worker start by 10 s, then the start goes on unlocked (display only). Upgrade: none needed.
- `src-tauri/nsis/hooks.nsh`: the profile is removed by the uninstaller (`--remove-sig-container`) but not by an update; a portable copy leaves it (a few registry keys and an empty folder). Upgrade: a "remove" item in settings.
- `sig.rs` (`user_distrusts`): the container cannot read the user's own Disallowed store, so the parent applies it by thumbprint; a user `Disallowed\CTLs` subkey forces the Low worker. Upgrade: parse the user CTL.
- `sig.rs`: a rare CA's root that Windows would download on first sight shows as `root` ("нет на этом компьютере"); upgrade: none while no network is the rule.
- `sig/verify.rs`: only the primary signature; nested signatures are not listed; upgrade: `WSS_VERIFY_SPECIFIC` per index.
- `sig/verify.rs`: PE files only through the in-box PE SIP; scripts, MSI, CAB and MSIX are not checked; upgrade: the SIP GUID per extension after a measurement.
- `sig/verify.rs`: catalog member hashes are SHA-256 only (0 SHA-1-only files in System32); upgrade: `catalog_with(h, "SHA1")` when a measurement shows some.
- `sig.rs` (`packaged`): files under `WindowsApps` are `unchecked/packaged`; upgrade: open them under `Program Files\WindowsApps` (ACL-protected) and check the package signature.
- `sig.rs` (`prepare`): app execution aliases and links (Scoop `current`, `All Users`) are `unchecked/link`; upgrade: resolve the alias or the junction target as who would.
- `sig.rs` (`Cache`): the cache lives for the window, on NTFS and ReFS only, keyed by volume serial, file id, size, last write and change time; a file rewritten with its times put back is shown from the cache on the Startup tab (who always checks fresh); upgrade: the file's USN.
- `sig.rs` (`Checker::check`): one worker per call, files one after another (cold pass of 123 files 1.1 s on this machine); upgrade: two workers past 3 s.
- `sig.rs` (`Limits`): 4 GiB per file, 5 s + 1 s per 64 MiB per file, a call deadline up to 5 minutes, 1,000 paths per call, 512 MiB per worker.
- `sig/verify.rs` (`microsoft`): "Microsoft" is the Microsoft root policy, either flag; WHQL-signed third-party drivers count as Microsoft.
- `sig/proc.rs`: the worker is created `DETACHED_PROCESS`, not `CREATE_NO_WINDOW` (the console host is a child process that the child policy refuses, 0xC0000142).
- `app.js` (`sysOdd`): for svchost services and rundll32 tasks the host is checked, not the DLL, so the system-row rule shows more rows; it is not a protection. The rule lives in the page; `uni startup` keeps `system` by place and `signer: null`.
- `app.js`: the uninstaller's signature is not on the program card (20 % of uninstallers are unsigned); upgrade: after the owner's decision.
- `sig.rs`: the lab proves the elevated parent only; the unelevated parent is covered by the host tests (`sig` tests run unelevated); no `pipe_peer_checked` test (the pid comparison is inline in `Worker::start`).
- `app.js` (`SIG_OFFLINE_BUILD`) and lab rule 37: the download of a missing Microsoft root by Windows was never seen in the guest even with the root, the cryptnet caches and `EncodedCtl` removed (the root came back with no request from the process), so the AuthRoot class is a known gap and the "no network" line claims revocation and issuer certificates only; upgrade: a control that fires on another build or machine.

## Registry mentions (docs/mentions.md)
- The measurement CSV records review state. The offline worksheet relies on owner-supplied aliases, capture time, build and labels. Keep the raw files private and verify the trial log before any system decision.
- `mentions/places.rs` simulates machine vendor values in both views. Add further machine shapes only with their own view and ownership tests.
- `mentions/places.rs`: predictions probe up to 256 paths per hit on fixed drives or RAM disks. Reassess the cap if command lines hit it. Nested library exclusions cover Steam and RecompLauncher. Extend them after measuring another launcher.
- `mentions.rs` keeps the real system report only. Integration on real machines needs the measuring protocol in docs/mentions.md and the owner's decision.
- `mentions/review.rs` limits the sandbox walk to ten seconds and skips file-only picks. Revisit the deadline with larger registries and measure exact-file rules separately.
- `mentions/places.rs` still treats an MSI orphan after exit 1605 as installed. Measure those registrations before considering an exception.
- `mentions/places/environment.rs` sends no environment-change broadcast in the sandbox. Decide notification behavior before real use.
- `registry::edit_value` compares on the write handle. Another writer can still race the final query and set. Revisit coordination if observed.
- `mentions.rs` (`Env.mention_roots`): the roots are HKCU, the user's classes, HKLM\SOFTWARE and two single SYSTEM keys (machine environment, AppCertDlls); not the rest of HKLM\SYSTEM (services, firewall, event sources have their own sections), not other users' hives, not `HKU\.DEFAULT`; links are never followed.
- `mentions.rs` (skip list): `Classes\Interface` (both views), SideBySide, Component Based Servicing and `AppModel\StateRepository` are not walked; in `Installer\UserData` only `Components` values count.
- `mentions.rs` (`Limits`): 20 s, 1,500,000 keys, depth 64, 64 KiB of data per value (the name is still matched), 20,000 raw hits or 16 MiB of raw strings per worker, 3,000 rows per worker and in all, 20 unreadable keys listed, key paths at 1,000 characters.
- `mentions.rs`: matching is lexical (`who::names`): URL-encoding, escapes, relative paths, ASCII or compressed binary data and a folder followed by a space are missed.
- `mentions.rs` and `ops.rs` (`begin`): the path forms come from `begin`; an operation of an older build gets them only while the folder exists, a volume without 8.3 names has only the long form, a short form now taken by another folder is dropped and reported.
- `mentions.rs`: `%VAR%` expands with our own environment (32-bit keys through `references::wow32`); another user's variables are not known.
- `mentions.rs` (`for_op`): Store and MSIX packages and programs without a confirmed folder get no search.
- `mentions.rs`: the `windows` place list and the `other` vendor-name rule were seeded from one machine.
- `mentions.rs`: candidates and places are resolved to physical keys by `NtQueryKey` names before the walk; a key already gone falls back to the logical comparison with the HKCU views folded.
- `mentions.rs` and `main.rs` (`mentions_find`): the walk runs in the GUI process with its own token even when the scan ran in the helper (108 HKLM keys unreadable without rights on the measured machine); when that token is another administrator's the user roots are skipped and the report says so.
- `main.rs` (`MentionSlot`): one completed report is cached for the current operation and plan. Reopen another plan or use “Проверить снова” for a new walk.
- `app.js` (`envList`) repeats the core's list difference for presentation. Use a shared display model if another edit type is added.
- `app.js` (`mentionsCard`): shown only during review. Add history if operations ever store a report snapshot. The window can save the current one as CSV.

## Shared install logs (docs/shared-logs.md)

- `shared.rs` (`mismatch`): matching is exact after trim and lowercase: no Unicode normalisation, version ranges or renamed programs, so a log of an older or localised build is refused or stale.
- `shared.rs` (`rows_of`): only the current user's roots (Roaming, Local, `Local\Programs`, LocalLow, the user's Start menu, HKCU\Software) can be rows; ProgramData, Program Files and HKLM cannot be written in the file. Removal was rejected by the S0a measurement (median 1,016 rows per program without a time rule; 41 of 42 programs still above 3 with every rule) and is a future item that needs a new gate.
- `shared.rs` (`view`): no provenance and no signature, so the card is a report the reader must judge; our own trusted trace of the program hides the log; a protected-store operation shows no card in an elevated GUI (the store is read only under `ops::store_guard`).
- `shared.rs` (`list`): one log per program and version in the current user's folder, 200 files at most; the log of an uninstalled program stays until removed by hand.
- `shared.rs` (`export_preview`): the scrub marks the user name, the profile folder name, the computer name and `S-1-5-21-` only; nicknames and transliterations rely on the user's eyes in the dialog; more than 500 rows export nothing.
- `app.js` (`sharedCard`): the import button is in the preview only (an uninstalled program has no registry entry to match); the review of an operation shows the card only when a log is stored.
