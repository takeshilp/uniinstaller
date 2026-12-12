# Signatures (roadmap 6 / 5c Authenticode)

The Authenticode signature of a file, shown in "Кто ссылается на файл" and on the Startup tab. **Display only**: a signature is never evidence, a block
or a permission, and nothing the scan or an uninstall does depends on it. Code: `crates/core/src/sig.rs` (parent, checker, worker entry),
`sig/proc.rs` (job, pipe, spawn), `sig/verify.rs` (WinTrust, worker side), `elevation.rs` (`worker_token`, `Impersonating`), model types in
`model.rs` (`Signer`, `SigState`, `SigKind`, `SigWhy`).

## The rule: the GUI process never parses a file's signature
A crafted PE, PKCS#7 or catalog can attack `WinVerifyTrust`, crypt32 or the PE SIP. So the check runs in a short-lived worker, a copy of our own exe
(`uniinstaller.exe --sig-worker <pipe>`, `uni sig-worker <pipe>`, `uni-lab sig-worker <pipe>`):
- **Token:** the window's token filtered (`CreateRestrictedToken(DISABLE_MAX_PRIVILEGE | LUA_TOKEN)`, Administrators deny-only), **Low integrity**
  (RID 4096), whatever the window runs as. An elevated window hands the worker nothing a Low process of the user could not open.
- **Job** (`PROC_THREAD_ATTRIBUTE_JOB_LIST`, so the worker is inside from its first instruction): kill on close, die on unhandled exception, one
  active process, 512 MiB, UI limit 0xFF (no desktop, clipboard, handles, exit-windows).
- **Mitigations from creation:** block non-Microsoft binaries, prohibit dynamic code, disable extension points, no remote images, no low-label images,
  prefer System32 images, strict handle checks; child processes restricted. `bInheritHandles = FALSE`; flag `DETACHED_PROCESS` (see bugs below).
- **Hello:** the worker's first line says Low, not elevated, not restricted and which policies it reads back as on; the parent refuses anything else.
- **Channel:** a named pipe `\\.\pipe\uni-sig-<128-bit hex>`, first instance, one instance, DACL for the user only plus a Low mandatory label,
  remote clients rejected, the connecting client's pid compared with the spawned pid, overlapped I/O with timeouts (`CancelIoEx`). Line-JSON with
  `deny_unknown_fields`; the parent validates every reply (`validate`: state/kind/why combinations, name length and control characters, time range).
- **The worker opens nothing.** The parent opens each file **as the worker's own token** (impersonating a copy of it), checks the final path equals
  the walked path, the attributes (cloud placeholders are skipped), the size cap and the `MZ` bytes, then duplicates a read-only handle into the worker.
  WinTrust gets that handle and a **bogus unopenable path** (`\\?\C:\<uni-sig>|.exe`), so if it ever opened by name instead it would fail rather than
  verify another file. The PE SIP GUID is forced; no third-party SIP DLL loads.
- **Paths from registry text** (malware may write them): no network, device, NT, relative or wildcard path, no link, no `WindowsApps`, no cloud
  placeholder is ever opened (`who::resolve` rules).

## What the worker asks
Flags: `WTD_UI_NONE`, hwnd `INVALID_HANDLE_VALUE`, `WTD_REVOKE_NONE`, `WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4`,
`WINTRUST_ACTION_GENERIC_VERIFY_V2`. The embedded signature first; when there is none, the catalog (`CryptCATAdminAcquireContext2` with SHA-256, hash of
the file by `CryptCATAdminCalcHashFromFileHandle2`, `CryptCATAdminEnumCatalogFromHash`). Only `ERROR_NOT_FOUND` (0x490) means "in no catalog"; any other
catalog error is `unchecked/catalogUnavailable` with the code `GetLastError | step << 24`.
- **States** (`SigState`): `valid`, `none` (no signature and no catalog entry), `bad` (digest, malformed), `untrusted` (root, chain, distrusted,
  expired, other), `unchecked` (not a PE, packaged, too big, cloud, link, in use, denied, antivirus, missing, no disk, changed, catalogUnavailable,
  timeout, failed). `kind` is `embedded` or `catalog`; the time of signing only when a counter signature exists.
- **Microsoft** (`microsoft`): `CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_MICROSOFT_ROOT)` run twice, with flags 0 and with
  `CHECK_APPLICATION_ROOT` (0x20000); either passing counts. Flag 0 alone misses Edge and PowerToys (Microsoft Corporation, 2011 root); the application
  flag alone fails every Windows file. The UI shows "подписано Microsoft" only for `microsoft`, and warns when the name says Microsoft and the flag is off.
- **Canary:** each worker is first asked about `cmd.exe` (catalog-only on every measured build): it must come back valid, catalog, Microsoft. If not, every
  `none` becomes `unchecked/catalogUnavailable` and nothing is cached, so a missing catalog service can never paint files "unsigned".
