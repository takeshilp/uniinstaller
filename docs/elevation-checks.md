# Elevation: measurements, lab and manual checks

Moved from docs/elevation.md (the rules and the shortcuts stay there; the helper is in docs/helper.md).

## Measured on the owner's machine (read-only, 2026-11-25)
- Token: `S-1-5-32-544` is "deny only", integrity Medium (`S-1-16-8192`): an administrator in Admin Approval Mode. `EnableLUA=1`, **`ConsentPromptBehaviorAdmin=0`**: elevation is silent, so any `runas`
  from an agent shell is real administrator rights.
- `C:\ProgramData`: owner `S-1-5-18`; DACL `D:PAI(A;OICIIO;GA;;;CO)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)(A;CI;DCLCRPCR;;;BU)`, read back by `real_system_store_env` as 5 ACEs
  (flags `0xb`, `0x3`, `0x3`, `0x3`, `0x2`; the Users mask `0x116` has no delete-child), protected `true`. `check_parent` passes. Any user can create `C:\ProgramData\uniinstaller` first (squatting is real);
  `check_dir` refuses what it did not create.
- ProfileList raw values: `ProgramData = %SystemDrive%\ProgramData`, `Public = %SystemDrive%\Users\Public`; the current environment matches. From a probe: `FOLDERID_ProgramData` follows `%SystemDrive%`,
  `FOLDERID_PublicDesktop` follows `%PUBLIC%`, `FOLDERID_ProgramFiles` does not move (so `ProgramFiles` is not in the check).
- The SDDL readback prints `0x1200a9` and `DCLCRPCR` (normalised aliases), which is why the checks compare ACEs, not SDDL text.
- `C:\ProgramData\uniinstaller` did not exist; the installed release is 0.3.0 at `%LOCALAPPDATA%\Uniinstaller`.
- **Existing operations.** `op-1795118014495` is Microsoft OneDrive (per-machine): 324 items removed with 0.3.0's elevated GUI (321 Program Files paths, 2 service or task items), never restored. It lives
  in the user store, so after this slice it can be restored only without rights, which fails for those items. Even with the helper, an operation of the user store is read-only in an elevated process and the helper
  never reads that store, so to get it back restore it with 0.3.0 first, or copy from its `q` folder by hand as administrator. The other operation is empty (`awaitingReview`).
- Signing: releases carry only the minisign updater signature, no Authenticode, so no signature check of the client or an exe is possible.

## Lab (store probe from a standard user's token)
`nsis-machine-svc` has `"storeProbe": true`. After `s4` the guest runs `uni-lab store-probe <op> <dir>` (a plain `Lab` call, no `runas`). The probe never creates the store and never calls `lab_env`. It builds a
standard user's token from its own: `CreateRestrictedToken` with `DISABLE_MAX_PRIVILEGE | LUA_TOKEN` and Administrators deny-only, `DuplicateTokenEx` as an impersonation token, integrity set to Medium (8192); it
never returns a token above the process's own level. It then probes on its own thread under `SetThreadToken`, so every file call runs as that token, reverts, and writes `store-probe.json` (`user`, `sid`,
`elevated`, `adminEnabled`, `integrity` of THAT token, `rootWritable`, `userDirWritable`, `manifestWritable`, `manifestDacWritable` (WRITE_DAC), `manifestReadable`, `manifestOwner`, `error`). Rule 20 (docs/lab.md):
ERROR when the json is missing, has an error, or the token is elevated, has the Administrators group enabled, has no integrity or has integrity 12288 or more; FAIL when any write succeeded or the manifest cannot be read.
Every other scenario passing proves `store::open` accepted the exact DACL in a real ProgramData.

### Lab results (2026-11-25)
- Every scenario ran its whole flow (begin, native, scan, apply, rescan, restore) on the real protected store in the guest's ProgramData, so `store::open` accepted the exact DACL there.
- First attempt, `runas /trustlevel:0x20000` (runs 20261125-053403 and 20261125-053514): the token was `elevated` true, High integrity 12288, Administrators deny-only, so rule 20 was ERROR by design (writes were refused,
  manifest readable). SAFER "Basic User" keeps the guest's elevated flag; see docs/bugs-lab.md. Second attempt, an in-process token without `LUA_TOKEN` (run 20261125-061235): `integrity` 8192, `adminEnabled` false, but
  `elevated` still true, ERROR again.
