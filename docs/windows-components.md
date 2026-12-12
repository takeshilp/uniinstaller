# Windows components: updates and optional features (roadmap 3n and 3o)

Status: slices S0 to S3 done (lab probe, core model and unelevated read, DISM API read in the helper, lab gate). **Stopped before S4**: the Windows Sandbox
guest cannot run the write scenarios (see "Measured in the sandbox"), so the plan's lab proof of changes needs another target. The plan
(revision 2, after the critic) lives with the dev cycle, not in the repository; this file records what exists and what was measured.

## Code map
- `crates/core/src/wincomp/mod.rs`: types (`State` follows `DismPackageFeatureState` in the header's order, `Feature`, `Update`, `UpdateKind`, `ComponentList`, `Details`),
  `kb_of`, `update_kind`, `valid_name` (1 to 256 characters of `[A-Za-z0-9._~-]`), `list`/`details` for the helper, `list_unelevated` for a window without rights.
- `read.rs`: the unelevated sources, each on its own thread with a bounded wait: WMI `Win32_OptionalFeature`, WMI `Win32_QuickFixEngineering`, the Windows Update history
  (`IUpdateSearcher::QueryHistory`, feature `Win32_System_UpdateAgent`) for titles. Measured on the owner's machine: 135 features, 5 hot fixes, about 3 s cold.
- `rules.rs`: the pure safety table (`feature_findings`, `update_findings`, `check`), tested row by row. Blocks: `UPD_SSU`, `UPD_PERMANENT`, `UPD_PENDING`, and `FEAT_ESSENTIAL`
  (empty until evidence). Warnings with a tick (`risk`): `UPD_SECURITY`, `FEAT_INSECURE`.
- `dism.rs`: `dismapi.dll` loaded by hand from System32 (`LoadLibraryExW` + `GetProcAddress`), the packed structs with const size and offset asserts, `DismDelete` guards,
  one process-wide mutex, a scratch folder `<store>\dism-scratch\<pid>-<ms>` (folders of dead processes are removed), `real_guard` (a debug build and any non-protected
  store are refused before DISM is touched). Read only: `list` (`DismGetFeatures`, `DismGetPackages`; the two reads fail independently) and `details`
  (`DismGetFeatureInfo`, `DismGetFeatureParent`, `DismGetPackageInfo`). No write function is loaded yet.
- `fake.rs`: the sandbox backend, `<root>\wincomp.json` seeded by `sandbox::seed_components`, mode in `<root>\wincomp-mode`. Tests and agents use only this.
- Helper requests (additive, `PROTO` stays 1): `ComponentsList {}` -> `Reply::Components`, `ComponentDetails { kind, name }` -> `Reply::ComponentDetails`.
- Lab: scenarios `wincomp-probe` (S0, rule 43) and `wincomp-list` (S3, rule 44); `uni-lab helper-client` kinds `components-list` and `component-details=<feature|update>=<name>`.

## The header
`dismapi.h` is not in the Windows SDK NuGet package (`Microsoft.Windows.SDK.CPP` 10.0.26100.9457 was downloaded and searched: no DISM file). The declarations come from the
copy in github.com/jeffkl/ManagedDism, file `dismapi.h`, commit `7f0bdaf95eca97af285bfcc286c841d17e3c84e7` (2021-09-27), SHA-256
`99e9f98d2542065745f980154adac969ff2770a5dd3d2215f26309dbacf2c75a`, 860 lines, Microsoft's own text (`#pragma pack(push, 1)` at line 198). Facts taken from it:
`DismStateRemoved` equals `DismStateResolved` (3); the state order is NotPresent 0, UninstallPending 1, Staged 2, Removed 3, Installed 4, InstallPending 5, Superseded 6,
PartiallyInstalled 7; `ERROR_SUCCESS_REBOOT_REQUIRED` is 3010 (0x0BC2, positive); `DISMAPI_S_RELOAD_IMAGE_SESSION_REQUIRED` is 1; `DISM_ONLINE_IMAGE` is
`DISM_{53BFAE52-B167-4E2F-A258-0A37B57FF845}`; `DismFeature` is 12 bytes, `DismPackage` 32, `DismFeatureInfo` 44, `DismPackageInfo` 172 on x64.

## Measured in the sandbox (2026-12-12, lab `wincomp-probe` and `wincomp-list`)
- **The guest survives an in-guest restart.** `shutdown /r /t 5`: the sandbox stays, the logon command runs again, `C:\lab`, `C:\out` and the local disk are as before,
  the boot time differs. The driver needs only the bounded wait added to `lab/lab.ps1` (`reboot-requested.txt`, `phase2-started.txt`, `reboot-lost` after 8 minutes).
- **The guest has no usable servicing store for features or updates.** Windows 11 26100.10075 as a container image: `Get-WindowsPackage -Online` lists 2 packages
  (`Microsoft-Windows-Foundation-Package`, `Microsoft-Windows-Licenses-Professional-Package`, install client "Container Image Install"); no cumulative update, no servicing
  stack, no .NET rollup. `Get-WindowsOptionalFeature -Online` and `dism /Online /Get-Features` fail with 0x800F0831; every named feature (`TelnetClient`,
  `Printing-Foundation-Features`, `SMB1Protocol`) is "unknown" to enable and disable; `Get-WindowsPackage -PackageName <Foundation>` fails with 0x800F0831 too; WMI
  `Win32_OptionalFeature` fails and `Win32_QuickFixEngineering` is empty; the update history returns 0x80240007. So the plan's destructive probes and the scenarios
  `win-features`, `win-update-remove` and `win-update-reboot` **cannot run in Windows Sandbox**.
- **DismHost.exe runs from `C:\Windows\System32\Dism\dismhost.exe`**, command line `dismhost.exe {GUID}`, not from the scratch folder; nothing new appears in `%TEMP%` or
  `C:\Windows\Temp`. The plan's assumption that it runs from `dism-scratch` is false; the scratch folder is only DISM's internal work area.
- Per-call times in the guest: `Get-WindowsPackage` list 105 to 140 ms, details 90 to 200 ms, `dism.exe /Get-Packages` 170 ms.
- **S3 result, `wincomp-list` PASS with limits.** The real helper (release build, `system32_dlls_only`, RedirectionGuard flag 1, `keep_com_security` with IDENTIFY) loads
  `dismapi.dll`, initializes DISM with the scratch folder, opens the online session and reads. Equal to PowerShell's module: the Licenses package (name, state, release type
  `FeaturePack`, restart `possible`); the Foundation package and the feature list fail with the same 0x800F0831. A bad name is refused as invalid; a second list in a new session
  works. **Not proven here**: decoding of a non-empty feature list, of an update package (release types, KB, install time), and every write.

## What stays unproven (needs a Windows with a normal servicing store)
A Hyper-V virtual machine or a spare PC. The lab analyzer rule 44 already compares a non-empty feature list and per-package facts with PowerShell, so the same
`wincomp-list` check can be applied to such a target by hand (`uni-lab helper-serve` and `helper-client` run the same way).
