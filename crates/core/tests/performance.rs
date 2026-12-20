//! Local measurements on disposable sandbox fixtures. Run one at a time in release mode.
mod common;

use common::Fixture;
use std::fs;
use std::io::Write;
use std::time::{Duration, Instant};
use uni_core::model::{HistoryEntry, ItemRecord, ItemStatus, OpStatus, Operation, Target};
use uni_core::native::RunOptions;
use uni_core::store::Other;
use uni_core::{ops, sandbox};

fn notes(f: &Fixture, extra: usize) -> Operation {
    let dir = sandbox::desktop(&f.env);
    for i in 0..extra {
        fs::copy(dir.join("Sandbox Notes.lnk"), dir.join(format!("Note-{i}.lnk"))).unwrap();
    }
    let op = ops::begin(&f.env, "HKCU64:SandboxNotes", false).unwrap();
    let opts = RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() };
    let run = ops::run_native(&f.env, &op.id, &opts).unwrap();
    assert!(run.native.as_ref().unwrap().launch_error.is_none());
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    let plan = op.plan.as_ref().unwrap();
    let ids: Vec<_> = plan.candidates.iter().filter(|c| match &c.target {
        Target::Path { path, .. } if path.parent() == Some(&dir) => {
            (extra == 0) == path.ends_with("Sandbox Notes.lnk")
        }
        _ => false,
    }).map(|c| c.id.clone()).collect();
    assert_eq!(ids.len(), extra.max(1));
    let start = Instant::now();
    let done = ops::apply_seen(&f.env, &op.id, plan.created_ms, &ids).unwrap();
    println!("apply items={} elapsed_ms={:.2}", ids.len(), start.elapsed().as_secs_f64() * 1e3);
    assert_eq!(done.items.len(), ids.len());
    assert!(done.items.iter().all(|i| i.status == ItemStatus::Removed && i.quarantine.is_some()));
    done
}

fn stats(label: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    let at = |pct: usize| values[(values.len() * pct).div_ceil(100) - 1];
    println!("{label} n={} median_ms={:.2} p90_ms={:.2} max_ms={:.2}", values.len(), at(50), at(90), at(100));
}

fn history_sample(mut record: Operation, count: usize) {
    // Separate stores, including one unreadable manifest in each. Only write the two synthetic histories here.
    let own = Fixture::new();
    let mut other = Fixture::new();
    other.env.protected = true;
    let mut bytes = 0;
    for i in 0..count {
        let env = if i.is_multiple_of(2) { &own.env } else { &other.env };
        record.id = format!("op-{}", i + 1);
        record.created_ms = (i + 1) as u64;
        let dir = env.data_dir.join("operations").join(&record.id);
        fs::create_dir_all(&dir).unwrap();
        let data = if i < 2 { b"{".to_vec() } else { serde_json::to_vec_pretty(&record).unwrap() };
        bytes += data.len();
        fs::write(dir.join("manifest.json"), data).unwrap();
    }
    let other = Other { env: Some(other.env.clone()), protected: true };
    let mut samples = Vec::new();
    let mut reference = None;
    for i in 0..11 {
        let start = Instant::now();
        let rows = ops::combined_history(&own.env, &other).unwrap();
        let ms = start.elapsed().as_secs_f64() * 1e3;
        assert_eq!(rows.len(), count);
        for (j, row) in rows.iter().enumerate() {
            let num = count - j;
            let (id, protected) = match row {
                HistoryEntry::Ok { op } if num > 2 => (&op.id, op.protected),
                HistoryEntry::Broken { id, protected, .. } if num <= 2 => (id, *protected),
                _ => panic!("missing, hidden or misordered record {num}"),
            };
            assert_eq!(id, &format!("op-{num}"));
            assert_eq!(protected, num.is_multiple_of(2));
        }
        let json = serde_json::to_vec(&rows).unwrap();
        if let Some(first) = &reference {
            assert!(first == &json, "history changed during measurement");
        } else {
            println!("history rows={count} manifest_bytes={bytes} reply_bytes={} first_ms={ms:.2}", json.len());
            reference = Some(json);
        }
        if i > 0 { samples.push(ms); }
    }
    stats("history", &mut samples);
}

#[test]
#[ignore = "local timing of two seeded stores including broken records"]
fn history_scale() {
    println!("available_parallelism={}", std::thread::available_parallelism().unwrap());
    let f = Fixture::new();
    let record = notes(&f, 0);
    history_sample(record.clone(), 100);
    history_sample(record, 1000);
    let f = Fixture::new();
    history_sample(notes(&f, 300), 100);
}

// Fixture-only comparison. Replay the success path: the next durable intent also settles the previous item.
// There is deliberately no reader or writer for these events in the installed application.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Change {
    id: String,
    plan_ms: u64,
    seq: usize,
    settled: Option<ItemRecord>,
    intent: Option<ItemRecord>,
}

