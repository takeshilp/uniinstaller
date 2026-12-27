# Release visibility in an isolated guest

On 2026-12-27 the installed 0.15.0 client offered 0.22.0 even when a separate reader
could not fetch the portable archive. A correct signature on the installer cannot
establish completeness of the download set. Keep the [staging prototype](release-staging-prototype.md)
local. This experiment measured controlled HTTP responses. The live release service,
its caches, tag behavior and access rules were outside the experiment.

## Reproducing the observation

1. Build the Windows x64 sources below in separate clean folders. Use one disposable
   updater key pair for the two packages. Override the public verification key,
   the single feed endpoint and the test version fields in the private build copies.
   Sign NSIS packages outside the guest. Keep the private key out of the mappings.
   Verify the version-bound signatures, reject a one-byte mutation and match both
   executables plus the empty `portable` marker inside the archive.
2. Start a fresh Windows Sandbox with networking, clipboard redirection, audio input
   and vGPU disabled. The run used Windows build 26100 and 4 GiB. Refuse a different
   token, missing lab marker, writable inputs, a live network adapter, a debug driver
   or any input digest mismatch. Use a separate empty output mapping.
3. Install the source package inside the guest, check the installed binaries, create
   one recoverable test operation in each store and a pending one-item queue. Keep an
   unrelated file next to each quarantined target. Verify both histories after closing
   the window and restore both targets using the guest driver.
4. Bind the TLS server only to IPv4 loopback on port 34611. The configured feed is
   `https://localhost:34611/latest.json`. Use a short-lived CA confined to this guest.
   The server owns a private directory restricted to Administrators and SYSTEM. Only
   GET is served, with no control route. The separate observer must fail to list the
   publisher directory. Give neither reader a signing key, TLS key nor release credentials.
5. Start the genuine installed WebView and an independent Node 24 reader at medium
   integrity (8192), without elevation. Use the ordinary Tauri `update_check` command.
   For every phase the independent reader makes four requests without redirects,
   checks each successful body against its pinned SHA-256, checks the offered version
   and destination, and requires empty bodies on the other statuses. The test server
   controls visibility separately from its private authoring directory. No installer
   request is allowed from the application.

## Measured results

The last observation was recorded at 12:14:58 UTC, run `channel02`. Elapsed times
in milliseconds use the publisher process clock. The initial automatic check at
2,574 ms received 204. In the table, HTTP codes and the private copy each follow
the order feed, installer, detached signature, portable ZIP. A plus denotes an exact
copy, a dash a missing file and X a deliberate 128-byte truncation.

| Elapsed ms | Publisher state | Private copy | Independent GET statuses | Installed client |
| ---: | --- | --- | --- | --- |
| 3,617 | Before staging | `----` | 204, 404, 404, 404 | No offer |
| 4,202 | ZIP missing | `+++-` | 204, 404, 404, 404 | No offer |
| 4,708 | ZIP write interrupted | `+++X` | 204, 404, 404, 404 | No offer |
| 5,274 | Complete, still private | `++++` | 204, 404, 404, 404 | No offer |
| 5,888 | Complete, visible | `++++` | 200, 200, 200, 200 | 0.22.0 |
| 6,481 | Forced ZIP visibility failure | `++++` | 200, 200, 200, 404 | 0.22.0 |

The independent reader made 24 requests. The client made seven metadata requests
and zero installer requests. Its refusal to fetch the installer without approval
was also checked by dismissing a valid offer in `smoke07`. Five files covering both
stores and the queue were byte-identical before and after the checks. The menu
was unchanged. Both restores succeeded. No update was installed in either case.

## Exact lab inputs

| Component | Revision or SHA-256 |
| --- | --- |
| 0.15.0 source from the public tag | `7eef4c9ef272f62245691738ef27f969d8096c21` |
| 0.22.0 source from the local baseline | `ae57a81d58f77851a4fd406b6f641a385df0d107` |
| SHA-256 of the trimmed public test key text | `04951f16de478ba4aa5f974f3cea89556c051659619ec8d676c6c56db11e8f98` |
| 0.15.0 NSIS | `25AF92FD17E037DE37069E6504BA240048F80C2B3B5E3495F90FD4017770B0B0` |
| 0.22.0 NSIS | `D0BC904685D7D12781CBD4B2027549EFD284D32941D344B0D6BFE5430206F177` |
| 0.22.0 detached signature | `7C75736A4E36626C3F45EDA7228116E4DE398A4665F58023E3E55B2BB7F58784` |
| 0.22.0 local feed | `DE3CE2E78600A1FBC58E2650FA5B4DFF67E36C9F945E2308F47BE437E989316D` |
| 0.22.0 portable ZIP | `58640A85900581CD46E628E467B0D1C2725F1458B142BADDE481833FE26C933E` |

These hashes identify test rebuilds only. Production eligibility still requires
verification of the exact approved release bytes and independent retrieval of the
whole set. A working local visibility switch supplies no evidence about the order
in which a hosted service would expose assets.
