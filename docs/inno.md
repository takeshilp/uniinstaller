# Inno Setup uninstall logs as evidence (roadmap 7, stage 4)

What `ops::begin` reads from a program's own `unins###.dat` before its uninstaller deletes it, how the untrusted file is parsed and trusted, and what the
scan offers afterwards. Code: `crates/core/src/inno.rs` (parser, capture, tiers), `scan.rs` section N and `top_up_manifest`, `model.rs`
(`InnoManifest`, `Operation.inno`, `EvidenceCode::InnoLog`). Tests: `inno.rs` (unit, hostile set), `crates/core/tests/inno.rs` (sandbox),
`real_system_inno_counts` (real machine, read-only). Lab: `inno-keep`, `inno-user`, analyzer rule 38.

## Value (honest)
Measured on the owner's machine (2026-12-12, 9 programs with a log): after a clean uninstall the log adds **1** finding (`Roaming\com.skydimo.desktop`, user
layouts); after a failed or partial uninstall 5 more paths at most (No Hesi's three `[UninstallDelete]` folders, `SendTo\ShareX.lnk`, Cheat Engine's
`Lua documentation.lnk`). The research of 2026-11 said the same (docs/research.md section 11); the item was built because of the no-compromise rule.
What each trust tier keeps of this is in "Trust".