- **Revocation is never checked** (owner Q5). A stolen, later revoked certificate shows valid. Every signature line says so.

## The checker (`Checker`)
One checker serves one call. Timeouts: file 5 s + 1 s per 64 MiB, hello 5 s, call 30 s extended by each file's budget (cap 5 min); `max_bytes` 4 GiB,
1,000 paths and 4,096 characters per path. A worker that times out or dies is killed with its job, a new one starts, and the file goes on a **session deny
list** (answer `timeout` or `failed` without asking again). The cache keeps results for the window on NTFS and ReFS only, keyed by volume serial, 128-bit
file id, size, last-write and **change time** (a key with a zero part is never cached); hits and misses are counted. `who` always asks fresh
(`check_after_hash`: the file is opened again as the worker could and must be the same file as the one hashed, else `changed`).

## Where it is shown
- **Who references:** one "Подпись" row in "О файле" after the hash, from `FileFacts.signature`. `who::find_with(env, input, after_hash)` calls the
  closure right after the hash; `who::find` is `find_with(.., None)` and its golden test on `seed_who` is unchanged. The GUI, `uni refs`
  and `uni sig <path>...` pass `sig::check_after_hash`.
- **Startup tab:** after the list arrives, one `startup_sigs(paths)` call (one at a time; a reload during a check waits for it; stale answers are dropped).
  Pills `БЕЗ ПОДПИСИ` (none), `ПОДПИСЬ ПОВРЕЖДЕНА` (bad), `ЗАПРЕЩЁННЫЙ СЕРТИФИКАТ` (distrusted); muted lines for the signer, an unconfirmed root/chain, and the
  count of unchecked files. The search matches the signer name. **System rows** (`system` is a place rule: the Windows folder) stay hidden unless the
  file is `none`, `bad`, `untrusted` or valid but not Microsoft (`sysOdd`); `unchecked` never unhides a row. For svchost services and rundll32 tasks the host
  is checked, not the DLL, so the rule shows more, it is not a protection. `uni startup` keeps `system` by place and `signer: null`.
- **Not shown:** the program card (owner Q3: 20 % of uninstallers are unsigned), the window picker (owner Q4, cut), an "unsigned only" filter (Q6).
- **"Без сети":** the page says nothing about the network until the lab scenario `sig-offline` passes: `SIG_OFFLINE_BUILD` in `ui/app.js` stays `null`;
  set to `26100.10075` after the lab run 20261212-044355. The line says only what was proven: "Отзыв и сертификаты издателей по сети не запрашиваются (проверено на Windows N)". The download of a missing Microsoft root by Windows was **not demonstrated** (known gap, docs/shortcuts-scan.md).

## Threat model, written as it is
A crafted file may exploit WinTrust inside the worker. The worker then runs code as **the same user** at Low:
- it **can read the user's files** (measured: a Low process opened `Discord.exe` under `%LOCALAPPDATA%`) and **use the network**; neither Low, the job nor the
  flags stop that. Restricting SIDs would have stopped the file reads but were cut (below);
- it cannot write medium objects (files, HKCU), start a child (job, child policy), load a non-Microsoft DLL (policy), reach another pipe instance (one
  instance, peer check) or touch the GUI (UI limits); it dies with the job. Its answer is display only.
That residual is why the AppContainer worker is the next item (roadmap 6b: measure the catalog lookup and the handle passing inside a container first).

## Measurements (owner's machine, Windows 11 build 26300)
- **Restricting SIDs on the native worker: cut.** The worker starts and verifies embedded signatures, but `CryptCATAdminEnumCatalogFromHash` fails with 1062
  (`ERROR_SERVICE_NOT_ACTIVE`) for every SID set tried (Everyone/Users/RESTRICTED, plus Authenticated Users, Interactive/Local/Service, the logon SID).
  Cut order item 4: `worker_token()` has no restricting SIDs, the hello requires `restricted == false`.
- **Creation-time policies:** all seven mitigations and the child policy are accepted; the unsigned test exe, `uniinstaller.exe` and `uni.exe` start as
  workers under all of them and the hello reads them back on.
- **Handle-only verification** (bogus path) verifies in both branches (embedded, catalog) and with a rewound handle. `cmd.exe` is catalog-only.
- **SHA-1 catalog fallback: cut.** System32 (4,216 files, 3,122 without an embedded answer): 3,121 in SHA-256 catalogs, 0 SHA-1 only, 1 in none.
- **Real system** (`cargo test -p uni-core --test sig -- --ignored real_system_sig --nocapture`, debug build): 123 distinct present startup files of 169
  entries. Worker start + canary + one catalog file 40 ms; **cold pass 1.10 s**; warm pass (all hits, 120 hits / 118 misses) 20.5 ms. Results: 62 valid
  embedded, 55 valid catalog, 4 `unchecked/packaged` (WindowsApps), 2 `none` (an AGUnlocker helper and a OneDrive desktop exe). Against
  `Get-AuthenticodeSignature` the only disagreements were the 4 packaged files. 79 of the 117 valid were Microsoft by the policy; all 117 valid carry a signing time (catalog ones too).
