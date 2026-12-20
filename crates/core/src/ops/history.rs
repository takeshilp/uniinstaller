//! Full manifest reads for History. The treatment of broken records is the same at every worker count.
use super::*;

type Entry = std::io::Result<String>;
type Row = (u64, HistoryEntry);

fn entry_id(entry: std::io::Result<fs::DirEntry>) -> Entry {
    entry.map(|e| e.file_name().to_string_lossy().into_owned())
}

// Read the timestamp and contents from the same open file, including across an atomic replacement.
// Bound the simultaneous cost of large plans without skipping a single field of the normal decoder.
fn read_row(env: &Env, id: &str, stop: &AtomicBool, large: &Mutex<()>) -> Result<Row> {
    let file = fs::File::open(manifest_path(env, id))?;
    let metadata = file.metadata().ok();
    let _guard = if metadata.as_ref().is_none_or(|m| m.len() > 128 * 1024) {
        Some(large.lock().unwrap_or_else(PoisonError::into_inner))
    } else { None };
    crate::read_checkpoint(stop)?;
    let op = parse_manifest(id, &std::io::read_to_string(file)?)?;
    let mut row = summary(&op);
    row.retention_from_ms = metadata.as_ref().and_then(modified_ms).and_then(|w| retention_from(&op, w));
    Ok((op.created_ms, HistoryEntry::Ok { op: row }))
}

fn decode(env: &Env, entries: &[Entry], stop: &AtomicBool, large: &Mutex<()>) -> Result<Vec<Row>> {
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        crate::read_checkpoint(stop)?;
        let id = match entry {
            Ok(id) => id,
            Err(e) => {
                out.push((u64::MAX, HistoryEntry::Unavailable { protected: env.protected, error: e.to_string() }));
                continue;
            }
        };
        // a folder that cannot be looked at is still listed (as a broken row), never hidden
        if valid_op_id(id).is_err() || paths::look(&op_dir(env, id)) == paths::Look::File {
            continue;
        }
        let row = read_row(env, id, stop, large);
        crate::read_checkpoint(stop)?;
        out.push(row.unwrap_or_else(|err| {
            let num = id[3..].parse().unwrap_or(0);
            (num, HistoryEntry::Broken { id: id.clone(), path: manifest_path(env, id), error: err.0, protected: env.protected })
        }));
    }
    Ok(out)
}

fn read_rows(env: &Env, entries: &[Entry], stop: &AtomicBool, workers: usize) -> Result<Vec<Row>> {
    let large = &Mutex::new(());
    if workers < 2 || entries.len() < 32 {
        return decode(env, entries, stop, large);
    }
    // Assemble in enumeration order so equal timestamps retain their order after the stable sort.
    std::thread::scope(|scope| {
        let mut chunks = entries.chunks(entries.len().div_ceil(workers));
        let first = chunks.next().unwrap();
        let jobs: Vec<_> = chunks.map(|chunk| {
            let job = std::thread::Builder::new().spawn_scoped(scope, move || decode(env, chunk, stop, large));
            (chunk, job)
        }).collect();
        let mut out = decode(env, first, stop, large)?;
        for (chunk, job) in jobs {
            out.extend(match job {
                Ok(worker) => worker.join().unwrap_or_else(|p| std::panic::resume_unwind(p))?,
                Err(_) => decode(env, chunk, stop, large)?,
            });
        }
        Ok(out)
    })
}

fn worker_limit() -> usize {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask};
    // Windows can report the whole machine for a restricted process.
    let available = std::thread::available_parallelism().map_or(1, usize::from).min(4);
    let (mut mask, mut system) = (0, 0);
    // SAFETY: pseudo-handle for this process and two live, distinct output pointers. No handle is acquired.
    if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) }.is_ok() && mask != 0 {
        available.min(mask.count_ones() as usize)
    } else {
        available
    }
}

