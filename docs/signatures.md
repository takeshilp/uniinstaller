# Signatures (roadmap 6 / 5c Authenticode, 6b AppContainer worker)

The Authenticode signature of a file, shown in "Кто ссылается на файл" and on the Startup tab. **Display only**: a signature is never evidence, a block
or a permission, and nothing the scan or an uninstall does depends on it. Code: `crates/core/src/sig.rs` (parent, checker, worker entry),
`sig/proc.rs` (container profile, job, pipe, spawn), `sig/verify.rs` (WinTrust, worker side), `elevation.rs` (`worker_token`, `Impersonating`), model types in
`model.rs` (`Signer`, `SigState`, `SigKind`, `SigWhy`).

## The rule: the GUI process never parses a file's signature
A crafted PE, PKCS#7 or catalog can attack `WinVerifyTrust`, crypt32 or the PE SIP. So the check runs in a short-lived worker, a copy of our own exe
(`uniinstaller.exe --sig-worker <pipe>`, `uni sig-worker <pipe>`, `uni-lab sig-worker <pipe>`):
- **Token:** the window's token filtered (`CreateRestrictedToken(DISABLE_MAX_PRIVILEGE | LUA_TOKEN)`, Administrators deny-only), **Low integrity**
  (RID 4096), whatever the window runs as. An elevated window hands the worker nothing a Low process of the user could not open.
- **AppContainer (roadmap 6b):** on top of that token the worker is created as a lowbox: `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES` with the SID of the
  per-user profile `Uniinstaller.SigWorker` and **no capabilities**. No `internetClient`, no `privateNetworkClientServer`, no user-profile access: the
  container reads only what ALL APPLICATION PACKAGES may (Windows, Program Files) and has no network capability. **A profile is required:** a SID that
  was only derived (`DeriveAppContainerSidFromAppContainerName`) does not start any process (0x80070002, measured; docs/bugs-lab-scenarios.md), so the first
  start creates the profile (`CreateAppContainerProfile`; on ERROR_ALREADY_EXISTS the SID is derived) and the uninstaller removes it
  (`uniinstaller.exe --remove-sig-container` from the NSIS pre-uninstall hook, not on an update; a portable copy leaves it: a few registry keys and an
  empty folder). Consequence: all workers of one user share one container (no per-worker SID), see the threat model. The hello reads the token back:
  `appContainer: true`, `caps: 0`; the parent refuses a container worker whose hello says otherwise.
- **Job** (`PROC_THREAD_ATTRIBUTE_JOB_LIST`, so the worker is inside from its first instruction): kill on close, die on unhandled exception, one
  active process, 512 MiB, UI limit 0xFF (no desktop, clipboard, handles, exit-windows).
- **Mitigations from creation:** block non-Microsoft binaries, prohibit dynamic code, disable extension points, no remote images, no low-label images,
  prefer System32 images, strict handle checks; child processes restricted. `bInheritHandles = FALSE`; flag `DETACHED_PROCESS` (see bugs below).
- **Hello:** the worker's first line says Low, not elevated, not restricted and which policies it reads back as on; the parent refuses anything else.
- **Channel:** a named pipe `\\.\pipe\uni-sig-<128-bit hex>`, first instance, one instance, DACL `D:P(A;;GA;;;<user>)(A;;GRGW;;;<container>)` plus a Low mandatory label
  (in Low mode the container ACE is absent),
  remote clients rejected, the connecting client's pid compared with the spawned pid, overlapped I/O with timeouts (`CancelIoEx`). Line-JSON with
  `deny_unknown_fields`; the parent validates every reply (`validate`: state/kind/why combinations, name length and control characters, time range).
- **The worker opens nothing.** The parent opens each file **as the worker's own token** (impersonating a copy of it), checks the final path equals
  the walked path, the attributes (cloud placeholders are skipped), the size cap and the `MZ` bytes, then duplicates a read-only handle into the worker.
  WinTrust gets that handle and a **bogus unopenable path** (`\\?\C:\<uni-sig>|.exe`), so if it ever opened by name instead it would fail rather than
  verify another file. The PE SIP GUID is forced; no third-party SIP DLL loads.
- **Paths from registry text** (malware may write them): no network, device, NT, relative or wildcard path, no link, no `WindowsApps`, no cloud
  placeholder is ever opened (`who::resolve` rules).

