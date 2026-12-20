# Two-volume recovery in Windows Sandbox

Use the [normal host driver](lab.md) from the repository root for the [0.19 quarantine](volume-quarantine.md).
This is a destructive guest scenario. Never run the guest scripts or staged executables on the host.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 -Scenario volume-quarantine -TimeoutMin 7
```

The focused path builds only the release lab driver, a keyless NSIS setup and the companion executable.
It keeps the application build under `target\lab\volume-app`. The host checks pinned SHA-256 values
of four [DiscUtils 0.16.13](https://www.nuget.org/packages/DiscUtils.Ntfs/0.16.13) packages from NuGet
(Core, Ntfs, Streams, Vhd), then extracts only the four net45 assemblies. These are guest test inputs.
The host never loads them. No assembly or new runtime dependency ships in Uniinstaller.

## Isolation and checks

- The existing guest check requires the Sandbox account, lab marker, release driver and read-only input.
  The scenario does not need network access in the guest or an antivirus exclusion.
- The guest writes two **new ordinary files** in its own system volume, each a 256 MiB dynamic VHD
  with one NTFS partition, a known root DACL and a fresh random marker. Only then does it mount them.
  It never initializes a physical disk or formats a mounted drive. Check the distinct GUIDs, fixed type,
  NTFS and markers before changing mount points. An unexpected letter or failed assertion stops the run.
- Each phase runs once in the protected store and once in the user store under a restricted medium token
  (integrity 8192, same SID). The latter must not be able to create a file in the protected vault.
  The lab driver uses the shipping core functions and reopens the journals across processes.

| Phase | Evidence required for both stores |
| --- | --- |
| `seed` | Scan without creating a vault. Fail a real journal write on the full spare VHD. Move the original directory into the correct vault without changing its ID. Reject a wrong DACL, junction and duplicate claim. Save an interrupted apply record. |
| Existing stores | Install and silently uninstall the guest's keyless NSIS build. Repeat with the optional app data checkbox. Launch the companion executable in portable mode with a separate webview profile. Require a real window and frontend request. Check the original manifest hashes and the absence of operations in portable data. |
| `offline` | Detach the source image, confirm its letter disappeared, then require a read-only unavailable result and refusal of restore and purge. Keep the journal. |
| `swap` | Assign the spare the source letter and mount the original at the spare letter. Require volume mismatch. Check both images' sentinels. |
| `return` | Return each image to its original letter. Reconcile the interrupted move, restore the original ID and contents and replay a restore whose final save was lost. Purge a second payload and leave the first and unrelated data alone. |

The full-disk test puts a private copy of the primary operation journal on the spare volume, checks its
identity and size and temporarily reserves its free space. It exercises the real write error without
filling the system drive. Crash tests replay persisted boundaries around real moves. No power failure
is induced. On the second install, seed two independent markers under the bundle ID in roaming and
local app data. Verify the hidden NSIS window belongs to the guest installation, set and read the
checkbox and require both markers to disappear while both journals remain byte-identical.
The later recovery proves both payloads survived. The portable check covers a local executable
with the marker, separate from [published ZIP and installer verification](lab.md#published-packages).

## Reading a run

`target\lab\out\<run>\volume-quarantine` contains `progress.log`, `check.json`, `done.json`,
the four phase files `volume-<phase>.json` and `volume-quarantine.json`. The host analyzer calls
`Test-VolumeEvidence` in `lab/volume-rules.ps1`. Missing facts, string booleans, a reused GUID,
a wrong token or a nonzero phase code fail the run. The parser fixtures can run independently
through `powershell -NoProfile -ExecutionPolicy Bypass -File lab/test-volume-rules.ps1`.

On 2026-12-20 the matrix passed for both stores in Windows Sandbox. The Rust [seeded tests](volume-quarantine.md#format-and-checks)
also ran on two separate host volumes inside temporary test folders. They cover an interrupted purge,
a replaced payload, an occupied or replaced destination, a mixed registry and file recovery, a locked
slot, a junction child and a failed intent save. The [lab pitfalls](bugs-lab-scenarios.md) record the
disk provider, token and Tauri bundle differences encountered while building the scenario. See also
[hidden NSIS window handling](bugs-lab.md#nsis-optional-data-removal-in-a-hidden-guest-window-2026-12-20).
