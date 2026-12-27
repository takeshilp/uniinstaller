//! Synthetic History costs. A debug run checks correctness on small stores.
//! Release runs measure the reader. The optional WebView2 host reuses these exact inputs.
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use uni_core::env::Env;
use uni_core::model::Target;
use uni_core::{ops, store};

pub struct Sample {
    _temp: tempfile::TempDir,
    pub env: Env,
    pub other: store::Other,
    paths: Vec<PathBuf>,
    templates: Vec<String>,
}

fn ordinary(mut op: Value, large: bool) -> String {
    let old: Value = serde_json::from_str(include_str!("fixtures/manifest-0.1.1.json")).unwrap();
    let mut plan = old["plan"].clone();
    plan["appId"] = op["app"]["id"].clone();
    plan["installDir"] = json!(r"{ROOT}\Programs\History fixture");
    plan["schema"] = op["schema"].clone();
    let candidate = plan["candidates"][0].clone();
    let item = op["items"][0].clone();
    let mut objects = Vec::new();
    let mut rows = Vec::new();
    // Keep the 0.18 workload sizes near 70 and 673 KB without padding the JSON.
    let (candidates, removed) = if large { (722, 300) } else { (87, 3) };
    for i in 0..candidates {
        let mut c = candidate.clone();
        let path = format!(r"{{ROOT}}\Programs\History fixture\settings\file-{i:04}.ini");
        c["target"]["path"] = json!(path);
        c["id"] = json!(format!("path:{}", path.to_lowercase()));
        c["ident"]["id"]["index"] = json!(1000 + i);
        if i < removed {
            c["selected"] = json!(true);
            let mut action = item.clone();
            action["candidateId"] = c["id"].clone();
            action["target"] = c["target"].clone();
            action["quarantine"] = json!(format!("q/{i}"));
            objects.push(action);
        }
        rows.push(c);
    }
    plan["candidates"] = Value::Array(rows);
    op["plan"] = plan;
    op["items"] = Value::Array(objects);
    serde_json::to_string_pretty(&op).unwrap()
}

// Keep missing coverage distinct from two individually broken rows.
fn edge(samples: &Value, env: &Env) -> Vec<String> {
    use windows::Win32::Storage::FileSystem::GetLogicalDrives;
    // SAFETY: this reads the mask and takes no pointers.
    let mask = unsafe { GetLogicalDrives() };
    assert_ne!(mask, 0);
    let unused = (b'D'..=b'Z')
        .rev()
        .find(|c| mask & (1 << (c - b'A')) == 0)
        .unwrap();
    let file = samples["operation"].clone();
    let mut d2 = file.clone();
    d2["items"][0] = samples["d2"].clone();
    let mut volume = file.clone();
    volume["schema"] = json!(5);
    volume["volumePolicy"] = json!(true);
    let mut slot = samples["secondary"].clone();
    slot["target"]["path"] = json!(format!(r"{}:\Compat\offline.bin", char::from(unused)));
    let target: Target = serde_json::from_value(slot["target"].clone()).unwrap();
    slot["candidateId"] = json!(ops::target_key(&target));
    fs::create_dir_all(&env.data_dir).unwrap();
    slot["volumeBackup"]["store"] = json!(uni_core::paths::file_id(&env.data_dir).unwrap());
    volume["items"][0] = slot;
    let mut future = file.clone();
    future["schema"] = json!(99);
    let mut out = vec!["{".into()];
    for op in [future, d2, volume, file] {
        out.push(serde_json::to_string_pretty(&op).unwrap());
    }
    out
}

impl Sample {
    pub fn new(case: &str, small: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let env = Env::sandbox(temp.path(), "history_cost");
        assert!(env.sandbox);
        let mut other = store::other_reader(&env);
        let inputs: Value =
            serde_json::from_str(include_str!("fixtures/history_compat.json")).unwrap();
        let (full, smoke) = match case {
            "100" | "large" => (100, 4),
            "1000" => (1000, 66),
            "edge" => (5, 5),
            _ => panic!("unknown case"),
        };
        let count = if small { smoke } else { full };
        let templates = if case == "edge" {
            other.env = None;
            edge(&inputs, &env)
        } else {
            vec![ordinary(inputs["operation"].clone(), case == "large")]
        };
        let mut sample = Self {
            _temp: temp,
            env,
            other,
            paths: vec![],
            templates,
        };
        for n in 1..=count {
            let store = if case != "edge" && n % 2 == 0 {
                sample.other.env.as_ref().unwrap()
            } else {
                &sample.env
            };
            assert!(store.sandbox);
            let dir = store.data_dir.join("operations").join(format!("op-{n}"));
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join("manifest.json");
            fs::write(&path, sample.record(n)).unwrap();
            sample.paths.push(path);
        }
        sample
    }

    fn record(&self, n: usize) -> String {
        self.templates[(n - 1) % self.templates.len()]
            .replacen("\"op-150\"", &format!("\"op-{n}\""), 1)
            .replacen("\"createdMs\": 150", &format!("\"createdMs\": {n}"), 1)
    }