## The container mode: fallback and the user's own distrust (roadmap 6b)
- **Fallback to the Low worker** (`Checker::try_session`, `fallback_allowed`): only when the **first** start of a checker fails (no profile, the image cannot start in the
  container, a hello that is not a container, a canary that is not valid in it). Never after a container worker has passed hello and canary (then a failure
  is `failed`/`timeout` as before and the checker fails closed), and **never on a pid mismatch of the pipe peer** (that is an attack, not a fault: the
  checker stops). So a compromised worker cannot talk the parent into the weaker mode. Results carry `Signer.isolated`: `Some(true)` from a container,
  `Some(false)` from the fallback, `None` for a skip that never reached a worker; the cache keeps it. The GUI line says the check was isolated or not;
  `uni sig` prints a note on stderr for `Some(false)`.
- **The user's Disallowed store:** the container cannot read `HKCU` (its own registry hive is empty), so a certificate the user distrusted in their own
  `Disallowed` store would show `valid`. The worker returns the chain (at most 10 uppercase SHA-1 thumbprints, taken from the WinTrust provider data); the
  parent looks each up under `HKCU\Software\Microsoft\SystemCertificates\Disallowed\Certificates\<thumbprint>` and then overrides `valid` and `untrusted` to
  `untrusted/distrusted` (0x800B0111), never the other way (`apply_user_disallowed`). A `Disallowed\CTLs` subkey (a user CTL the parent does not parse) forces the
  Low worker for the whole checker. The machine store is read by the container itself.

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
  set to `26100.10075` after the lab run 20261212-044355. The line says only what was proven: "Отзыв и сертификаты издателей по сети не запрашиваются (проверено на Windows N)". The download of a missing Microsoft root by Windows was **not demonstrated** (known gap, docs/shortcuts-reports.md).

