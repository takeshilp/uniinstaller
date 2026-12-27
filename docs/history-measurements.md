# History costs on synthetic stores

Measured 2026-12-27 using the reader and UI from `5f4cc57`. The 1,000-row list had a **72.1 ms median to its first usable
page** in a hidden release-mode WebView2 test window. The full list took 139.9 ms. All ten warm first-page measurements
were below the proposed 500 ms target on this PC. Keep the production reader unchanged. There is a memory trade-off in
the store scheduling experiment below.

## Reproduce

From the repository root with the locked Rust dependencies available locally, Node 24 and WebView2 installed, run each
command separately. Avoid unrelated builds during timings.

```powershell
cargo test --locked --release -p uni-core --test history_cost -- --nocapture
node tools/ui-harness/history-cost.mjs
node tools/ui-harness/history-cost.mjs --webview
```

- [Rust test and generator](../crates/core/tests/history_cost.rs) uses temporary sandbox directories. Debug builds run a
  reduced correctness check. Release mode creates 100 or 1,000 ordinary records, 100 large records and an error set.
  The two normal stores take alternating IDs. Inputs combine the [compatibility samples](../crates/core/tests/fixtures/history_compat.json)
  and a file candidate from the [old test plan](../crates/core/tests/fixtures/manifest-0.1.1.json). These are artificial
  manifests. No application, file payload or real registry entry is needed. Leave a drive letter free between D and Z.
- [Node harness](../tools/ui-harness/history-cost.mjs) measures just the pure backup-window and filtering calculations
  by default. The optional switch creates an offline Cargo project, a private WebView2 profile and a copy of the UI under
  `target/ui-harness`. Its build uses a copy of the workspace lockfile. Only the fixture host is launched. The host can
  read the four generated datasets and return a report. It has no application startup, installer, helper or updater commands.
- The window runs the production [read queue](../src-tauri/src/read_job.rs), both-store decoder and [History page](../ui/app.js).
  It replaces startup, unrelated window events and the backup settings response. It returns an extra elapsed-time value over
  real Tauri IPC. Each fixture verifies the source bytes and operation directories after all reads.
- Windows 11 Pro x64 build 26300, Ryzen 7 9800X3D, 16 logical processors, Rust 1.101.0, Node 24.24.0, Tauri 2.12.6,
  installed WebView2 159.0.4402.78, 1180 × 800 CSS pixels at scale 1. Times are milliseconds. Use nearest-rank percentiles.
  The first sample is excluded from warm statistics. The fixture has just been written. This is a warm filesystem on
  one machine. No cache flush, reboot, physical display latency, second disk class or signed build is represented.

## Reader and transport

The serial probe times individual file reads to UTF-8, full operation deserialization, summary calculation and a stable
descending sort of those summaries. The production column independently times `ops::combined_history`, including directory
enumeration, validation, per-store limits and the merge. Each of ten pairs alternates which path runs first. The serial
columns cannot be summed to predict the production wall time. Encoding is a separate `serde_json::to_vec` measurement
of the complete production reply. The comparison uses the full serialized rows, IDs, stores, order and error states.

| Input | Example bytes / reply bytes | Read | Decode | Summary | Sort | Encode | First core | Warm core median / p90 / max |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 100 ordinary | 70,173 / 49,135 | 3.16 | 9.74 | 0.025 | 0.002 | 0.052 | 10.09 | 6.72 / 8.01 / 8.11 |
| 1,000 ordinary | 70,173 / 493,287 | 29.56 | 107.98 | 0.230 | 0.009 | 0.426 | 73.67 | 51.63 / 56.01 / 59.37 |
| 100 large | 671,685 / 49,935 | 9.88 | 107.01 | 0.201 | 0.001 | 0.056 | 131.28 | 127.74 / 136.04 / 136.90 |
| 5 manifests and unavailable store | Varies / 1,937 | — | — | — | — | 0.003 | 3.99 | 0.30 / 0.45 / 0.46 |

Ordinary records have 87 candidates and 3 removed items. Large ones have 722 candidates and 300 removed items.
The [existing 128 KiB rule](performance.md) serializes large decodes within one store. Full decoding was the largest
serial phase. The large set sends a small summary payload despite its 67 MB of input. The first release run before
adding the scheduling comparison gave core medians of 6.17, 45.13, 104.01 and 0.22 ms. Normal run-to-run variation
matters when comparing patches.

## Window results

The window alternates ascending and descending case order for ten warm repetitions. Each starts just before `loadHistory`.
The native interval includes the request slot, blocking worker and combined reader. Transfer is the page's round trip
less that interval. It includes dispatch, serialization, IPC and JS delivery. Do not add the independent encoding column
again. The first action is an enabled operation with a positive layout rectangle in the viewport followed by two animation
frames. The full time waits for all rows, a cleared busy flag and a layout read. Identity checks follow the timer.