- **Final probe** (`LUA_TOKEN`; run 20261125-061335 `nsis-machine-svc` alone: PASS; full run 20261125-061421, 15 scenarios, every row equal to 20261119-233732 and 20261125-053514, `nsis-machine-svc` PASS):
  `elevated` false, `adminEnabled` false, `integrity` 8192, `rootWritable`, `userDirWritable`, `manifestWritable`, `manifestDacWritable` all false, `manifestReadable` true, `manifestOwner` `S-1-5-32-544`, `error` null.
- What it still does not prove: UAC (the guest has it off: no prompt, no consent, no split token from a real logon), a real standard-user account (a restricted copy of an administrator's token is not the same as a
  token from a logon of a user who was never an administrator: group memberships and the profile differ), and another session or account.
- `uni-lab check` on the host (`target\lab\build\uni-lab.exe check`): exit 2, "not a Windows Sandbox guest".

### Helper restore (rule 21, `nsis-machine-svc` has `"helper": true`)
Rule 25 (`"restoreItems"`, docs/lab.md): the client first sends `RestoreItems` for the service and the task, then `Restore{op}`. Run 20261204-205835: PASS, only the two items came back with the mixed status, then the rest.
After `s4r` the guest starts `uni-lab helper-serve <pipe> <nonce>` as its elevated administrator (`helper::run_main` in real mode: system environment check, elevated, same SID, `store::open`) and runs
`uni-lab helper-client <pipe> <nonce> <server pid> <op> <dir>` (no `Test-Path` on the pipe: the client retries until the pipe exists). The client does its pipe work on a thread under the same
medium-integrity `LUA_TOKEN` token as the store probe, records that token's `elevated`, `adminEnabled` and `integrity`, connects, says `Hello`, sends `Restore{op}`, and writes the helper's answer as
`op-restore.json` plus `helper-client.json` (`elevated`, `adminEnabled`, `integrity`, `hello` = the helper's version, `error`). Rule 21: ERROR when `helper-client.json` is missing or the client was
elevated, had Administrators enabled or had integrity 12288 or more (checked offline by editing a copy of a run: each gives ERROR); FAIL when the client or the helper (`helper-serve` exit code) failed or
`op-restore.json` is missing; the restore itself is judged by the existing rules (`s5` equals `s3`).
- Run 20261125-065814 (`nsis-machine-svc` alone: PASS) and the full run 20261125-155250 (15 PASS, every row equal to 20261125-061421): the **medium client connected** to the elevated helper and the restore went through it:
  `helper-client.json` = `elevated` false, `adminEnabled` false, `integrity` 8192, `hello` `0.1.0` (the lab binary's version), `error` null; `helper-serve` exited 0; the service and the task came back
  exactly (real SCM and Task Scheduler, from the protected store).
- So the property the owner's machine needs holds: a medium-integrity client of the same user can write to the pipe of a high-integrity helper (the pipe has no explicit integrity label), and a client of
  the same account in the same session is accepted. Not proven: UAC and consent, a real standard-user account or another session (the nonce and the SID check are covered by `tests/helper.rs` with fixtures),
  and the real `runas` start.

## Manual checks by the owner (release build, nothing destructive)
1. (1b) "Выдать права администратора" in the popover: no prompt appears on this machine. Task Manager shows a second `uniinstaller.exe --helper ...` running elevated; the pill says
   ПРАВА АДМИНИСТРАТОРА. "Вернуть обычные права" ends that process, and so does closing the window.
2. (1b) Start the app, press "Выдать права", uninstall a small per-machine program (not Uniinstaller): its operation shows "АДМИНИСТРАТОР" in History. Then `icacls C:\ProgramData\uniinstaller` and
   `icacls C:\ProgramData\uniinstaller\<SID>`: SY F, BA F, OWNER RIGHTS RX, and your SID RX only on `<SID>`.
3. The popover shows the protected folder ("Защищённая папка").
4. History lists the OneDrive operation with the strip that says it was made without rights; "Восстановить всё" there is refused with the Russian error.
5. A standard user who types an administrator's password sees "выданы другой учётной записью" (exit 3) and the fallback text; the whole GUI started with "Запуск от имени администратора" works on that
   account's own protected store.
6. Close the app.