fn append(op: &mut Operation, event: &Change) -> bool {
    let Some(plan) = op.plan.as_ref() else { return false };
    if op.id != event.id || plan.created_ms != event.plan_ms || op.items.len() != event.seq {
        return false;
    }
    match (op.items.last_mut(), &event.settled) {
        (None, None) => (),
        (Some(pending), Some(done)) if pending.status == ItemStatus::InProgress && done.status == ItemStatus::Removed
            && pending.candidate_id == done.candidate_id && pending.target == done.target => *pending = done.clone(),
        _ => return false,
    }
    if let Some(item) = &event.intent {
        if item.status != ItemStatus::InProgress
            || !plan.candidates.iter().any(|c| c.id == item.candidate_id && c.target == item.target)
            || op.items.iter().any(|i| i.candidate_id == item.candidate_id) {
            return false;
        }
        op.items.push(item.clone());
    }
    true
}

fn replay(mut base: Operation, data: &[u8]) -> Option<(Operation, usize)> {
    let mut consumed = 0;
    for line in data.split_inclusive(|&b| b == b'\n') {
        if !line.ends_with(b"\n") { break; }
        let change = serde_json::from_slice(line).ok()?;
        if !append(&mut base, &change) { return None; }
        consumed += line.len();
    }
    Some((base, consumed))
}

fn full_snapshots(mut record: Operation, events: &[Change], compact: bool) {
    let f = Fixture::new();
    let dir = f.env.data_dir.join("operations").join(&record.id);
    let path = dir.join("manifest.json");
    let mut samples = Vec::new();
    let mut bytes = 0;
    for event in events {
        assert!(append(&mut record, event));
        let start = Instant::now();
        if compact {
            fs::create_dir_all(&dir).unwrap();
            let tmp = dir.join("manifest.json.tmp");
            let mut file = fs::File::create(&tmp).unwrap();
            file.write_all(&serde_json::to_vec(&record).unwrap()).unwrap();
            file.sync_all().unwrap();
            drop(file);
            fs::rename(tmp, &path).unwrap();
        } else {
            ops::save(&f.env, &record).unwrap();
        }
        samples.push(start.elapsed().as_secs_f64() * 1e3);
        bytes += fs::metadata(&path).unwrap().len();
    }
    let reloaded = ops::load(&f.env, &record.id).unwrap();
    assert_eq!(serde_json::to_vec(&record).unwrap(), serde_json::to_vec(&reloaded).unwrap());
    println!("journal compact={compact} bytes={bytes} final_bytes={} sum_ms={:.2}", fs::metadata(&path).unwrap().len(), samples.iter().sum::<f64>());
    stats("save", &mut samples);
}

fn event_log(base: &Operation, events: &[Change], items: &[ItemRecord]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events");
    let manifest = dir.path().join("base");
    let start = Instant::now();
    let mut original = fs::File::create_new(&manifest).unwrap();
    original.write_all(&serde_json::to_vec(base).unwrap()).unwrap();
    original.sync_all().unwrap();
    drop(original);
    let mut file = fs::File::create_new(&path).unwrap();
    let mut samples = Vec::new();
    for change in events {
        let start = Instant::now();
        let mut line = serde_json::to_vec(change).unwrap();
        line.push(b'\n');
        file.write_all(&line).unwrap();
        file.sync_all().unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    drop(file);
    let elapsed = start.elapsed().as_secs_f64() * 1e3;
    let data = fs::read(&path).unwrap();
    let seed = fs::read(&manifest).unwrap();
    println!("events bytes={} total_ms={elapsed:.2}", data.len() + seed.len());
    stats("append", &mut samples);
    let base: Operation = serde_json::from_slice(&seed).unwrap();
    let (result, pos) = replay(base.clone(), &data).unwrap();
    assert_eq!(pos, data.len());
    assert_eq!(result.items, items);
    // A torn final frame must retain the last durable intent. A bad complete frame must fail closed.
    let (prefix, pos) = replay(base.clone(), &data[..data.len() - 3]).unwrap();
    assert!(pos < data.len() - 3);
    assert_eq!(prefix.items.last().unwrap().status, ItemStatus::InProgress);
    assert_eq!(&prefix.items[..items.len() - 1], &items[..items.len() - 1]);
    let mut tail = data[..pos].to_vec();
    tail.extend_from_slice(b"{\n");
    assert!(replay(base.clone(), &tail).is_none());
    for bad in [
        Change { id: "op-0".into(), ..events[0].clone() },
        Change { plan_ms: 0, ..events[0].clone() },
        events[1].clone(),
    ] {
        let mut line = serde_json::to_vec(&bad).unwrap();
        line.push(b'\n');
        assert!(replay(base.clone(), &line).is_none());
    }
}

#[test]
#[ignore = "timing of an isolated apply, repeated full saves and experimental fixture-only events"]
fn journal_scale() {
    let f = Fixture::new();
    let mut record = notes(&f, 300);
    let items = std::mem::take(&mut record.items);
    record.status = OpStatus::AwaitingReview;
    record.verify = None;
    record.empty_dirs_removed.clear();
    let events: Vec<_> = (0..=items.len()).map(|seq| Change {
        id: record.id.clone(),
        plan_ms: record.plan.as_ref().unwrap().created_ms,
        seq,
        settled: seq.checked_sub(1).map(|i| items[i].clone()),
        intent: items.get(seq).map(|i| ItemRecord { status: ItemStatus::InProgress, ..i.clone() }),
    }).collect();
    full_snapshots(record.clone(), &events, false);
    full_snapshots(record.clone(), &events, true);
    event_log(&record, &events, &items);
}