| Input | Native median / p90 | Transfer median / p90 | First sample to action / full | Warm action median / p90 / max | Warm full median / p90 / max |
| --- | --- | --- | --- | --- | --- |
| 100 ordinary | 6.00 / 7.52 | 1.96 / 2.14 | 21.6 / 21.6 | 21.9 / 25.0 / 25.8 | 21.9 / 25.0 / 25.8 |
| 1,000 ordinary | 46.53 / 59.02 | 4.82 / 5.21 | 78.6 / 144.8 | 72.1 / 78.0 / 86.8 | 139.9 / 150.4 / 157.1 |
| 100 large | 114.85 / 120.20 | 2.16 / 2.46 | 150.0 / 150.0 | 133.3 / 135.9 / 147.7 | 133.3 / 136.0 / 147.7 |
| Error set | 0.42 / 0.60 | 1.32 / 1.48 | 108.6 / 108.6 | 16.6 / 16.7 / 16.7 | 16.6 / 16.7 / 16.7 |

- The first batch had 96 of 1,000 rows. The other cases rendered in one batch. The standalone Node calculation
  medians were 0.009 and 0.091 ms for 100 and 1,000 rows. These numbers include no DOM, IPC or rendering.
- The error set shows six rows. The unavailable protected store is distinct from a malformed record and a future schema.
  The primary item, old D2 and disconnected volume remain separate. D2 has no backup. The secondary slot retains its
  eight-byte estimate. The [compatibility checks](history-compatibility.md) establish the actual restore refusal and the
  0.15/0.17 versus 0.19/0.21 reader boundary. Reading metadata never changes the schema or reconnects a disk.
- A search with no hits still explains partial coverage. Selecting only the available store clears the warning.
  A manual refresh beats a held, late empty response. Changing the query during the 1,000-row render leaves one match,
  without a stale append. An early harness iteration searched the wrong case after reversing the order. The final control
  first loads the error set explicitly and verifies the unavailable store.
- The native test process peaked at 15.2 MiB before the scheduling experiment. The separate Tauri host peaked at
  34.24 MiB. The largest sampled sum of live WebView2 descendant working sets was 481.59 MiB, including shared pages.
  An external sampler matched the fixture executable, followed parent process IDs and sampled 34 times over 4.80 s.
  These are whole-run peaks across cases. No application profile or process unrelated to the fixture contributed.

## One follow-up to evaluate

**Test a bounded overlap of the two store reads.** Keep one shared large-record allowance and an overall worker limit.
Keep sequential operation under CPU pressure and when one store is absent. This proposal has no effect on a shipped reader.

The test compares sequential and concurrent calls to the existing `ops::history` before the final merge, alternating order
for ten pairs and comparing both serialized store results. This measures potential savings only. Full application routing,
cancellation, merged warning order and memory limits would need separate verification before adopting the change.

| Records | Sequential median / p90 | Concurrent median / p90 | Median saving |
| --- | --- | --- | ---: |
| 100 ordinary | 7.16 / 7.39 | 4.06 / 4.42 | 3.09 |
| 1,000 ordinary | 58.63 / 60.28 | 33.42 / 34.12 | 25.21 |
| 100 large | 114.80 / 119.37 | 65.92 / 67.99 | 48.88 |

Peak memory reached 17.4 MiB after the paired test. To separate the schedules, a temporary release probe reused
`Sample::new` and the same two public store reads. Each process generated one case, saved a serial reference, made ten
reads with one schedule, compared all response bytes and called `unchanged`. Four pairs of fresh processes per case
alternated launch order. Half the series used only the first two available CPU bits on the probe process, with the
mask read back. The table gives 40 timings per cell and the median of four process peak working sets. This simulation
does not represent a second PC.

| Logical CPUs | Records | Sequential median / p90 | Concurrent median / p90 | Sequential / concurrent MiB |
| ---: | --- | --- | --- | --- |
| 16 | 1,000 ordinary | 47.49 / 55.10 | 31.53 / 42.39 | 11.89 / 12.51 |
| 16 | 100 large | 128.40 / 137.57 | 65.69 / 75.62 | 12.64 / 15.17 |
| 2 | 1,000 ordinary | 135.07 / 144.69 | 137.11 / 141.95 | 10.47 / 10.65 |
| 2 | 100 large | 138.37 / 148.50 | 102.86 / 112.68 | 12.52 / 13.85 |

Unrestricted overlap increases the large-case process peak by about 20% on this machine, above the 10% investigation
threshold in [the measurement protocol](plan-validation.md). Two CPUs show no ordinary-case median gain. A future trial
should aim to reduce the 1,000-row whole-reader median by at least 15% in two independent runs with no more than 10%
growth in peak memory or p90 in any case. Require the same IDs, ordering, store routing, cancellation and refusal behavior,
including a missing store, equal timestamps and a failed worker start. Keep the present implementation until those checks pass.