## Capture (`inno::capture`, called in `ops::begin` next to `msi::capture`)
Only when `launch.kind` is Inno (`quiet::detect`) and the exe is named `unins###.exe`, not a launcher or package row. A forced removal and a preview never
capture. The log is `<exe>.dat`, opened with `quiet::open_plain` (no link, no offline file) and checked **on that one handle** before reading:
- the link count is 1 (a hard link to another program's log is refused);
- `InstallLocation` passes `scan::dir_problem`, and the log lies inside it;
- the header `AppId` + `_is1` equals the leaf of one of the program's Uninstall keys (9 of 9 measured);
- the last `StartInstall` (0x10) record's `{app}` equals `InstallLocation` (9 of 9; catches a copied or moved folder);
- the tier of the log's writers (below), from `GetSecurityInfo` on the handle (`store::sd_report_handle`);
- if any 0x10 record names a user other than the current account (`elevation::user_name`, `LookupAccountSidW`), no path inside the profile is kept.
Any failure is an error: no manifest, the operation behaves exactly as before this stage (shortcut, no reason shown).

Kept paths: records 0x82 (DeleteFile) and 0x81 (DeleteDirOrFiles) whose flags pass a whitelist (0x82 within `0x20|0x80|0x100|0x800`, 0x81 within `0x3F`;
a path any of whose records fails is dropped whole: ExistedBeforeInstall, shared file, registered server, font, GAC, ... Flag values read from
`Setup.UninstallLog.pas`), `\\?\X:\` stripped, then `msi::key_path_strict`, no `~` anywhere, nothing inside `InstallLocation` or the uninstaller's folder,
deduplicated, sorted, at most 5,000 paths and 4 MiB of text. Also dropped: the folders that hold the install folder or the uninstaller's folder (`Local\Programs`, a vendor folder: other programs live there) and every logged folder that holds a path with a flagged record (a folder whose only content is a shared file; docs/bugs-scan.md). Registry, INI, run, shared-count and every other record type are never read.

## Parser (`inno.rs`)
Streaming and bounded; any violation rejects the whole log. Layout (448-byte header: ID text, AppId, AppName, version at 320, NumRecs, EndOffset, flags,
CRC at 444; blocks of `size, !size, crc32, data` with data at most 4,096 bytes; records `type u16, extra u32, size u32, data`; strings `0xFE`, a negative
`i32` byte length, UTF-16, ended by `0xFF`; an empty string is `0xFE` and length 0) was verified against the source and 94,592 real records.
- file at most 256 MiB (13x the largest measured); version 1048-1055; `NumRecs` at most 4,000,000; `EndOffset` inside the file; the header CRC always
  checked (Inno skips it for `$11111111`, we do not);
- every block CRC checked before a byte of it is used, whatever `ufDontCheckRecCRCs` says; a 5 s deadline checked per block;
- kept record types at most 256 KiB, read into one reused buffer; every other type skipped through the block reader without allocating (at most Inno's
  own `$08000000`); at the end the count equals `NumRecs` and the stream ends exactly at `EndOffset`;
- strings: at most 16 per record, each even length at most 64 KiB inside the record, `0xFF` the last byte; an unpaired surrogate drops that record only;
  the ANSI forms and positive lengths reject the log; no `unsafe`, no unchecked index.
Hostile test set (`inno.rs`): header, block, record and string tables, the capture filter and flag tables, caps, the tier table, a deterministic mutation
loop (truncation at every offset, 20,000 flips of the raw file, 20,000 flips of the record stream re-blocked with correct CRCs, splices). The test writer is
`inno::test_log` (public, hidden, used by the integration tests); it is not the oracle: `real_system_inno_counts` compares the Rust parser with the counts
of an independent Python reader of the published format on the 9 real logs (size, version, `NumRecs`, blocks, 0x82 and 0x81 counts; all equal on
2026-12-12). A log whose size is not in its table (a program updated since) is parsed and printed only.

## Trust: who can write the log
The log is often writable by other accounts, and the helper reads it elevated. The tier comes from its owner and DACL (`inno::tier`, a pure function with
a table test): a writer is the owner or an allow ACE (not inherit-only) with write data, append, delete, write DAC, write owner, generic write or generic
all; an unknown ACE type counts as anyone.
| Tier | Writers | Paths kept |
|---|---|---|
| Admin | only SYSTEM, Administrators, TrustedInstaller | all (the zones and protected trees are judged at scan time) |
| User | the current user and administrators | inside the current user's profile only (whoever can write the log can already delete those) |
| Other | anyone else (Authenticated Users, Users, Everyone, another account) | name-bound (owner's choice, variant D): a folder directly in the user's Roaming, Local or LocalLow, named like a program name variant or a non-GUID AppId |
On this machine: 2 Admin (Cheat Engine, Git), 2 User (Inno Setup 6, VS Code), 5 Other. Kept paths per program: Cheat Engine 26, Git 14, Inno Setup 13,
VS Code 5, Skydimo 1, Telegram 1, ShareX 0, No Hesi 0, Sublime Text 0 (the third-tier "Telegram Desktop" folder is user data the existing name rule
already offers, as Review, never preselected). Rejected options: A (T3 like T2, unsafe), B and C (no third tier: 0 clean-uninstall findings here).
The administrator tier cannot be built in a sandbox test without administrator rights (it needs the user absent from the DACL): the pure table covers it
and the real-system gate shows it on the two real Program Files logs.

## Candidates (`scan.rs` section N, after M)
Only the logged paths themselves; unlike section J a file's parent is never derived. A path is considered when it exists now, once per normalised path, and
skipped when it is, holds or lies inside the confirmed folder; fails `msi_place_ok` (Program Files and AppData zones, protected trees), except a `.lnk`
directly on a desktop or inside a Start Menu; is a `.lnk` whose target exists outside the confirmed folder (another edition's shortcut); is a folder named
like the publisher or one that holds a candidate of sections A to J; or is a folder that holds another existing logged folder and is not named like the
program or the AppId (a **chain**: the inner folders are considered instead, so a vendor folder made by the first product never swallows a second
product's data; measured: 3 chains on this machine, all with a program- or AppId-named outer folder).
Weight (`EvidenceCode::InnoLog`): `W_MSI` 50 for a file or a folder named like the program or a non-GUID AppId, `W_MSI_FOLDER` 35 for any other folder.
`top_up_manifest` (was `top_up_msi`) tops up only: the manifest codes together get the biggest cap minus the other positive evidence, so Windows
Installer and Inno evidence on one path never add up to Safe, and the log never preselects anything. Apply and restore are unchanged (`Target::Path`); hard
blocks are recomputed at apply. There is no live rule: the log is gone after the uninstall.
GUI: only `ui/strings.js` `evidence.innoLog`; the tooltip and the "why" line render the code.

## Stored format
`Operation.inno` (`InnoManifest { appId, paths }`, `serde(default, skip_serializing_if)`) and the evidence code `innoLog` are additive; no `SCHEMA` bump,
other manifests stay byte-identical. Downgrade as with MSI: an older build lists an operation whose plan holds `innoLog` as Broken and cannot restore it.
No pipe or Tauri change: the helper captures in its own process.

## Lab (analyzer rule 38; run only these three)
- `inno-keep` (`labinnokeep.iss`): per machine, installed twice (the second run gives ExistedBeforeInstall records); files in the user's AppData chain named
  like the AppId, a ProgramData runtime folder, a vendor folder not named like the publisher (`{PD}\LabV\Keep`), a shared file, an `[UninstallDelete]`
  folder; runtime files and a second product `{PD}\LabV\Other` are added after the install. Rule 38 checks the manifest (folders in, shared file and
  `a.json` out), 50 and 35 points, never preselected, `{PD}\LabV` not a candidate. The guest copies `unins000.dat` out as `inno-log.dat` (the fixture
  for `tests/fixtures/inno/labinnokeep.dat`: copy it there after the run; `real_inno_fixture` is `#[ignore]` until then).
- `inno-user` (`labinno.iss`, shared with `batch-quiet`, gets `{userappdata}\Lab Inno\data\d.dat`): per user, the log is in the User tier; the manifest holds
  profile paths only and `{APPDATA}\Lab Inno` is offered at 50.
- `batch-quiet` must be re-run after the change of `labinno.iss`.
Run 2026-12-12: the first run (`20261212-063333`) found the expectation and product problems recorded in docs/bugs-scan.md ("7: ..."); after the fixes the
rerun (`20261212-064001`) gave PASS for `inno-keep` (manifest 9 paths; offered: the AppId folder 50, `LIK Runtime` 35, `LabV\Keep` 35; `{PD}\LabV` not offered, `LabV\Other`
kept, 3 leftovers removed and restored) and `inno-user` (manifest 3 paths; `{APPDATA}\Lab Inno` exactName 20 + innoLog 30 = 50). `batch-quiet` PASS in the first run.
What the real Inno Setup 6 wrote (read with an independent reader; the fixture `tests/fixtures/inno/labinnokeep.dat` is that log, test `real_inno_log_from_the_lab`):
`StartInstall` x2; one 0x81 (IsDir, 0x22) per created folder, parents first, so the chains exist; a file that existed in both installs is logged only once (`a.json`
0x800), only the shared file is logged again (0xC08, then 0xC09 with ExistedBeforeInstall); two installs of a `sharedfile` count it twice, so the uninstaller
deletes it and its folder; the empty vendor folder the installer created is removed by the uninstaller.

## Shortcuts
Each is a `// shortcut:` comment in `inno.rs`, `ops.rs` or `scan.rs` (listed in docs/shortcuts-scan.md, "Inno Setup logs").
