# Compatibility of signed local Windows updates

## Finding

All three source versions accepted the verified destination. Only the test build
of the 0.15.0 sender forwarded an Explorer target to the new process. It opened a
selection that required explicit action and could be cancelled. No operation ran.
The sender containing the H-3 correction dropped that argument. The same check
passed when the 0.24.0 build sent the next update.

This is evidence for rebuilt x64 test packages on Windows Sandbox build 26100.
No published installer, production key, personal installation or external update
service participated. The source of a handoff determines the argument behavior.
Shipping a corrected receiver alone cannot change what an old sender passed.

## Cases

| From | To | Original launch | Explorer menu | Observed outcome |
| --- | --- | --- | --- | --- |
| 0.15.0 | 0.24.0 | Ordinary | Enabled | Plain relaunch and clean next startup |
| 0.15.0 | 0.24.0 | Synthetic `--open-path` | Disabled | Old argument reached NSIS and the first relaunch. Dismissed the selection. No replay on the next launch |
| 0.22.0 | 0.24.0 | Synthetic `--open-path` | Enabled | No target in NSIS or either launch |
| 0.22.0 | 0.24.0 | Ordinary, backup volume absent | Enabled | Preserved offline journals and recovered both backups on reconnection |
| 0.24.0 | 0.24.1 | Synthetic `--open-path` | Enabled | No target at handoff or relaunch. Verified the new offer and meter |
| 0.22.0 installed | 0.24.0 portable | Run the ZIP separately | Disabled | Manual distribution only. Installed version unchanged |

An explicit path argument in a disabled-menu case tested the command-line route.
The recorded menu value and absence of all three shell commands were checked
independently. The lab used an inert file as the target and cancelled the original
selection before requesting the update.

## How to reproduce

Use one fresh [Windows Sandbox](lab.md) for each row above. Disable networking
and clipboard redirection. Verify the lab marker, guest token, input digests and
read-only mapping. Give each guest its own empty output directory. Keep the signing
key outside the guest. Trust a temporary localhost certificate in the guest only
and serve the test feed and signed installer on the loopback interface. Use the
guest's medium-integrity token for the app. Restore only synthetic fixtures.

1. Rebuild the sources in the table below with a single disposable verifier,
   a private loopback endpoint and the test version in all eight places. Sign the
   NSIS files with detached updater signatures. Verify the signed versions and
   require a changed byte to fail. Check the packed GUI, CLI and empty portable
   marker against the input inventory before booting the guest.
2. Install the sender, record the installed GUI digest after substituting its NSIS
   marker, check CLI digest and output, and inspect both normal shortcuts. Use
   the program list to choose descending size. Seed a file backup and neighboring
   control file in each store plus an interrupted queue with one unstarted entry.
   The 0.15.0 source predates the inventory snapshot fixture and prints help below
   its CLI version. The other senders have a snapshot and print just the version.
3. Accept the offer in the source GUI. Require a second metadata lookup, one
   transfer and an exact digest match on the temporary NSIS file at handoff.
   Check the update and relaunch flags as well as the presence or absence of
   `--open-path` and the synthetic target. Capture the actual command line in
   memory only. Persist just the two presence flags.
4. Confirm the new process image and its WebView version. Check the selection,
   the stored sort order and its accessible label. Close the window and start the
   installed GUI again. In all three Explorer cases launch it through the real
   Start menu shortcut at medium integrity. Verify the resulting image digest and
   the absence of the synthetic argument. No additional download or automatic
   selection is allowed.
5. Check installed GUI and CLI bytes and versions, both shortcuts with empty arguments,
   and shell commands for executables, shortcuts and folders. Compare every tracked
   non-lock store file against the original digest by relative name and verify
   the histories through the destination reader. Require an untouched queue,
   an unchanged snapshot count and successful byte-for-byte restoration from both
   stores. Both runs from the old tag preserved five files. A basic run from
   0.22.0 preserved six, including the snapshot.

## Disconnected volume

A separate guest used two new 256 MiB NTFS images in the [volume lab](volume-quarantine.md).
The source driver seeded volume-backed journals in the user and protected stores.
Detach only the first test image. Both source and destination refused to restore
or purge the unavailable backup. The update ran while the volume was offline.
The destination reader still found both records in each store and preserved the
in-progress item. The offline checks compared 8 files on the available store.

Reconnect the exact test image and check both volume identities before recovery.
The driver restored both volume fixtures, verified the resulting journal states,
then restored both original local test files. The trial did not mount a host drive.

## Portable copy

Decline the installed offer first. Extract the destination ZIP into an empty folder
and check its GUI and CLI against the package inventory. No automatic check or
download occurred. The portable app created a local WebView profile separate from
the installed one. Its sort setting did not appear in the installed app on return.
The native check and install commands were refused, as were both requested changes
to the Explorer menu. The refusals persisted after temporarily renaming the empty
marker in the guest. The installed binaries, menu preference and recovery data
were unchanged. As described in [portable mode](portable.md), the local UI profile
is separate while histories and protected backups belong to the computer.

## Package identity

| Test version | Exact source revision |
| --- | --- |
| 0.15.0 | `7eef4c9ef272f62245691738ef27f969d8096c21` |
| 0.22.0 | `ae57a81d58f77851a4fd406b6f641a385df0d107` |
| 0.24.0 and 0.24.1 | `0e62c749dfaf01547b0dc33b65faf9ec7ec400c5` |

| Local fixture | SHA-256 |
| --- | --- |
| 0.15.0 NSIS | `25AF92FD17E037DE37069E6504BA240048F80C2B3B5E3495F90FD4017770B0B0` |
| 0.22.0 NSIS | `D0BC904685D7D12781CBD4B2027549EFD284D32941D344B0D6BFE5430206F177` |
| 0.24.0 NSIS | `6C615B5712AFAC561DF34764DCC9A804C7F43400A5807F72ACC233FC10C3BB7C` |
| 0.24.1 NSIS | `DF88A53AC49C560843DF69FFC0EB7A2FB23136D1B85EE70132D35E4CA781A8C8` |
| 0.15.0 NSIS.sig | `C4C63A6FA4354A630E5CDB7DF9209C1355D4496B99ADABD5CD95397BBE0F08AC` |
| 0.22.0 NSIS.sig | `7C75736A4E36626C3F45EDA7228116E4DE398A4665F58023E3E55B2BB7F58784` |
| 0.24.0 NSIS.sig | `F7F7EC50AF0DA55099112DA41F2AC271276B22498AC7D80603486CDA0B14D28F` |
| 0.24.1 NSIS.sig | `39C150AAAA5908CB234D3D2ACE798883831BE795689DC7CE98A79F855D7868F2` |
| 0.24.0 ZIP | `52FD6481E396CBC2B4575FEACC0572A09D2FED2042EDC2B69B00032D86A9EEF5` |
| 0.24.0 local feed | `916825468D980AC3AC54B5213DF7C54CC7E773CE9403D5908E6BD69B134515C0` |

Both 0.24 test sets passed [local staging](release-staging-prototype.md) with a synthetic asset
identifier in a separate copy of each feed. Both checks used the actual NSIS,
detached signature and portable archive. A loopback URL failed the structural
check and a changed inventory digest failed verification. No test metadata qualifies for
publication. The public binary transition in the [support matrix](support-matrix.md)
remains unverified until the approved final pair is tested. The
[existing release process](development.md) still applies.