    pub fn unchanged(&self) {
        for (i, path) in self.paths.iter().enumerate() {
            assert!(
                fs::read(path).unwrap() == self.record(i + 1).as_bytes(),
                "changed manifest {}",
                i + 1
            );
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        }
        let count: usize = std::iter::once(&self.env)
            .chain(&self.other.env)
            .map(|s| fs::read_dir(s.data_dir.join("operations")).unwrap().count())
            .sum();
        assert_eq!(count, self.paths.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use uni_core::model::{HistoryEntry, Operation};

    fn time<T>(ms: &mut f64, run: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let value = run();
        *ms += start.elapsed().as_secs_f64() * 1000.0;
        value
    }

    fn peak_mib() -> f64 {
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of_val(&counters) as u32;
        // SAFETY: current process pseudo-handle and one writable structure of the specified size.
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }.unwrap();
        counters.PeakWorkingSetSize as f64 / 1048576.0
    }

    // Serial diagnostic phases on known-good files. The real parallel reader stays uninstrumented.
    fn stages(sample: &Sample, ms: &mut [f64; 6]) {
        let mut rows = Vec::new();
        for path in &sample.paths {
            let text = time(&mut ms[0], || fs::read_to_string(path).unwrap());
            let op: Operation = time(&mut ms[1], || serde_json::from_str(&text).unwrap());
            rows.push(time(&mut ms[2], || ops::summary(&op)));
        }
        time(&mut ms[3], || {
            rows.sort_by_key(|r| std::cmp::Reverse(r.created_ms))
        });
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.id, format!("op-{}", rows.len() - i));
        }
    }

    fn read(sample: &Sample, ms: &mut [f64; 6]) -> Vec<u8> {
        let rows = time(&mut ms[4], || {
            ops::combined_history(&sample.env, &sample.other).unwrap()
        });
        let reply = time(&mut ms[5], || serde_json::to_vec(&rows).unwrap());
        if sample.other.env.is_none() {
            let [
                HistoryEntry::Unavailable {
                    protected: true, ..
                },
                HistoryEntry::Ok { op: primary },
                HistoryEntry::Ok { op: offline },
                HistoryEntry::Ok { op: gone },
                HistoryEntry::Broken {
                    id: newer, error, ..
                },
                HistoryEntry::Broken { id: bad, .. },
            ] = &rows[..]
            else {
                panic!("lost coverage or error row")
            };
            assert_eq!(
                (
                    primary.id.as_str(),
                    offline.id.as_str(),
                    gone.id.as_str(),
                    newer.as_str(),
                    bad.as_str()
                ),
                ("op-5", "op-4", "op-3", "op-2", "op-1")
            );
            assert!(error.contains("newer version"));
            assert!(primary.has_backup && offline.has_backup && !gone.has_backup);
            assert_eq!(offline.backup_bytes, 8);
            assert_eq!(gone.recovery.as_ref().unwrap().permanent, 1);
        } else {
            assert_eq!(rows.len(), sample.paths.len());
            for (i, row) in rows.iter().enumerate() {
                let HistoryEntry::Ok { op } = row else {
                    panic!("unexpected row {i}: {row:?}")
                };
                let n = rows.len() - i;
                assert_eq!(op.id, format!("op-{n}"));
                assert_eq!(op.protected, n.is_multiple_of(2));
            }
        }
        reply
    }

    // Measure the headroom before merging stores. Do not change routing or relax the per-store decoder limit.
    fn store_overlap(small: bool) {
        for case in ["100", "1000", "large"] {
            let sample = Sample::new(case, small);
            let user = || ops::history(&sample.env).unwrap();
            let protected = || ops::history(sample.other.env.as_ref().unwrap()).unwrap();
            let pair = |overlap| {
                if overlap {
                    std::thread::scope(|s| {
                        let task = s.spawn(protected);
                        (user(), task.join().unwrap())
                    })
                } else {
                    (user(), protected())
                }
            };
            let expected = serde_json::to_vec(&pair(false)).unwrap();
            let mut timings = [Vec::new(), Vec::new()];
            for i in 0..if small { 2 } else { 10 } {
                for overlap in [i % 2 == 0, i % 2 != 0] {
                    let mut ms = 0.0;
                    let rows = time(&mut ms, || pair(overlap));
                    assert!(
                        serde_json::to_vec(&rows).unwrap() == expected,
                        "different store rows"
                    );
                    timings[usize::from(overlap)].push(ms);
                }
            }
            sample.unchanged();
            for (mode, values) in ["serial-stores", "concurrent-stores"]
                .into_iter()
                .zip(timings)
            {
                report(case, mode, values);
            }
        }
    }

    fn report(case: &str, label: &str, mut times: Vec<f64>) {
        times.sort_by(f64::total_cmp);
        let at = |pct: usize| times[(times.len() * pct).div_ceil(100) - 1];
        println!(
            "{case} {label} n={} median_ms={:.3} p90_ms={:.3} max_ms={:.3}",
            times.len(),
            at(50),
            at(90),
            at(100)
        );
    }

    #[test]
    fn history_cost() {
        let small = cfg!(debug_assertions);
        for case in ["100", "1000", "large", "edge"] {
            let sample = Sample::new(case, small);
            let mut first = [0.0; 6];
            let expected = read(&sample, &mut first);
            println!(
                "case={case} files={} first_core_ms={:.3} example_bytes={} reply_bytes={}",
                sample.paths.len(),
                first[4],
                sample.record(1).len(),
                expected.len()
            );
            let mut pairs = Vec::new();
            for run in 0..if small { 2 } else { 10 } {
                let mut ms = [0.0; 6];
                if case != "edge" && run % 2 == 0 {
                    stages(&sample, &mut ms);
                }
                assert!(read(&sample, &mut ms) == expected, "response changed");
                if case != "edge" && run % 2 == 1 {
                    stages(&sample, &mut ms);
                }
                pairs.push(ms);
            }
            sample.unchanged();
            for (i, label) in ["read", "decode", "summary", "sort", "core", "encode"]
                .iter()
                .enumerate()
            {
                if case == "edge" && i < 4 {
                    continue;
                }
                report(case, label, pairs.iter().map(|p| p[i]).collect());
            }
            println!("{case} cumulative_peak_mib={:.1}", peak_mib());
        }
        // Run after the production series so its timings and memory peak exclude the experiment.
        store_overlap(small);
        println!("including_overlap_peak_mib={:.1}", peak_mib());
    }
}
