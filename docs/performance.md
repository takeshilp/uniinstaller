# 0.18 performance and cancellation

Local development measurements on Windows, 2026-12-20. The comparison build is `a76493e` (0.17).
See the [acceptance criteria](plan-validation.md#performance) and [list fixture](plan-validation.md#list-sorting-experiment).
Timing is opt-in. The installed application sends no performance measurements.

## Setup

The PC ran Windows 11 build 26300 on a Ryzen 7 9800X3D with 16 logical processors. Core timings use release
binaries. Window tests use the debug Tauri app and a separate hidden WebView2 host at 1180 × 800, scale 1.
All times are milliseconds unless marked. A slash separates runs. UI and core fixture percentiles use nearest
rank. CPU seconds sum kernel and user time. The app peak is the process peak working set. The WebView2 figure
is the largest sampled sum of live child working sets, including shared pages. It is an estimate. No test
flushes caches or reboots Windows.

### Launch and cancellation

Both trees ran through `npm run tauri dev` in a seeded sandbox with 16 programs, a hidden window and the network
update check omitted in the test copy. The clock starts at creation of the application process, excluding the build,
and stops with the search field focused and a laid-out, enabled list. A new WebView profile measures first use on
a running OS. Ten more processes per build reuse their own profile. Each pair alternates which build runs first.

| Series | Build | New profile | Repeat median | Repeat p90 | Slowest | Median CPU seconds, app / WebView | Maximum MiB, app / WebView |
| --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| A | 0.17 | 890 | 1,180 | 4,329 | 6,780 | 0.17 / 1.23 | 43.3 / 346.9 |
| A | 0.18 | 977 | 899 | 4,003 | 7,272 | 0.18 / 1.22 | 43.2 / 330.5 |
| B | 0.17 | 787 | 682 | 741 | 758 | 0.16 / 1.12 | 43.1 / 314.8 |
| B | 0.18 | 751 | 676 | 814 | 1,190 | 0.16 / 1.09 | 43.3 / 317.7 |

An unpaired run showed a higher startup p90 (1,762 vs 1,452). In series A the slowest starts coincided
with 100% system CPU. Series B reversed the pair order. Its p90 differed by 9.9% and medians by under 1%.
There is no consistent startup gain. A true post-reboot run and a second PC remain open.

After eight immediate F5 requests the old marker request was rejected. In two independent 0.18 runs,
after a warm-up and ten cancellations per run, the median return to a usable program card was 2.6 / 2.8
(p90 3.5 / 3.6). The cancelled promises settled in 6.2 / 8.5 (p90 7.5 / 11.7, worst 25.1).
Every immediate next preview returned the same 21 synthetic candidates and no selection. These early
cancellations do not predict the duration of a Windows read that has already started.

A further series delayed Escape or the cancel button by 15, 35 or 45 ms and immediately requested another
preview. Return to the card took a median 2.6 (p90 3.0, max 3.4). The old promise settled after a median
23.0 (p90 49.9, max 54.1). The next preview took a median 83.8 (p90 111.7, max 120.3) and again returned
21 candidates without selecting any. This series includes the wait for the previous worker's slot.

### Warm read-only measurements

Each cell gives the median, p90 and maximum for the full run. Each revision has two independent runs.
The review probe covers the scan used by review without launching an uninstaller.

| Work | 0.17 run 1 | 0.18 run 1 | 0.17 run 2 | 0.18 run 2 |
| --- | --- | --- | --- | --- |
| Preview, 157 programs | 349, 575, 2392 | 393, 604, 2170 | 347, 548, 1840 | 334, 511, 1832 |
| Review, 111 programs | 587, 884, 2263 | 590, 788, 1952 | 597, 964, 2120 | 535, 712, 1682 |
| MSI subset, 45 programs | 648, 888, 1372 | 626, 783, 1062 | 638, 1028, 1192 | 578, 654, 897 |

All scans finished without errors. Both 0.18 runs met the preview and review targets. The MSI median
exceeded 600 in one of them. In run 2 the preview test used 228.6 CPU seconds and peaked at 45.2 MiB on
0.17, compared with 217.6 and 46.9 on 0.18. Review used 243.4 and 59.2, compared with 235.8 and 60.1.
Other processes accounted for roughly 44% of CPU capacity during the first review of this pair and 34%
during the second. These figures do not isolate an improvement in the scan itself.

The visible list (157 rows) took 171 / 169 on 0.17 and 233 / 175 on 0.18 by median. Including hidden
entries (492 rows) it took 171 / 168 and 223 / 176. The first 0.18 run missed the 200 target and the
second still had a higher visible p90 (204 vs 183). Two additional runs in reversed order, ten warm
observations per mode and revision in each pair, did not reproduce the increase.

| Inventory, 20 measured reads per cell | 0.17 median, p90, max | 0.18 median, p90, max |
| --- | --- | --- |
| Visible | 163.2, 171.8, 183.5 | 157.9, 170.8, 174.6 |
| Including hidden | 162.2, 180.9, 187.4 | 162.0, 173.7, 188.4 |

Each source-order comparison returned identical serialized lists. CPU time per process including the serial
controls was 24.3 / 22.9 seconds on 0.17 and 24.8 / 22.3 on 0.18. Both peaked close to 30 MiB.
A separate warm CLI invocation after 88,318 seconds of uptime took 308 for the list including process
startup. The first and repeated previews took 353 and 350, 180 and 225, then 217 and 219. They returned
25, 1 and 1 candidates respectively.

### Plan equivalence

The historical decision stream was byte-identical across four whole-inventory runs (two per build).
Each included 124 desktop programs and the review probe where a launch was available. Repeating the test with
the same extended reporter on both revisions produced identical evidence in original order.

| Output | Count | SHA-256 |
| --- | --- | --- |
| Decision rows | 5,446 lines, 712,714 bytes | `428dc3d9099cac87010afaab0bc5e9f66e51eefdb3397530add7420b1b753fc4` |
| Ordered targets and evidence | 2,406,416 bytes | `7c343e435833f937f361c7d4f3997ba2104272c8500adb30266ed53bb72921c2` |

The separate read-only check for system packages found 45 provisioned entries, including two unambiguous
Windows-publisher packages. Both were blocked in the list and the unelevated card.

## Programs

One inventory reply owns one cached ordering. The sort key and direction always matter. The installed-size map
matters only for size order. A refresh replaces the inventory even if the IDs are the same. Text and source filters
still run for every query. A separate normalized search index alone missed the interaction budget.

The list keeps its buttons or checkboxes in order. A row is reused until its app, selection or queue position,
size, missing-uninstaller marker or manager data changes. Blocks of 40 rows let WebView2 defer off-screen layout.
The placeholder height and each row use the same CSS variable. No row is removed just because it is off screen.
A new query starts at the top. A redraw of the same view keeps scroll and keyboard position. Repeated F5
restores the row or text selection after loading unless the user has focused another control.

The selected app and visible rows get the next icon slots. A scroll only invalidates the order until one of four
slots opens. The row and panel share a request. F5 discards late replies. The UI checks the full package name
and installation directory before using a size. For name or date ordering the first size request covers the
selected program, visible rows and aliases of those installations. The rest follow in one more request.
Size order uses one complete reply. Switching to size order during the first batch holds the result until the
second one arrives. Navigating away lets the UI cache the answers without rebuilding the active screen.

Within one request, identical names and paths share a bounded directory walk, including a failed walk.
Different builds, locations and future requests start independently.

### Deferred resources

Three independent runs used ten warm repetitions each. The icon probe used a fresh per-pass cache and
read resources serially, finding 110 icons for 157 programs. It excludes IPC. The size probe alternated
a single request and a split at eight packages, a fixed example of a visible group. Both methods returned
identical ordered answers for all 33 packages in every pair.

| Work | Median by run | p90 by run |
| --- | --- | --- |
| First eight icon lookups | 5.2 / 4.8 / 4.9 | 6.3 / 5.1 / 6.4 |
| All icon lookups | 91 / 89 / 90 | 107 / 100 / 135 |
| All sizes at once | 1356 / 1152 / 1156 | 1470 / 1335 / 1348 |
| First eight sizes | 369 / 335 / 336 | 463 / 383 / 367 |
| Both size batches together | 1300 / 1184 / 1233 | 1623 / 1373 / 1458 |

The first run's total p90 increased by 10.4% when split. The two repeats showed 2.8% and 8.1% increases.
Splitting helps visible rows arrive earlier and can delay the last size. Size sorting keeps one request.
The probe including both controls used 67.1 CPU seconds and peaked at 25.3 MiB in the first run.

### WebView2 results

Each process ran a warm-up cycle and 100 measured changes at each size, including 40 that retained the whole
list. The order was 0.17, 0.18, 0.18, 0.17 with size order reversed in the second pair. The frame time includes
dispatch, a layout read and two animation frames. It approximates presentation in a hidden host. Physical
display latency and assistive-technology output require a separate interactive check.

| Rows | Work | 0.17 | 0.18 |
| ---: | --- | --- | --- |
| 500 | Input to frames, p95 | 43.5 / 43.6 | 5.9 / 6.8 |
| 2,000 | Input to frames, p95 | 186.6 / 181.9 | 11.1 / 11.1 |
| 2,000 | Filter and order alone, p95 | 4.4 / 4.2 | 0.6 / 0.4 |
| 2,000 | Initial render, synchronous | 125.1 / 131.3 | 39.0 / 38.6 |
| 2,000 | Selection redraw and layout, median of six | 127.0 / 116.7 | 7.0 / 4.6 |
| 2,000 | Late marker redraw and layout, median of six | 138.9 / 118.3 | 6.3 / 4.8 |

All samples kept the expected sorted IDs, list heights and search focus. The budget is 100 ms at p95.
The host used letter tiles to separate layout from icon extraction. The full UI workload, including history,
used 21.39 / 21.33 WebView CPU seconds at 734 / 757 MiB peak in 0.17 and 5.69 / 5.00 seconds at 480 / 463 MiB
in 0.18. Short exploratory variants at 2,000 rows used 20 inputs each. Normalized keys alone reduced filter p95
from 4.3 to 2.9 ms but still took 124.8 ms to frames. Reusing elements alone took 83.4 ms, grouping layout
alone 16.8 ms, and the two together with cached order 8.5 ms. Only the longer two-series runs above were used
for acceptance. They met the budget without a virtual list.

A repeat after the keyboard changes reached 5.8 / 5.7 at 500 and 8.3 / 8.3 at 2,000 (p95).
Restricting the test host and WebView2 children to two logical processors gave 5.7 / 6.4 and 7.1 / 8.3.
With one, p95 varied more, at 44.8 / 45.8 and 48.9 / 11.4. The maximum over all four constrained
runs was 91.1. The checks confirmed the active processor masks, each query's result order and the full
scroll height for both sizes. All these runs used the same storage and CPU model.

## Read requests

Each WebView gets a page number from `app_info`. Within it the inventory, preview and history have separate
increasing request numbers. Older pages, repeated starts and late replies cannot replace a newer result.
Markers, sizes and icons follow the current inventory. They cannot start a generation. Settings can use an
outstanding history read. F5 explicitly starts another one.

There are two inventory slots so a slow Windows call leaves room for a refresh. Markers, package sizes, previews
and history each have one slot. Cancellation wakes queued readers even if the previous Windows call is stalled.
The blocking worker owns its permit until it returns, including when its caller goes away. A cancelled read
never publishes half a list. A preview checks between description,
ownership, trace and scan stages and joins any prefetch it started. Windows calls and an active scan can finish
after the screen has returned. Escape and the button restore the prior view and focus immediately.

These controls apply to read-only work. The separate [registry report](references.md) still uses its operation and
plan ticket. The same displayed object cannot start two concurrent JSON exports. A file write already requested
finishes, but a reply for an abandoned screen cannot replace its successor's message. No cancellation flag enters
an uninstall, post-uninstall scan, apply, restore, helper or journal commit.

## History

Each store is enumerated in order. Fewer than 32 entries stay on the calling thread. Larger stores can use up
to four readers including the caller, limited by available parallelism and the process affinity mask. A failed
thread start falls back to the caller. Chunks are assembled in enumeration order before the stable date sort.
Each valid operation ID goes through the full manifest decoder, including folder identity and schema checks.
The modification time for the displayed retention date comes from the same open file. The deletion policy and
the sweep's independent checks are unchanged.

Large plans were the main memory cost. Parallel decoding of four unrestricted manifests raised the mixed
test process peak from 30.1 to 36.8 MiB. Within one store, files over 128 KiB and files of unknown size now
share one decode slot. Individual manifests still have to fit in memory.

The UI computes coverage, totals, duplicates and expiration from the complete response. Over 160 matching
rows, it renders the first 96 and yields between batches. Filtering, refreshing or leaving invalidates pending
work. A keyboard jump outside the rendered portion completes the list. Returning to a saved row restores the
full list before focus and scroll. A corrupt manifest is always a warning, even if it is in the last batch.

### History measurements

The release fixture creates two stores with one broken manifest each. The 100- and 1,000-row cases use
ordinary operations of about 70 KB each. The large case contains 300 items per valid record (about 673 KB).
The table gives median and p90 for ten warm repetitions after checking the initial result. Each repetition
checks IDs, store identity, ordering, broken rows and the entire serialized response.

| Both stores | 0.17 median | 0.18 median | 0.17 p90 | 0.18 p90 |
| --- | --- | --- | --- | --- |
| 100 ordinary | 30.3 / 34.2 | 14.8 / 23.4 | 34.3 / 39.1 | 18.8 / 35.1 |
| 1,000 ordinary | 337.6 / 321.3 | 119.6 / 121.1 | 352.8 / 330.3 | 145.2 / 137.2 |
| 100 large | 178.4 / 160.6 | 168.1 / 167.3 | 199.3 / 198.0 | 179.8 / 186.8 |

Peak for the entire mixed fixture process, including setup and the 300-item apply, was 29.8 / 29.5 MiB
before and 32.9 / 33.2 MiB after. CPU was 17.73 / 16.42 vs 17.06 / 17.45 seconds. The extra 3–4 MiB prompted
the large-file limit and a separate measurement of both processes in the actual GUI.

On the same 1,000 legacy records in alternating order, one, two, four and eight decoders took median
171 / 177, 99 / 99, 59 / 59 and 39 / 38 ms respectively in the initial trial. On two logical processors
the last two were within 11 ms. With only one, parallel work gave no median gain. CPU affinity simulates
contention on this computer. It cannot represent a separate slow disk.

The offline UI alone at 1,000 rows took median 143 / 148 ms to the first frames in 0.17 and 39 / 34 in
0.18. Finishing all batches took 159 / 135 ms in 0.18. Batching prioritizes the first screen and may cost
more in total. At 100 rows both builds rendered synchronously.

In the debug Tauri window, a separate sandbox contained ordinary legacy manifests and one broken record.
Ten refreshes after warm-up timed the actual request through IPC to the first enabled, laid-out operation.
On 0.17 the median was 162 ms at 100 and 1,433 ms at 1,000. Two 0.18 runs reached 49 / 58 and 317 / 358
respectively (1,000-row p90 379 / 423, max 381 / 440). The last row took median 432 / 484 ms, p90 515 / 554.
The 500 ms target applies to the first interactive page. The 1,000-row series including warm-up used
12.30 / 14.67 CPU seconds (app / WebView) on 0.17 and 10.58 / 4.56 on the second 0.18 run. Peaks were
53.9 / 507.1 MiB and 57.4 / 468.8 MiB respectively. Background CPU load varied between runs.
An unrestricted delayed-cancellation run repeated the 1,000-row test after the keyboard changes. The first
interactive row took 285 ms by median (p90 386, max 397). The complete list took 377 ms (p90 476, max 512).

### Constrained window

The same sandbox driver also checked the actual process affinity of the app and each sampled WebView2 child.
In an isolated copy we optimized only `uni-core` and `serde_json` (`opt-level = 3` in the dev profile)
to separate decoder cost from window behavior. Cargo reported debug assertions and overflow checks enabled
in both crates and the app. No profile settings changed in the project.

| Logical processors and dev build | First of 1,000 median, p90, max | All 1,000 median, p90, max | CPU seconds, app / WebView | Peak MiB, app / WebView |
| --- | --- | --- | --- | --- |
| 2, ordinary | 538, 553, 554 | 605, 621, 626 | 7.81 / 3.70 | 54.0 / 470.5 |
| 2, optimized decoder | 140, 175, 189 | 218, 278, 279 | 1.88 / 2.16 | 50.3 / 506.2 |
| 1, optimized decoder | 366, 444, 531 | 555, 674, 716 | 1.63 / 4.97 | 51.5 / 475.6 |

The ordinary two-processor build missed the target. Optimizing the two crates made a large difference on the
same machine. One first-page outlier still exceeded 500 on a single processor. Each run checked eight F5s
from search, a double refresh at the end of History, the broken record and a fresh preview after cancellation.
In the optimized runs the 45 ms timer sometimes fired after the preview finished. The probe checked the completed
plan in that case and measured cancellation separately at 1, 4 and 8 ms. The median time back to the card was
3.2 and 4.7 on two and one processors, respectively. All fresh previews had 21 candidates and no selection.

## Journals

A disposable Notes operation with 300 extra shortcuts took 5.68 / 5.31 s including all checks in two release
runs. The following replay isolates writes. Each intent also settles the previous success, with one final save.
Each variation flushes every checkpoint. The full snapshots use atomic replacement. Times exclude collecting
file lengths and the read-back comparison.

| Replay of 301 checkpoints | Total bytes per run, approximately | Elapsed ms | Median / p90 per write, ms |
| --- | ---: | ---: | ---: |
| Current pretty JSON | 171.0 MB | 1,072 / 1,069 | 3.14 / 3.66 and 3.35 / 4.19 |
| Compact full JSON | 109.5 MB | 804 / 945 | 2.63 / 2.94 and 3.02 / 3.84 |
| Immutable base and intent events, including base creation | 0.632 MB | 279 / 281 | 0.97 / 1.12 and 0.99 / 1.09 |

The replay is part of [the fixture test](../crates/core/tests/performance.rs). Reopening both full versions
through `ops::load` must recover every field. The event prototype reconstructs the success path, checks the
operation, plan time, sequence, target and prior intent, and reports the last complete byte offset. A torn last
frame retains the pending item. A malformed complete record fails the replay.

The test covers a narrow success path. It does not establish safety for a new journal. Compact snapshots have
no demonstrated whole-operation gain. The shipping writer, schema and recovery rules remain unchanged.
An event format would need old-reader behavior, safe migration and rollback, interruption at every write,
disk-full cases, retention, mixed results, restore and compatibility across stores before adoption.

## Checks

From the repository root on Windows, run each measurement on its own.

```powershell
python -B tools/ui-harness/timing.py
python -B tools/ui-harness/selftest.py programs18sb history18sb reads18sb sizes18sb icons16sb sort16sb
node --test tools/ui-harness/programs.test.mjs
cargo test --locked --release -p uni-core --lib history_worker_timing -- --ignored --nocapture
cargo test --locked --release -p uni-core --test performance history_scale -- --ignored --exact --nocapture
cargo test --locked --release -p uni-core --test performance journal_scale -- --ignored --exact --nocapture
cargo test --locked --release -p uni-core --test real_system real_system_deferred_reads -- --ignored --exact --nocapture
```

Open the two local URLs from `timing.py` in separate fresh windows at the same viewport and scale. Leave each
page visible until the JSON summary appears. The second page reverses size order. The page uses a mock bridge,
omits native startup and keeps the raw samples in `window.timingSamples`. It checks focus and exact ID order
after every input. Never use virtual time for this benchmark. The deterministic mock tests use virtual time
only to check behavior. The two `performance` tests create their own disposable sandbox fixtures. The last
command is a read-only measurement of actual icon resources and package folders.

To compare two revisions on an unchanged machine, run these checks separately in ordinary non-elevated
PowerShell sessions without sandbox, lab or dump variables. Keep the same test reporter on both revisions.
The inventory test alternates source order and checks the entire serialized answer in each pair.

```powershell
cargo test --locked --release -p uni-core --lib real_inventory_source_timing -- --ignored --nocapture
cargo test --locked --release -p uni-core --test real_system real_system_preview_timing -- --ignored --exact --nocapture
cargo test --locked --release -p uni-core --test real_system real_system_review_timing -- --ignored --exact --nocapture
$env:UNI_PREVIEW_DIGEST = '1'
$env:UNI_PREVIEW_REVIEW = '1'
cargo test --locked --release -p uni-core --test real_system real_system_preview_dump -- --ignored --exact --nocapture
```

The two hashes cover the historical lines and the ordered evidence with targets, group, blocks, score, tier,
preselection, linked choices, rights and no-copy flags. Digest mode writes no inventory file. A partial scan
fails the comparison. The separate Program Files walk summary in `real_system_preview_timing` can change with
live file metadata. It is not the plan comparison.