pub(super) fn history_while_current(env: &Env, stop: &AtomicBool) -> Result<Vec<HistoryEntry>> {
    crate::read_checkpoint(stop)?;
    // no `ops` folder yet: no operations, but upgrade records may exist
    // an unreadable folder is an error, not an empty history
    let entries = match fs::read_dir(ops_dir(env)) {
        Ok(rd) => {
            let mut entries = Vec::new();
            for entry in rd {
                crate::read_checkpoint(stop)?;
                entries.push(entry_id(entry));
            }
            entries
        }
        // The general scan helper also treats an invalid directory as absent. Here it is a visible store failure.
        Err(e) if matches!(e.raw_os_error(), Some(2 | 3)) && paths::look_link(&env.data_dir) != paths::Look::File => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    crate::read_checkpoint(stop)?;
    let mut out = read_rows(env, &entries, stop, worker_limit())?;
    crate::read_checkpoint(stop)?;
    // winget upgrade records (docs/package-managers.md) live in the user store only
    if !env.protected {
        out.extend(crate::manager::winget::upgrades(env).into_iter().map(|u| (u.started_ms, HistoryEntry::Upgrade { up: u })));
    }
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    Ok(out.into_iter().map(|x| x.1).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    fn store(count: usize) -> (tempfile::TempDir, Env, Vec<Entry>) {
        let root = tempfile::tempdir().unwrap();
        let env = Env::sandbox(root.path(), "history-rows");
        // Every readable operation has the same timestamp, so a change in completion order must be invisible.
        let fixture = include_str!("../../tests/fixtures/manifest-0.1.1.json");
        for i in 1..=count {
            let id = format!("op-{i}");
            fs::create_dir_all(op_dir(&env, &id)).unwrap();
            let text = if i % 23 == 0 { "{".into() } else { fixture.replacen("\"op-1\"", &format!("\"{id}\""), 1) };
            fs::write(manifest_path(&env, &id), text).unwrap();
        }
        let entries = fs::read_dir(ops_dir(&env)).unwrap().map(entry_id).collect();
        (root, env, entries)
    }

    #[test]
    fn history_uses_the_same_legacy_reader_errors_and_retention_clock_as_a_full_open() {
        let (_dir, env, _) = store(6);
        let path = |id| manifest_path(&env, id);
        let mut large = fs::read(path("op-2")).unwrap();
        large.resize(150 * 1024, b' ');
        fs::write(path("op-2"), large).unwrap();
        fs::copy(path("op-1"), path("op-3")).unwrap();
        let mut future = load(&env, "op-4").unwrap();
        future.schema = PROVISION_SCHEMA + 1;
        fs::write(path("op-4"), serde_json::to_vec(&future).unwrap()).unwrap();
        fs::write(path("op-5"), [0xff]).unwrap();
        fs::write(path("op-6"), b"{").unwrap();
        let rows = history(&env).unwrap();
        assert_eq!(rows.len(), 6);
        let mut valid = 0;
        for row in rows {
            match row {
                HistoryEntry::Ok { op } => {
                    let loaded = load(&env, &op.id).unwrap();
                    let mut expected = summary(&loaded);
                    expected.retention_from_ms = manifest_written_ms(&env, &op.id).and_then(|ms| retention_from(&loaded, ms));
                    assert_eq!(serde_json::to_value(op).unwrap(), serde_json::to_value(expected).unwrap());
                    valid += 1;
                }
                HistoryEntry::Broken { id, error, .. } => assert_eq!(load(&env, &id).unwrap_err().0, error),
                _ => panic!("unexpected history row"),
            }
        }
        assert_eq!(valid, 2);
    }

    #[test]
    fn workers_keep_ties_and_errors_and_never_publish_a_cancelled_history() {
        let (_dir, env, mut entries) = store(67);
        entries.insert(21, Err(std::io::Error::from_raw_os_error(5)));
        let stop = AtomicBool::new(false);
        let rows = read_rows(&env, &entries, &stop, 1).unwrap();
        assert_eq!(rows.len(), 68);
        assert!(matches!(rows[21].1, HistoryEntry::Unavailable { .. }));
        assert_eq!(rows.iter().filter(|(_, row)| matches!(row, HistoryEntry::Broken { .. })).count(), 2);
        let reference = serde_json::to_vec(&rows).unwrap();
        for n in [2, 4, 8] {
            let result = read_rows(&env, &entries, &stop, n).unwrap();
            assert!(reference == serde_json::to_vec(&result).unwrap(), "changed results with {n} workers");
        }
        stop.store(true, Ordering::Relaxed);
        assert!(read_rows(&env, &entries, &stop, 4).is_err());
        assert!(history_while_current(&env, &stop).is_err());
    }

    #[test]
    #[ignore = "timing of one and multiple readers on exactly the same synthetic legacy store"]
    fn history_worker_timing() {
        println!("worker limit={}", worker_limit());
        let (_dir, env, entries) = store(1000);
        let stop = AtomicBool::new(false);
        let reference = serde_json::to_vec(&read_rows(&env, &entries, &stop, 1).unwrap()).unwrap();
        let mut times = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for i in 0..11 {
            for j in 0..4 {
                let idx = if i % 2 == 0 { j } else { 3 - j };
                let start = Instant::now();
                let result = read_rows(&env, &entries, &stop, 1 << idx).unwrap();
                let ms = start.elapsed().as_secs_f64() * 1e3;
                assert!(reference == serde_json::to_vec(&result).unwrap());
                if i > 0 { times[idx].push(ms); }
            }
        }
        for (i, mut v) in times.into_iter().enumerate() {
            v.sort_by(f64::total_cmp);
            println!("history workers={} median_ms={:.2} p90_ms={:.2} max_ms={:.2}", 1 << i, v[4], v[8], v[9]);
        }
    }
}