## Threat model, written as it is
A crafted file may exploit WinTrust inside the worker. The worker then runs code as **the same user**, at Low, in an AppContainer with no capability:
- it **cannot read the user's files** (the profile and the data drives: an AppContainer is checked against ACEs for its own SID or ALL APPLICATION PACKAGES, and
  Users/Authenticated Users/Everyone ACEs do not count; lab: `err:5` for a profile file and for the profile folder) and **cannot open a TCP connection or send UDP**
  (loopback v4 and v6, the guest's LAN address: connect timed out, UDP `sent` but no listener saw it), with the firewall on and off alike (f2), so the line does
  not depend on the firewall service;
- it cannot write medium objects (files, HKCU), start a child (job, child policy), load a non-Microsoft DLL (policy), reach another checker's pipe (128-bit
  name, one instance, the DACL grants the user and this container only; a decoy pipe without the container's ACE answers `err:5`) or touch the GUI (UI limits); it dies with the job. Its answer is display only.

**Residuals, measured or known (nothing here is closed):**
- **DNS stays open.** A lookup from the container is not refused: the DNS-Client log showed the queries (the system resolver service sends them, not the worker), the answer was
  `11001` (the name has no host). A compromised worker could leak a few bytes in a host name. This is why the UI says "нет *прямого* доступа к сети". Upgrade: none known without a capability-free resolver block.
- **Workers of one user share one container.** The profile is per user, not per worker (a derived-only SID cannot start a process), so a compromised worker can open the
  process of another worker of the same user (lab `openproc:@other` `ok`; the parent is refused, `err:5`). Another checker's *pipe* is still safe (first instance, pid check, DACL), and the checker fails closed after its first container start.
- **Read access of ALL APPLICATION PACKAGES:** the worker reads what that group may: Windows, Program Files, parts of ProgramData. Public by design; nothing of the user's.
- **Kernel, other services, the catalog and crypto services** are reached through their own RPC endpoints; an exploit of those is not contained here.
- **FAT/exFAT volumes** carry no ACLs (an AppContainer cannot read a file there at all, so the parent's handle is what is verified): no probe, shown as not measured.
- **The user's own certificate stores** (HKCU) are not visible in the container: `Disallowed` is applied by the parent (above); an intermediate or root known only from `CurrentUser\CA` or `CurrentUser\Root` gives `untrusted/chain` or `root` instead of `valid` (lab h3: Low `valid`, container `untrusted/chain`). Safe direction; the user CTL forces the Low worker.
- **A portable copy leaves the profile** (a few registry keys and an empty folder `%LOCALAPPDATA%\Packages\uniinstaller.sigworker`); the installed program removes it on uninstall (not on update).
- **The fallback** (the first start fails: no profile can be made, a group policy, an old Windows) is the Low worker: it **can** use the network and read the user's files; the result says `isolated: false` and the page says so.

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
- **AppContainer worker (6b), measured in Windows Sandbox (build 26100.10075) and on the owner's machine (26300):**
  - **A profile is required (G0a).** A derived-only SID (`DeriveAppContainerSidFromAppContainerName`) fails with 0x80070002 for every image, token and flag tried, with no ACE or with one on the exe, the folder or a Program Files copy (run 20261212-083856, `sig-spawn-diag`). The same SID from `CreateAppContainerProfile` starts `cmd.exe` and `uni-lab` with **no ACE at all** (stage 1 in every run). So no per-worker SID, no ACE on our exe, and a profile whose life is the owner's Q1 default.
  - **State (b).** The profile adds 15 entries to the state script's lists (registry `AppContainer\Mappings\<sid>` and `Children`, `AppContainer\Storage\uniinstaller.sigworker` and `Children`, the moniker values, `%LOCALAPPDATA%\Packages\uniinstaller.sigworker`); no firewall rule, loopback exemption or other folder. After `uniinstaller.exe --remove-sig-container` (the uninstaller's call, exit 0) no entry names the container or its SID. Six unrelated entries (a system package's `Internet Settings` cache keys) appeared in the guest in both runs: reported as a RISK, not ours.
  - **Hello (c).** Container: `appContainer true`, `caps 0`, `rid 4096`, not elevated, not restricted, all four policies on, and it **cannot list the profile** (`profile false`); the Low control lists it (`profile true`).
  - **Equal answers (e).** The five lab leaves in phases 1, 2 and 3 and `ntdll.dll`, `cmd.exe` (catalog) and the Administrators-only file give the same state, kind and Microsoft flag in both modes; every product run, both modes, is silent for every observer of rule 37 (CRL, OCSP, AIA, DNS, SMB, LDAP).
  - **Host, real machine (G1):** 121 present startup files: container cold pass **0.887 s**, Low 0.915 s (baseline 1.10 s), warm 19 ms, worker start with canary 46 ms; 121 equal, 0 different; the oracle (`Get-AuthenticodeSignature`) still disagrees only on the 4 packaged files. The first run after the profile was created took 2.4 s with the lab sandbox running next to it: a first-start and load effect, not repeated.
  - **Races (host tests):** `CreateAppContainerProfile` called by parallel checkers failed with 0x8007000A, 0x80070020, 0x800703FA and 0x80070057 (five of 19 tests); the creation and removal now take a named mutex `Local\Uniinstaller.SigWorker.Profile` (10 s).
- **Lab `sig-offline`:** PASS with one known gap (below); rerun after 6b through the container: PASS, run 20261212-132409.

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
The guest has networking on for this scenario only (`"network": true`): with no network Windows skips URL retrieval (`NetworkConnectivityStatus 0`, error 0x8CA "network connection does not exist"), so a control could never fire and every observer would be silent for the wrong reason. Requests are attributed to a process (the listeners look the client up, CAPI2 events carry `ProcessName`): the product and the controls are `uni-lab.exe`; the harness's PowerShell, `svchost` and Defender are listed apart. The sandbox's own host-guest share (SMBClient event with share `\\VSMB-{guid}`, transport VMBUS, server 0.0.0.0) is not SMB traffic and is counted apart. Verified run: 20261212-044355 on Windows 26100.10075 (docs/lab-scenarios-security.md): PASS with one known gap. **What the lab proved:** no request from the product (Low worker and parent, `uni-lab.exe`) for CRL, OCSP, AIA caIssuers or Authority Information Access URLs of the five classes (HTTP by address, HTTP by name, SMB, LDAP, a name with no hosts entry), with an untrusted chain (intermediate missing), an untrusted root and a trusted root, each class's observer shown to fire by a positive control; and none while a Microsoft root was missing from the stores (cold run). **What it did not prove:** that Windows would not download a missing Microsoft root in the product's process; Windows never attempted that download from `uni-lab.exe` even in the control, so that observer is unproven.
Gaps by design: the lowered (Medium parent) run is covered by the host tests, which run unelevated; the lab proves the elevated parent. The certificate and signing
steps were written without a guest run (the DER of AIA and CDP and the PFX export were checked in memory on the host with `certutil -dump`; stores and
`Set-AuthenticodeSignature` were not), so a step failure shows in `steps` of `sig-offline.json` and as a FAIL line.

## The lab scenario `sig-container` (rule 38)
`powershell -NoProfile -ExecutionPolicy Bypass -File lab/lab.ps1 -Scenario sig-container -TimeoutMin 45` (about 20 minutes: each observed run costs 35 to 67 s in the guest; the
default 20 minute driver timeout is too short). No install and no uninstall. The guest script `lab/guest/sig-container.ps1` reuses the observers, certificates and signed
copies of `sig-offline`, adds listeners (TCP 127.0.0.1:80/:8080/:389, [::1]:8081, the guest address :8082, UDP :9999) and a share, and records, with `docs/measure/container-state.ps1`
(read-only; also usable on the owner's machine) the state before, while the profile exists, and after `--remove-sig-container`. Steps: a start (an ACE for ALL APPLICATION PACKAGES only
if a stage fails; diagnostics `sig-spawn-diag`), c and d (`uni-lab sig-contain`: hello, pipe probes incl. a decoy without the container's ACE, `openproc`), phases 1 to 3 and the Microsoft and
Administrators-only files in **both modes** (`uni-lab sig --low|--container`) with observers, controls, f and f2 (read/list a profile file, TCP v4/v6/LAN, UDP, UNC, DNS; firewall on, then off), and h (the leaf, the intermediate in `CurrentUser\Disallowed`, and in `CurrentUser\CA` only).
Analyzer rule 38: FAIL for a failed step, no container start, a profile trace after its removal, a hello that is not a container, a probe that got through, `valid` in the container where Low is not, a lost `distrusted`, a product run seen by an observer or a lost control; RISK for a control that did not work, a difference in the safe direction, an ACE that was needed.
**Verified run 20261212-131032: RISK** (the earlier 124607 had the same data; 131032 has the fixed result file): every gate above met; the two RISK lines are the six unrelated guest keys and the UNC probe, whose Low control also got `err:65` (a share needs a password the guest account does not have), so the UNC class is unproven (TCP to the LAN address, the same transport class, was blocked). `SIG_CONTAINER_BUILD` in `ui/app.js` is `26100.10075` from this run.

## Tests
`cargo test -p uni-core --test sig` (19 + 2 ignored): beside the earlier ones, the worker is an AppContainer (gone after drop), two workers share the profile container but not pipes, Low mode still verifies embedded
and catalog, `isolated` follows the mode and the cache, the container cannot read a profile file or connect (with Low controls), a pipe without the container's ACE refuses it (debug), a failed first start falls back
once, a failure after a container start fails closed. Unit tests: the pipe SDDL, the fallback classification (a pid mismatch never falls back), the Disallowed override (never raises), the chain format, the hello cases. **These tests create the per-user profile
on the machine that runs them**; remove it with `cargo test -p uni-core --test sig remove_the_profile -- --ignored` (also `uniinstaller.exe --remove-sig-container`). The ignored `real_system_sig` now also runs the Low worker and requires every difference to be in the safe direction. First CI run: not made here; treat it as a measurement (does the runner allow profiles).

Older tests, unchanged: the first 12 of that suite and one ignored measurement: embedded and catalog valid and Microsoft; bad digest, unsigned, not PE; skips without a worker
(junction, offline attribute, in-use, `\\localhost\c$`, `GLOBALROOT`, relative path, packaged, missing, folder, too big); the worker is Low and gone after
the checker drops; no handle inheritance; hang timeout and the deny list; a crash contained; four hangs do not silence the next file; a failed canary turns `none`
into `catalogUnavailable` and caches nothing; cache hits and misses and `fresh`; the GUI and CLI exes work as workers. Unit tests in `sig.rs`, `sig/verify.rs`
(handle-is-what-is-verified in both branches, the HRESULT table) and `elevation.rs` (`worker_is_low` and the impersonation reverts). `cargo test -p uni-core --test who` has
the facts-row test; UI harness: shots `whosig`, `whosigbad`, `whosignone`, `whosigskip`, `whosigfakems`, `startupsigsb`, `startupsigloadsb`, `startupsigsyssb`,
`startupsigunchecksb`, `startupsigcatsb` and the self-test `startupsigchecksb` (11 checks, docs/ui-mocks.md). No `pipe_peer_checked` test: the pid comparison is inline in
`Worker::start` and a second client needs another process.

## Shortcuts
Each is a `// shortcut:` comment; the list is in docs/shortcuts-reports.md, "Signatures".
