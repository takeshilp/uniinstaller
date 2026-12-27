# Recovery after a signed test update stops

## Result and scope

Reinstalling the exact verified destination package repaired a mixed GUI and CLI
in two independent Windows Sandbox sessions. Both stores remained readable even
before repair. The result covers the local x64 per-user NSIS pair below.
A machine that cannot open its history still needs investigation.

The two versions were built from `0e62c749dfaf01547b0dc33b65faf9ec7ec400c5`.
The different test versions exercise the updater without a code change between builds.
The checked-in product version, production verifier and release workflow remain unchanged.
The private build copies used eight matching version entries, one disposable verifier
and a single local HTTPS feed. The detached signatures identify the updater packages.
The experiment makes no Authenticode or public-channel claim.

| Local fixture | SHA-256 |
| --- | --- |
| 0.24.0 NSIS | `6C615B5712AFAC561DF34764DCC9A804C7F43400A5807F72ACC233FC10C3BB7C` |
| 0.24.1 NSIS | `DF88A53AC49C560843DF69FFC0EB7A2FB23136D1B85EE70132D35E4CA781A8C8` |
| 0.24.0 NSIS.sig | `F7F7EC50AF0DA55099112DA41F2AC271276B22498AC7D80603486CDA0B14D28F` |
| 0.24.1 NSIS.sig | `39C150AAAA5908CB234D3D2ACE798883831BE795689DC7CE98A79F855D7868F2` |
| 0.24.0 uniinstaller.exe | `33B3E4164346CC3A45C9253226A9C40583DAF6D805E982C1D525BE7670EC6D9B` |
| 0.24.1 uniinstaller.exe | `AE8C5FDEBAF658D89103231DA1B05F5C4FEFDCC1A13D0A3E149DBC2043B9F75D` |
| 0.24.0 uni.exe | `5EA4E182F78FB67144E17AFB38A673B6DA8131E074CA776563C8DF870BA015ED` |
| 0.24.1 uni.exe | `D731B8812619FBEC6B1CE294C0822CF0665A4725FF719D8635CF9900A8F1C142` |

The GUI entries refer to the unbundled binaries. For installed GUI checks we computed
the separate hash for the NSIS bundle marker, then required exact equality. Each
CLI had to match its digest and print its own version. Each original NSIS signature
was verified against the test key and version. A modified package had to fail verification.

## Starting state in each guest

Use a fresh offline [lab guest](lab.md) for each of the 12 trials. Keep the signing
key outside the guest. Disable networking and clipboard redirection. Map the verified
inputs read-only and use a separate empty output directory. Confirm the lab marker,
guest account, token and input digests before touching the fixtures. The experiment
used Windows build 26100 and a medium-integrity GUI. Trust a short-lived localhost
certificate inside that guest only. Bind the TLS server to loopback and serve the
test metadata and signed installer. No real application was targeted.

1. Install the 0.24.0 test package in the guest. Verify both binaries, the Start menu
   and desktop shortcuts, the Explorer command for each registered class or its
   absence when disabled. Choose descending size in the Programs menu.
2. With the guarded guest driver, quarantine a single inert test file in each store.
   Retain an unrelated file in each folder. Seed a one-item unfinished queue without
   a running operation, plus one inventory snapshot in the user store.
3. Record the six non-lock files by relative name and SHA-256 inside the guest.
   Compare the complete inventory, menu preference and command presence at checkpoints.
   Open the native histories and inspect the queue and snapshot. At the end restore
   both targets, compare their original bytes and check the recorded restore outcomes.
4. Use the actual WebView controls. Review must focus Cancel, show the supplied markup
   as text and make no package request. Select the explicit confirmation to begin.
   Capture the [native events](update-events.md) and the displayed counters separately.

## Failures before installation

| One fresh guest per fault | Transfer | Terminal reason |
| --- | --- | --- |
| Close the connection on the second metadata request | None | `UPDATE_CHECK` |
| Withdraw the version on the second lookup with HTTP 204 | None | `UPDATE_WITHDRAWN` |
| Change the download URL at the same version | None | `UPDATE_CHANGED` |
| Stop the declared-length stream after 65,536 bytes | Truncated | `UPDATE_DOWNLOAD` |
| Send every byte but omit the final chunked HTTP terminator | Incomplete framing | `UPDATE_DOWNLOAD` |
| Change the last installer byte while retaining the signature | Signature failed | `UPDATE_VERIFY` |

All six displayed the matching localized explanation. The first request had consumed
the original offer. A changed offer prompted a new review after a fresh metadata
request. The other failures focused the check-again control. There was no automatic
second transfer. Neither the incomplete stream nor its final byte count established
that verification succeeded. The modified package reached verification and stopped.

The Windows process-start observer detected the initial installer by executable
name and a final CLI run by process ID. It saw no destination installer between
those positive controls in any of the six failure cases. No extracted updater
directory or running installer remained. The original verified GUI reopened, the CLI
still reported 0.24.0, both shortcuts retained plain launch targets, the sort choice
was visible and the six files matched. Both test backups could be restored.

## Successful controls and explicit retry

Dismissing review and choosing Later produced no package request. A separate interrupted
transfer was followed by an explicit new check, review and confirmation. It began a
new attempt at sequence one on the same page. Two package requests occurred in total.
Only the second attempt handed a verified file to NSIS.

The destination file was 9,021,498 bytes. Successful runs reached checking,
download, verification, preparation and handoff in order. With Content-Length the meter
matched the integer percentage of the byte counter. Without it the meter stayed
indeterminate. In each case the final native byte count matched the signed file.
The receiving executable and its next ordinary startup were checked independently.

| Transfer | Download events | Meter samples in the WebView |
| --- | --- | --- |
| Known length | 12 | 11 |
| Chunked without length | 12 | 11 |
| New confirmed attempt after interruption | 12 | 11 |

These counts describe the observed sessions. Sampling depends on delivery time.
Each observed download display was compared with its native byte count. We also
checked keyboard focus, inactive background controls and the accessible status label.

## Interruption and repair

Both runs started with the Explorer menu disabled. Hold the guest's source CLI open
for reading without write or delete sharing. Observe the updater's destination
installer by its process handle, expected temporary location, update flags and exact
package digest. Only in this disposable guest, stop that specific process once the GUI
matches the new digest and before the CLI can be replaced. Refuse an already exited
process, a missing transition or a different image. Release the file handle.

| Checkpoint | First new guest | Second new guest |
| --- | --- | --- |
| Installer stopped before relaunch | Nonzero exit | Nonzero exit |
| GUI opened before repair | 0.24.1 | 0.24.1 |
| CLI ran before repair | 0.24.0 | 0.24.0 |
| Both old histories readable | Yes | Yes |
| Reinstalled GUI and CLI | 0.24.1 | 0.24.1 |
| Store comparisons | 6 of 6 identical | 6 of 6 identical |
| Explorer menu, queue and snapshot | Preserved | Preserved |
| Restore of both synthetic files | Passed | Passed |

For this exact failure, close the app and release the blocking handle. Verify the
trusted destination installer and run it again under the same account, over the
existing installation. The lab used the same package in silent mode. Open the GUI,
check the CLI version, then inspect both histories and the menu. Leave application
data and quarantine in place. If the signature, version, history or backup check
fails, stop and retain the evidence. Never clear a store to make repair appear successful.

No forced OS restart, power loss, downgrade, inaccessible account or cross-user repair
was simulated. Repeat the transition and repair checks on the final approved pair before
a release. Preserve the existing [release checks](development.md).