- **Lab `sig-offline`:** PASS with one known gap (below).

## The lab scenario `sig-offline` (rule 37)
`powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 -Scenario sig-offline`. No install, no uninstall flow. The guest (`lab/guest/sig-offline.ps1`):
observers (TCP listeners on 127.0.0.1:80, :8080, :389; the CAPI2, DNS-Client and SMBClient event logs; pktmon), hosts mapping
`ctldl.windowsupdate.com`, `crl.microsoft.com`, `www.microsoft.com`, `oneocsp.microsoft.com`, `aia.lab.test` to 127.0.0.1, a root, an intermediate and one leaf per
URL class in AIA and CDP (HTTP by address, HTTP by name, SMB, LDAP, a name with no hosts entry), copies of a test exe signed with each, then `uni-lab sig`
(the product's `sig::check` through `uni-lab sig-worker`, from the elevated guest) in three phases: nothing in a store (`untrusted/chain`), root and
intermediate in the CA store (`untrusted/root`), root trusted (`valid`, not Microsoft); then copies of `ntdll.dll` and `cmd.exe` (valid), a file only Administrators
can read (`unchecked/denied` from the elevated parent), and a System32 file after Microsoft Root Certificate Authority 2011 is removed from the Root and AuthRoot
stores. **Positive controls** (`uni-lab sig-control`, lab only: in-process WinVerifyTrust with `WTD_REVOKE_WHOLECHAIN` and the network allowed) must be seen
by their observer per class and for the AuthRoot download; a control that is not seen fails the scenario. Analyzer rule 37: a product run seen by any
observer or a lost control is FAIL, a state that differs from the plan is RISK (record it here). The run records the Windows build for `SIG_OFFLINE_BUILD`.
The guest has networking on for this scenario only (`"network": true`): with no network Windows skips URL retrieval (`NetworkConnectivityStatus 0`, error 0x8CA "network connection does not exist"), so a control could never fire and every observer would be silent for the wrong reason. Requests are attributed to a process (the listeners look the client up, CAPI2 events carry `ProcessName`): the product and the controls are `uni-lab.exe`; the harness's PowerShell, `svchost` and Defender are listed apart. The sandbox's own host-guest share (SMBClient event with share `\\VSMB-{guid}`, transport VMBUS, server 0.0.0.0) is not SMB traffic and is counted apart. Verified run: 20261212-044355 on Windows 26100.10075 (docs/lab-scenarios.md): PASS with one known gap. **What the lab proved:** no request from the product (Low worker and parent, `uni-lab.exe`) for CRL, OCSP, AIA caIssuers or Authority Information Access URLs of the five classes (HTTP by address, HTTP by name, SMB, LDAP, a name with no hosts entry), with an untrusted chain (intermediate missing), an untrusted root and a trusted root, each class's observer shown to fire by a positive control; and none while a Microsoft root was missing from the stores (cold run). **What it did not prove:** that Windows would not download a missing Microsoft root in the product's process; Windows never attempted that download from `uni-lab.exe` even in the control, so that observer is unproven.
Gaps by design: the lowered (Medium parent) run is covered by the host tests, which run unelevated; the lab proves the elevated parent. The certificate and signing
steps were written without a guest run (the DER of AIA and CDP and the PFX export were checked in memory on the host with `certutil -dump`; stores and
`Set-AuthenticodeSignature` were not), so a step failure shows in `steps` of `sig-offline.json` and as a FAIL line.

## Tests
`cargo test -p uni-core --test sig` (12 + 1 ignored measurement): embedded and catalog valid and Microsoft; bad digest, unsigned, not PE; skips without a worker
(junction, offline attribute, in-use, `\\localhost\c$`, `GLOBALROOT`, relative path, packaged, missing, folder, too big); the worker is Low and gone after
the checker drops; no handle inheritance; hang timeout and the deny list; a crash contained; four hangs do not silence the next file; a failed canary turns `none`
into `catalogUnavailable` and caches nothing; cache hits and misses and `fresh`; the GUI and CLI exes work as workers. Unit tests in `sig.rs`, `sig/verify.rs`
(handle-is-what-is-verified in both branches, the HRESULT table) and `elevation.rs` (`worker_is_low` and the impersonation reverts). `cargo test -p uni-core --test who` has
the facts-row test; UI harness: shots `whosig`, `whosigbad`, `whosignone`, `whosigskip`, `whosigfakems`, `startupsigsb`, `startupsigloadsb`, `startupsigsyssb`,
`startupsigunchecksb`, `startupsigcatsb` and the self-test `startupsigchecksb` (11 checks, docs/ui.md). No `pipe_peer_checked` test: the pid comparison is inline in
`Worker::start` and a second client needs another process.

## Shortcuts
Each is a `// shortcut:` comment; the list is in docs/shortcuts-scan.md, "Signatures".
