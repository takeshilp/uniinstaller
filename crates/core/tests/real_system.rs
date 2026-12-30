#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Read-only checks against the real machine. Run with:
//! `cargo test -p uni-core --test real_system -- --ignored --nocapture`
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use uni_core::env::Env;
use uni_core::icon;
use uni_core::inventory::list_apps;
use uni_core::model::Tier;
use uni_core::ops;

#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_list_and_preview() {
    let env = Env::system().unwrap();
    let apps = list_apps(&env, false).unwrap();
    assert!(!apps.is_empty());
    let hidden = list_apps(&env, true).unwrap().len() - apps.len();
    println!("{} programs, {hidden} hidden", apps.len());
    for a in apps.iter().take(5) {
        let plan = ops::preview(&env, &a.id).unwrap();
        let selected = plan.candidates.iter().filter(|c| c.selected).count();
        selection::check(&plan).unwrap();
        println!("{}: {} candidates, {} selected", a.display_name, plan.candidates.len(), selected);
    }
}

/// Hash the exact bytes that the dump path would write. No file names or individual row
/// hashes go into the console log. BCrypt is the same provider as `trace::sha256_hex`.
fn preview_digest(bytes: &[u8]) -> String {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut hash = [0u8; 32];
    // SAFETY: both slices live through the synchronous call. The algorithm is a pseudo handle.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }.unwrap();
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_preview_rows(out: Option<&std::path::Path>, lines: &[String], errors: usize) {
    let text = lines.join("\n") + "\n";
    if let Some(path) = out {
        std::fs::write(path, text).unwrap();
    } else {
        assert!(!lines.is_empty(), "cannot compare an empty inventory");
        assert_eq!(errors, 0, "cannot compare a partial run");
        println!("{} bytes, SHA-256 {}", text.len(), preview_digest(text.as_bytes()));
    }
}

#[test]
fn preview_digest_matches_the_file_including_its_final_newline() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("dump.txt");
    let rows = ["abc".to_string()];
    write_preview_rows(None, &rows, 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    write_preview_rows(Some(&file), &rows, 0);
    let bytes = std::fs::read(file).unwrap();
    assert_eq!(&bytes, b"abc\n");
    assert_eq!(preview_digest(&bytes), "edeaaff3f1774ad2888673770c6d64097e391bc362d7d6fb34982ddf0efd18cb");
}

#[test]
#[should_panic(expected = "cannot compare a partial run")]
fn preview_digest_rejects_errors() {
    write_preview_rows(None, &["failure".into()], 1);
}

/// Read-only: writes the dry run of every listed program to the file named by `UNI_PREVIEW_DUMP`, one line per candidate (tier, score,
/// preselection, blocks) plus one for the install folder. Diff two dumps to see what a rule change does to real data:
/// `UNI_PREVIEW_HIDDEN=1` adds the hidden entries. Set `UNI_PREVIEW_DIGEST=1` instead of
/// `UNI_PREVIEW_DUMP` to compare SHA-256 and counts without writing a file. Digest mode also covers the
/// ordered evidence, targets and rights bits with a separate digest, keeping the historical byte stream intact.
/// `UNI_PREVIEW_DUMP=<file> cargo test -p uni-core --test real_system real_system_preview_dump -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_preview_dump() {
    let out = std::env::var_os("UNI_PREVIEW_DUMP").map(PathBuf::from);
    if let Some(digest) = std::env::var_os("UNI_PREVIEW_DIGEST") {
        assert!(digest == "1" && out.is_none(), "use UNI_PREVIEW_DIGEST=1 on its own, without UNI_PREVIEW_DUMP");
    } else if out.is_none() {
        println!("UNI_PREVIEW_DUMP and UNI_PREVIEW_DIGEST are not set: skipped");
        return;
    }
    // Test code only (docs/redirection-guard.md): `UNI_TEST_GUARD=audit` logs what RedirectionGuard would refuse (event 31), `enforce` turns it on. Run with
    // `--exact`, alone: the policy is irreversible for the process and inherited by its children.
    match std::env::var("UNI_TEST_GUARD").as_deref() {
        Ok("audit") => {
            let audit = 2u32;
            // SAFETY: a u32 policy buffer of the stated size, for this process.
            unsafe { windows::Win32::System::Threading::SetProcessMitigationPolicy(windows::Win32::System::Threading::ProcessRedirectionTrustPolicy, &audit as *const u32 as *const _, 4) }.unwrap();
        }
        Ok("enforce") => assert_eq!(uni_core::elevation::redirection_guard(), uni_core::elevation::Guard::On),
        _ => {}
    }
    let env = Env::system().unwrap();
    let t = std::time::Instant::now();
    // registry programs only: the dump must stay comparable across the package work (docs/store-apps.md); packages have `real_system_packages`
    let apps = uni_core::inventory::list_programs(&env, std::env::var_os("UNI_PREVIEW_HIDDEN").is_some()).unwrap();
    // `UNI_PREVIEW_REVIEW=1` adds, for every program with a launch, the plan of a review (`ops::review_probe`) as lines prefixed `R\t`; without it the output is
    // exactly what it was before the review dump existed (the prefix keeps the two apart in one file).
    let review = std::env::var_os("UNI_PREVIEW_REVIEW").is_some();
    let dump = || {
        let mut lines = Vec::new();
        let mut evidence = Vec::new();
        let mut errors = 0;
        for a in &apps {
            let mut runs = vec![("", ops::preview(&env, &a.id))];
            if review && ops::describe(&env, &a.id).is_ok_and(|d| d.launch.is_some()) {
                runs.push(("R\t", ops::review_probe(&env, &a.id)));
            }
            for (prefix, plan) in runs {
                let id = format!("{prefix}{}", a.id);
                match plan {
                    Err(e) => {
                        errors += 1;
                        lines.push(format!("{id}\tERROR\t{e}"));
                    }
                    Ok(p) => {
                        lines.push(format!("{id}\tDIR\t{:?}", p.install_dir_status));
                        for c in &p.candidates {
                            if out.is_none() {
                                // Keep this aggregate in memory only. Exclude timestamps, live file sizes and backup payloads.
                                serde_json::to_writer(&mut evidence, &(
                                    &id, &c.id, &c.group, &c.target, &c.evidence, &c.blocks,
                                    c.score, &c.tier, c.selected, &c.together, c.needs_rights, c.no_copy,
                                )).unwrap();
                                evidence.push(b'\n');
                            }
                            let mut b: Vec<String> = c.blocks.iter().map(|b| format!("{:?}: {}", b.code, b.detail)).collect();
                            b.sort();
                            lines.push(format!("{id}\t{}\t{:?}\t{}\t{}\t{}", c.id, c.tier, c.score, c.selected, b.join(" | ")));
                        }
                        // counts only, and only when other users' profiles were reported (docs/profiles.md): a single-user machine adds no line
                        if !p.other_users.is_empty() {
                            lines.push(format!("{id}\tOTHER\t{}\t{}", p.other_users.len(), p.other_users.iter().map(|u| u.found.len()).sum::<usize>()));
                        }
                        // counts only (docs/references.md): records, files not on disk, keys not checked, records and keys over the caps, a failed read
                        if let Some(r) = &p.references {
                            let missing = r.found.iter().filter(|x| x.missing).count();
                            lines.push(format!("{id}\tREFS\t{}\t{missing}\t{}\t{}\t{}\t{}", r.found.len(), r.unchecked.len(), r.dropped, r.dropped_keys, u8::from(r.error.is_some())));
                        }
                        // counts only, and only when non-empty: the report-only places (docs/launchers.md Saves, docs/lookalike-names.md); no candidate line changes
                        if !p.saves.is_empty() {
                            lines.push(format!("{id}\tSAVES\t{}", p.saves.len()));
                        }
                        if !p.lookalikes.is_empty() {
                            lines.push(format!("{id}\tLOOKALIKE\t{}", p.lookalikes.len()));
                        }
                    }
                }
            }
        }
        if out.is_none() && errors == 0 {
            println!("evidence {} bytes, SHA-256 {}", evidence.len(), preview_digest(&evidence));
        }
        (lines, errors)
    };
    let (lines, errors) = dump();
    write_preview_rows(out.as_deref(), &lines, errors);
    println!("{} programs, {} lines, {} ms", apps.len(), lines.len(), t.elapsed().as_millis());
    // `UNI_PREVIEW_OFFER=1`: a second pass with the look-alike offer on (`lookalike::measure_only`, read only), written beside the dump as `<file>.offer`
    // (docs/lookalike-names.md "Removal"). The first pass above is what the dump always was: with the switch off it is byte-identical to the build before.
    if std::env::var_os("UNI_PREVIEW_OFFER").is_some() {
        uni_core::lookalike::measure_only();
        let (lines, errors) = dump();
        let offer = out.as_ref().map(|path| path.with_extension("offer"));
        write_preview_rows(offer.as_deref(), &lines, errors);
        println!("offer pass: {} lines", lines.len());
    }
}

/// Read-only: times the dry run of every listed program (`UNI_PREVIEW_HIDDEN=1` adds the hidden entries) and the folder walk of every direct
/// child folder of the Program Files roots. Prints counts, milliseconds and one digest of every walk result (no names or paths): two builds that
/// walk alike print the same digest. Compare runs taken back to back with the same build profile:
/// `cargo test --release -p uni-core --test real_system real_system_preview_timing -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_preview_timing() {
    use std::hash::{DefaultHasher, Hasher};
    let env = Env::system().unwrap();
    let apps = list_apps(&env, std::env::var_os("UNI_PREVIEW_HIDDEN").is_some()).unwrap();
    assert!(!apps.is_empty());
    let (mut ms, mut errors) = (Vec::new(), 0);
    let t = Instant::now();
    for a in &apps {
        let one = Instant::now();
        errors += usize::from(ops::preview(&env, &a.id).is_err());
        ms.push(one.elapsed().as_millis());
    }
    let total = t.elapsed().as_millis();
    ms.sort_unstable();
    let at = |pct: usize| ms[(ms.len() - 1) * pct / 100];
    println!("previews: {} programs, {errors} errors, {total} ms in total, median {} ms, p90 {} ms, max {} ms", ms.len(), at(50), at(90), at(100));
    let (mut dirs, mut entries, mut digest) = (0, 0u64, DefaultHasher::new());
    let t = Instant::now();
    for root in &env.folders.program_files {
        for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
            if !e.file_type().is_ok_and(|k| k.is_dir()) {
                continue;
            }
            let w = uni_core::paths::walk(&e.path(), 200_000);
            dirs += 1;
            entries += w.as_ref().map_or(0, |w| w.files);
            digest.write(format!("{:?}", w.map_err(|e| e.to_string())).as_bytes());
        }
    }
    println!("walks: {dirs} folders, {entries} entries, {} ms, digest {:016x}", t.elapsed().as_millis(), digest.finish());
}

/// Read-only: times `ops::review_probe` (the scan a review runs, with the captures of `begin`) for every registry program that has a launch
/// (`UNI_PREVIEW_HIDDEN=1` adds the hidden entries), and for the Windows Installer subset (`Live::read` runs in every one of those). Prints counts and
/// milliseconds, no names. Compare runs taken back to back with the same build profile:
/// `cargo test --release -p uni-core --test real_system real_system_review_timing -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_review_timing() {
    let env = Env::system().unwrap();
    let apps = uni_core::inventory::list_programs(&env, std::env::var_os("UNI_PREVIEW_HIDDEN").is_some()).unwrap();
    let (mut all, mut msi, mut errors) = (Vec::new(), Vec::new(), 0);
    let t = Instant::now();
    for a in &apps {
        let Ok(d) = ops::describe(&env, &a.id) else { continue };
        let Some(l) = d.launch else { continue };
        let one = Instant::now();
        errors += usize::from(ops::review_probe(&env, &a.id).is_err());
        let ms = one.elapsed().as_millis();
        all.push(ms);
        if l.msi_product.is_some() {
            msi.push(ms);
        }
    }
    let total = t.elapsed().as_millis();
    let stats = |name: &str, mut v: Vec<u128>| {
        v.sort_unstable();
        let at = |pct: usize| v.get((v.len().max(1) - 1) * pct / 100).copied().unwrap_or(0);
        println!("{name}: {} programs, median {} ms, p90 {} ms, max {} ms", v.len(), at(50), at(90), at(100));
    };
    println!("reviews: {errors} errors, {total} ms in total");
    stats("reviews", all);
    stats("reviews of Windows Installer programs", msi);
}

/// Read-only: the scheduled-tasks reader with workers (`sysobj::tasks`) returns exactly what the one-connection walk returns (`sysobj::tasks_sequential`),
/// and times both (docs/research-results.md, section 12). A task may run between the two reads and change its last run time: on a difference both are read once more
/// and only a second difference fails.
/// `cargo test --release -p uni-core --test real_system real_system_tasks_parallel -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real task scheduler"]
fn real_system_tasks_parallel() {
    let env = Env::system().unwrap();
    let read = || {
        let t = Instant::now();
        let seq = uni_core::sysobj::tasks_sequential(&env).unwrap();
        let (a, b) = (t.elapsed().as_millis(), Instant::now());
        let par = uni_core::sysobj::tasks_counted(&env).unwrap();
        (seq, par, a, b.elapsed().as_millis())
    };
    let (mut seq, mut par, mut a, mut b) = read();
    println!("tasks: {} sequential in {a} ms (skipped {}), {} with workers in {b} ms (skipped {})", seq.0.len(), seq.1, par.0.len(), par.1);
    if seq != par {
        (seq, par, a, b) = read();
        println!("again: {} sequential in {a} ms, {} with workers in {b} ms", seq.0.len(), par.0.len());
    }
    assert!(!seq.0.is_empty());
    assert_eq!(seq, par, "the readers differ");
}

/// Read-only: `batch::prepare` of every listed row (the confirmation screen's read, repeated on every reorder) with its one program-list read, timed, and every
/// entry equal to what the per-id `ops::describe` makes of the same id (serde JSON). Prints counts and milliseconds, no names.
/// `cargo test --release -p uni-core --test real_system real_system_prepare -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry, file system and packages"]
fn real_system_prepare() {
    let env = Env::system().unwrap();
    let ids: Vec<String> = list_apps(&env, std::env::var_os("UNI_PREVIEW_HIDDEN").is_some()).unwrap().into_iter().map(|a| a.id).collect();
    assert!(!ids.is_empty());
    let t = Instant::now();
    let got = uni_core::batch::prepare(&env, &ids, false);
    let prepare_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let per_id: Vec<_> = ids.iter().map(|id| ops::describe(&env, id)).collect();
    println!("prepare of {} ids: {prepare_ms} ms; the same ids described one by one: {} ms", ids.len(), t.elapsed().as_millis());
    assert_eq!(got.len(), ids.len());
    let mut differ = 0;
    for (e, d) in got.iter().zip(&per_id) {
        let same = match d {
            Err(_) => e.app.is_none(),
            // an excluded entry carries no launch; the others carry the launch `describe` made
            Ok(d) => serde_json::to_value(&e.app).unwrap() == serde_json::to_value(&d.app).unwrap() && (e.excluded.is_some() || serde_json::to_value(&e.launch).unwrap() == serde_json::to_value(&d.launch).unwrap()),
        };
        differ += usize::from(!same);
    }
    assert_eq!(differ, 0, "entries that differ from the per-id describe");
}

/// Read-only: other users' profiles as the report sees them (docs/profiles.md). Prints counts only (no names, paths or SIDs): the elevation, the
/// `ProfileList` keys, user SIDs and `.bak` twins, the listed other profiles by folder and registry state, the findings, the own copies and the
/// milliseconds. Asserts that our own SID is not listed, every listed SID is a user SID, no candidate lies in a listed profile, and the
/// HKEY_USERS guard refuses a write-capable open of our own hive before Windows sees it.
/// `cargo test -p uni-core --test real_system real_system_profiles -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_profiles() {
    use std::collections::BTreeMap;
    use uni_core::model::Target;
    use uni_core::{elevation, paths, profiles, registry};
    use winreg::enums::{KEY_ALL_ACCESS, KEY_READ};
    let env = Env::system().unwrap();
    let list = registry::open(&env.profile_list, KEY_READ).unwrap();
    let keys: Vec<String> = list.enum_keys().flatten().collect();
    let users = keys.iter().filter(|k| profiles::is_user_sid(k) && !k.to_lowercase().ends_with(".bak")).count();
    let baks = keys.iter().filter(|k| k.to_lowercase().ends_with(".bak")).count();
    let own = elevation::user_sid().unwrap();
    let t = Instant::now();
    let apps = list_apps(&env, true).unwrap();
    let (mut listed, mut found, mut own_copies, mut sections) = (0, 0, 0, 0);
    let mut state: BTreeMap<String, usize> = BTreeMap::new();
    for a in &apps {
        let Ok(plan) = ops::preview(&env, &a.id) else { continue };
        if plan.other_users.is_empty() {
            continue;
        }
        sections += 1;
        for u in &plan.other_users {
            assert!(!u.sid.eq_ignore_ascii_case(&own), "our own profile is listed");
            assert!(profiles::is_user_sid(&u.sid), "a listed SID is not a user SID");
            if sections == 1 {
                *state.entry(format!("folders {:?} / registry {:?}", u.folders, u.registry)).or_default() += 1;
            }
            found += u.found.len();
            own_copies += usize::from(u.own_copy.is_some());
            listed += 1;
            for c in &plan.candidates {
                if let Target::Path { path, .. } = &c.target {
                    assert!(u.path.as_os_str().is_empty() || !paths::is_inside(path, &u.path), "a candidate lies in another profile");
                }
            }
        }
    }
    println!("elevated: {}", elevation::is_elevated());
    println!("ProfileList: {} keys, {users} user SIDs, {baks} .bak", keys.len());
    println!("{} programs scanned, {sections} with a section, {listed} profile entries, {found} findings, {own_copies} own copies, {} ms", apps.len(), t.elapsed().as_millis());
    println!("states in the first section: {state:?}");
    let own_hive = env.users.child(&own);
    assert!(registry::open(&own_hive, KEY_READ).is_ok(), "our own hive is loaded under HKEY_USERS");
    let denied = registry::open(&own_hive, KEY_ALL_ACCESS).unwrap_err();
    assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(denied.to_string(), registry::USERS_READ_ONLY);
}

mod common;
#[path = "real_system/reference_rows.rs"]
mod reference_rows;
#[path = "real_system/selection.rs"]
mod selection;

/// Read-only: references into program folders (docs/references.md). Counts only (no names, paths or keys): sections, records, programs, distinct
/// files and missing records per kind, keys not checked, dropped records and keys, failed reads, and the milliseconds of `references::find` per
/// confirmed folder. Checks containment, candidate shapes and their originating evidence, live eligibility and D1/D4 selection.
/// `cargo test --release -p uni-core --test real_system real_system_references -- --ignored --nocapture` (`UNI_PREVIEW_HIDDEN=1` adds hidden entries).
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_references() {
    use std::collections::{BTreeMap, HashSet};
    use uni_core::model::DirStatus;
    use uni_core::{paths, references};
    let env = Env::system().unwrap();
    let apps = list_apps(&env, std::env::var_os("UNI_PREVIEW_HIDDEN").is_some()).unwrap();
    let (mut types, mut extensions, mut mui) = (0, 0, 0);
    let (mut sections, mut unchecked, mut denied, mut failed, mut ms) = (0, 0, 0, 0, Vec::new());
    let (mut dropped, mut dropped_keys) = (0u32, 0u32);
    let (mut offered, mut blocked, mut shell_programs) = (0, 0, 0);
    let mut per: BTreeMap<String, (usize, usize, usize, HashSet<String>)> = BTreeMap::new();
    for a in &apps {
        let p = ops::preview(&env, &a.id).unwrap_or_else(|_| panic!("program preview failed during reference checks"));
        let checked = reference_rows::check(&env, a, &p).expect("invalid reference-root candidate");
        offered += checked.shells - checked.blocked_shells;
        blocked += checked.blocked_shells;
        shell_programs += usize::from(checked.shells > 0);
        types += checked.types;
        extensions += checked.extensions;
        mui += checked.mui;
        let Some(r) = &p.references else { continue };
        sections += 1;
        unchecked += r.unchecked.len();
        denied += r.unchecked.iter().filter(|u| u.denied).count();
        failed += usize::from(r.error.is_some());
        dropped += r.dropped;
        dropped_keys += r.dropped_keys;
        if let (DirStatus::Confirmed {}, Some(d)) = (&p.install_dir_status, &p.install_dir) {
            assert!(r.found.iter().all(|x| paths::same_or_inside(&x.path, d)), "a record outside the folder");
            let t = Instant::now();
            let _ = references::find(&env, d, true);
            ms.push(t.elapsed().as_millis());
        }
        let mut kinds = HashSet::new();
        for x in &r.found {
            let e = per.entry(format!("{:?}", x.kind)).or_default();
            e.0 += 1;
            e.2 += usize::from(x.missing);
            e.3.insert(paths::norm(&x.path));
            kinds.insert(format!("{:?}", x.kind));
        }
        for k in kinds {
            per.get_mut(&k).unwrap().1 += 1;
        }
    }
    ms.sort_unstable();
    println!("elevated: {}", uni_core::elevation::is_elevated());
    println!("{} programs, {sections} with a section, {unchecked} keys not checked ({denied} access denied), {dropped} records and {dropped_keys} keys dropped, {failed} failed reads", apps.len());
    for (k, (n, progs, missing, files)) in &per {
        println!("{k}: {n} records, {progs} programs, {} files, {missing} missing", files.len());
    }
    println!("handler shells: {offered} offered, {blocked} blocked, {shell_programs} programs");
    println!("other verified rows under Classes: {types} types, {extensions} extensions, {mui} MuiCache values");
    if !ms.is_empty() {
        println!("references::find per folder: median {} ms, max {} ms", ms[ms.len() / 2], ms[ms.len() - 1]);
    }
}

/// Read-only: two captures of the real machine (the second streamed through a `Differ`, as `trace::finish` does). Prints the
/// object counts, the milliseconds and the peak working-set growth that the budget in `docs/tracing.md` is measured by.
/// Run it alone: `cargo test -p uni-core --test real_system real_system_snapshot_cost -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_snapshot_cost() {
    use uni_core::trace::{self, Differ};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let working_set = || {
        let mut c = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        // SAFETY: the pseudo handle is always valid and `c` is sized by `cb`.
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb).unwrap() };
        (c.WorkingSetSize, c.PeakWorkingSetSize)
    };
    let env = Env::system().unwrap();
    let (base, _) = working_set();
    let before = trace::capture(&env).unwrap();
    let (held, peak1) = working_set();
    println!("before: {} objects ({} files and folders, {} registry), {} unreadable, {} ms", before.objects, before.paths.len(), before.reg.len(), before.unreadable.len(), before.ms);
    println!("before: working set +{} MB held, peak +{} MB", (held.saturating_sub(base)) >> 20, (peak1.saturating_sub(base)) >> 20);
    for u in before.unreadable.iter().take(10) {
        println!("  unreadable: {u}");
    }
    let objects = before.objects as usize;
    let mut d = Differ::new(before);
    let cap = trace::capture_with(&env, &mut |id, t, p, _| d.visit(id, t, p)).unwrap();
    let (_, peak2) = working_set();
    let roots: Vec<std::path::PathBuf> = env.folders.zone_roots().cloned().collect();
    let (changes, unreadable) = d.finish(&cap.unreadable, &roots);
    println!("after (streamed): {} objects, {} unreadable, {} ms", cap.objects, cap.unreadable.len(), cap.ms);
    println!("both captures: peak working set +{} MB over the start", (peak2.saturating_sub(base)) >> 20);
    println!("changes between the two captures: {} ({} noise), unreadable union {}", changes.len(), changes.iter().filter(|c| c.noise).count(), unreadable.len());
    for c in changes.iter().take(10) {
        println!("  {:?} {}", c.change, c.id);
    }
    assert!(objects < trace::MAX_OBJECTS);
}

/// Read-only: runs `force::check` (and, for an Ok result, the dry-run scan of the forced target) for each path in `UNI_FORCE_PATHS`
/// (`;`-separated, `%VAR%` expanded) and prints the verdicts. Version info is read as data.
/// A forced scan must be uncorroborated, must never produce Safe rows and must follow rule 47. `UNI_FORCE_PATHS=<paths> cargo test -p uni-core --test real_system real_system_force_probe -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_force_probe() {
    use std::collections::BTreeMap;
    use uni_core::model::{ForceCheck, Tier};
    let Some(list) = std::env::var_os("UNI_FORCE_PATHS") else {
        println!("UNI_FORCE_PATHS is not set: skipped");
        return;
    };
    let env = Env::system().unwrap();
    for raw in list.to_string_lossy().split(';').filter(|p| !p.trim().is_empty()) {
        let path = std::path::PathBuf::from(uni_core::registry::expand_env(raw.trim()));
        let t = std::time::Instant::now();
        let verdict = uni_core::force::check(&env, &path);
        let ms = t.elapsed().as_millis();
        match verdict {
            Err(e) => println!("{}\tERROR\t{e}\t{ms} ms", path.display()),
            Ok(ForceCheck::Refused { code, detail, .. }) => println!("{}\tREFUSED {code:?}\t{detail}\t{ms} ms", path.display()),
            Ok(ForceCheck::Listed { app, how }) => println!("{}\tLISTED {how:?}\t{} ({})\t{ms} ms", path.display(), app.display_name, app.id),
            Ok(ForceCheck::Ok { found }) => {
                let others = list_apps(&env, true).unwrap();
                let app = uni_core::force::app_for(&found.forced, &found.name, found.publisher.as_deref(), found.file_version.as_deref());
                let plan = uni_core::scan::scan(&env, &app, None, &others, true, None, Some(&found.forced), None).unwrap();
                assert!(!plan.corroborated, "a forced target cannot be corroborated");
                selection::check(&plan).unwrap();
                let mut tiers: BTreeMap<String, usize> = BTreeMap::new();
                let mut blocks: BTreeMap<String, usize> = BTreeMap::new();
                for c in &plan.candidates {
                    *tiers.entry(format!("{:?}", c.tier)).or_default() += 1;
                    for b in &c.blocks {
                        *blocks.entry(format!("{:?}", b.code)).or_default() += 1;
                    }
                    assert!(c.tier != Tier::Safe, "a forced candidate is Safe: {}", c.id);
                }
                println!(
                    "{}\tOK\tfolder={:?} name={:?} publisher={:?} version={:?} search_names={:?} uninstallers={} shortcuts={} other_volume={} outside_zones={} | dir={:?} candidates={} tiers={tiers:?} blocks={blocks:?} | {ms} ms",
                    path.display(),
                    found.forced.folder,
                    found.name,
                    found.publisher,
                    found.file_version,
                    found.forced.search_names,
                    found.uninstallers.len(),
                    found.shortcuts.len(),
                    found.other_volume,
                    found.outside_zones,
                    plan.install_dir_status,
                    plan.candidates.len(),
                );
            }
        }
    }
}

/// Read-only: what the Windows Installer manifest would add (docs/msi.md). For every listed program msiexec removes: `msi::capture`,
/// `msi::Live::read` and a dry-run scan with the manifest while the program is still installed (its own registrations then give
/// AppStillInstalled, which is ignored here: it stands for "after the uninstall"). The scan is compared with the same program's preview
/// (both after one untimed preview that warms the file cache). Counts and ms only, no names or paths.
/// `UNI_PREVIEW_HIDDEN=1` adds hidden entries:
/// `cargo test --release -p uni-core --test real_system real_system_msi_counts -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_msi_counts() {
    use std::collections::{BTreeMap, HashMap, HashSet};
    use uni_core::model::{BlockCode, EvidenceCode, PathKind, Target};
    use uni_core::{msi, paths, safety, scan};
    let env = Env::system().unwrap();
    let apps = list_apps(&env, std::env::var_os("UNI_PREVIEW_HIDDEN").is_some()).unwrap();
    let all = list_apps(&env, true).unwrap();
    let pf = &env.folders.program_files;
    let app_data = &env.folders.app_data; // Roaming, Local, LocalLow, ProgramData
    assert_eq!(app_data.len(), 4);
    let user_pf = pf.iter().find(|p| app_data.iter().any(|a| paths::is_inside(p, a)));
    let (mut msiexec, mut errors, mut with_paths, mut total, mut max_paths, mut folders, mut tilde, mut bytes) = (0, 0, 0, 0, 0, 0, 0, 0);
    let (mut capture_ms, mut live_ms, mut scan_ms, mut preview_ms) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // (scan, its Live::read, preview, candidates of the scan, of the preview) per program
    let mut pairs: Vec<(u128, u128, u128, usize, usize)> = Vec::new();
    let mut offered: BTreeMap<String, usize> = BTreeMap::new();
    let mut blocked: BTreeMap<String, usize> = BTreeMap::new();
    let mut zones: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut zone_children, mut publisher_named, mut holding, mut heuristic, mut heuristic_apps) = (0, 0, 0, 0, 0);
    for a in &apps {
        let Some(launch) = ops::describe(&env, &a.id).ok().and_then(|d| d.launch) else { continue };
        let Some(product) = launch.msi_product.clone() else { continue };
        msiexec += 1;
        let t = Instant::now();
        let Ok(m) = msi::capture(&env, &product) else {
            errors += 1;
            continue;
        };
        capture_ms.push(t.elapsed().as_millis());
        with_paths += usize::from(!m.paths.is_empty());
        total += m.paths.len();
        max_paths = max_paths.max(m.paths.len());
        folders += m.paths.iter().filter(|p| p.folder).count();
        tilde += m.paths.iter().filter(|p| p.path.to_string_lossy().contains('~')).count();
        bytes = bytes.max(serde_json::to_string_pretty(&m).unwrap().len());
        let t = Instant::now();
        let live = msi::Live::read(&env, &m);
        live_ms.push(t.elapsed().as_millis());
        assert!(live.is_ok(), "the registrations cannot be read");
        let others: Vec<_> = all.iter().filter(|o| o.id != a.id).cloned().collect();
        let _ = ops::preview(&env, &a.id);
        let t = Instant::now();
        let Ok(plan) = scan::scan(&env, a, Some(&launch), &others, true, None, None, Some(&m)) else {
            errors += 1;
            continue;
        };
        scan_ms.push(t.elapsed().as_millis());
        let t = Instant::now();
        if let Ok(preview) = ops::preview(&env, &a.id) {
            let ms = t.elapsed().as_millis();
            preview_ms.push(ms);
            pairs.push((*scan_ms.last().unwrap(), *live_ms.last().unwrap(), ms, plan.candidates.len(), preview.candidates.len()));
        }
        let mut found: Vec<PathBuf> = Vec::new(); // path candidates without Windows Installer evidence
        let mut ruled = 0;
        selection::check(&plan).unwrap();
        for c in &plan.candidates {
            let has_msi = c.evidence.iter().any(|e| e.code == EvidenceCode::MsiComponent);
            let rest: Vec<_> = c.blocks.iter().filter(|b| b.code != BlockCode::AppStillInstalled).collect();
            if !has_msi {
                if let Target::Path { path, .. } = &c.target {
                    found.push(path.clone());
                }
                ruled += usize::from(rest.iter().any(|b| b.detail.contains("Windows Installer") || b.detail.contains("SharedDLLs")));
                continue;
            }
            assert!(c.tier != Tier::Safe, "Windows Installer evidence made a candidate Safe");
            if c.evidence.iter().any(|e| e.points > 0 && e.code != EvidenceCode::MsiComponent) {
                continue;
            }
            let Target::Path { path, kind } = &c.target else { continue };
            if let Some(b) = rest.first() {
                *blocked.entry(format!("{:?}", b.code)).or_default() += 1;
                continue;
            }
            let dir = *kind == PathKind::Dir;
            *offered.entry(format!("{:?} {}", safety::tier(c.score, false), if dir { "folder" } else { "file or link" })).or_default() += 1;
            if dir {
                let zone = if user_pf.is_some_and(|u| paths::is_inside(path, u)) {
                    "UserProgramFiles"
                } else if pf.iter().any(|z| paths::is_inside(path, z)) {
                    "Program Files"
                } else if paths::is_inside(path, &app_data[3]) {
                    "ProgramData"
                } else {
                    "user AppData"
                };
                *zones.entry(zone).or_default() += 1;
                zone_children += usize::from(path.parent().is_some_and(|d| pf.iter().chain(app_data).any(|z| paths::norm(z) == paths::norm(d))));
            }
        }
        heuristic += ruled;
        heuristic_apps += usize::from(ruled > 0);
        // Existing component folders inside a zone that section J skips by its two folder rules.
        let pubs: Vec<String> = a.publisher.as_deref().map(scan::publisher_variants).unwrap_or_default().iter().map(|p| p.to_lowercase()).collect();
        let mut dirs: HashMap<String, PathBuf> = HashMap::new();
        for e in &m.paths {
            if let Some(d) = if e.folder { Some(e.path.as_path()) } else { e.path.parent() } {
                dirs.insert(paths::norm(d), d.to_path_buf());
            }
        }
        let inside: HashSet<&PathBuf> = dirs.values().filter(|d| d.is_dir() && pf.iter().chain(app_data).any(|z| paths::is_inside(d, z))).collect();
        publisher_named += inside.iter().filter(|d| d.file_name().is_some_and(|n| pubs.contains(&n.to_string_lossy().to_lowercase()))).count();
        holding += inside.iter().filter(|d| found.iter().any(|f| paths::is_inside(f, d))).count();
    }
    let stat = |v: &mut Vec<u128>| {
        v.sort_unstable();
        format!("median {} ms, max {} ms", v.get(v.len() / 2).copied().unwrap_or(0), v.last().copied().unwrap_or(0))
    };
    println!("{} programs, {msiexec} removed by msiexec, {errors} errors", apps.len());
    println!("manifests with paths: {with_paths}; {total} paths in total, at most {max_paths} per program, {folders} folder paths, {tilde} with `~`, largest manifest {bytes} bytes");
    println!("Windows Installer only, would offer if left: {offered:?}");
    println!("Windows Installer only, blocked if left: {blocked:?}");
    println!("offered folders by zone: {zones:?}; direct children of a zone root: {zone_children}");
    println!("component folders in a zone skipped: {publisher_named} named like the publisher, {holding} holding a candidate of another section");
    println!("heuristic candidates the rule blocks: {heuristic} in {heuristic_apps} programs");
    println!("capture: {}", stat(&mut capture_ms));
    println!("Live::read: {}", stat(&mut live_ms));
    println!("scan with the manifest (its own Live::read included): {}", stat(&mut scan_ms));
    println!("preview of the same programs: {}", stat(&mut preview_ms));
    let mut extra: Vec<u128> = pairs.iter().map(|p| p.0.saturating_sub(p.1).saturating_sub(p.2)).collect();
    println!("scan minus Live::read minus preview, per program: {}", stat(&mut extra));
    if let Some(p) = pairs.iter().max_by_key(|p| p.0) {
        println!("slowest scan: {} ms (Live::read about {} ms), {} candidates; its preview: {} ms, {} candidates", p.0, p.1, p.3, p.2, p.4);
    }
}

/// Read-only: extracts the icon of every listed program (hidden ones too) with the GUI's per-file cache, and prints the programs that
/// have a DisplayIcon but got none. Budget: all programs in at most 3 s on one thread (the GUI asks 4 at a time after the list is shown).
/// `cargo test -p uni-core --test real_system real_system_icons -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_icons() {
    let env = Env::system().unwrap();
    let apps = list_apps(&env, true).unwrap();
    let mut cache: HashMap<(PathBuf, i32), Option<Vec<u8>>> = HashMap::new();
    let (mut hits, mut vhits) = (0, 0);
    let t = Instant::now();
    for a in &apps {
        let src = icon::source(a, &env);
        let got = src.as_ref().and_then(|s| cache.entry(s.clone()).or_insert_with(|| icon::extract(&s.0, s.1)).clone());
        if got.is_some() {
            hits += 1;
            vhits += usize::from(a.hidden.is_none());
        } else if let Some(d) = &a.display_icon {
            println!("letter: {} ({d} -> {:?})", a.display_name, src.map(|s| s.0));
        }
    }
    let ms = t.elapsed().as_millis();
    let visible = apps.iter().filter(|a| a.hidden.is_none()).count();
    println!(
        "{} programs ({visible} visible): {hits} icons ({vhits} visible), {} letters, {} distinct sources, {ms} ms",
        apps.len(),
        apps.len() - hits,
        cache.len()
    );
    assert!(hits > 0);
}

/// Time the deferred work separately from the visible list. Only aggregate counts and timings leave this process.
#[test]
#[ignore = "reads visible icon resources as data and walks installed package folders"]
fn real_system_deferred_reads() {
    use uni_core::msix;
    let env = Env::system().unwrap();
    let apps = list_apps(&env, false).unwrap();
    let packages: Vec<_> = apps.iter().filter(|a| a.package.is_some() && a.estimated_size_kb.is_none()).cloned().collect();
    let mut samples: [Vec<f64>; 5] = Default::default();
    for pass in 0..11 {
        let mut sources = HashMap::new();
        let mut hits = 0;
        // A fresh cache per run. This measures resource cost serially, independent of the four IPC slots.
        let start = Instant::now();
        let mut first = None;
        for (i, app) in apps.iter().enumerate() {
            let found = if app.package.is_some() {
                msix::logo_png(app).is_some()
            } else {
                icon::source(app, &env).is_some_and(|src| {
                    *sources.entry(src.clone()).or_insert_with(|| icon::extract(&src.0, src.1).is_some())
                })
            };
            hits += usize::from(found);
            if i == 7 { first = Some(start.elapsed()); }
        }
        let all = start.elapsed();
        let together = || {
            let t = Instant::now();
            let rows = msix::sizes(&packages);
            (rows, t.elapsed())
        };
        let split = || {
            let t = Instant::now();
            let (page, rest) = packages.split_at(packages.len().min(8));
            let mut rows = msix::sizes(page);
            let early = t.elapsed();
            rows.extend(msix::sizes(rest));
            (rows, early, t.elapsed())
        };
        let ((sizes, walks), (two, page, total)) = if pass % 2 == 0 { (together(), split()) } else {
            let batch = split();
            (together(), batch)
        };
        assert!(sizes == two, "package sizes changed between the two reads");
        if pass == 0 {
            println!("deferred visible={} icons={hits} requested_sizes={} readable_sizes={}", apps.len(), packages.len(), sizes.len());
        } else {
            for (v, elapsed) in samples.iter_mut().zip([first.unwrap_or(all), all, walks, page, total]) {
                v.push(elapsed.as_secs_f64() * 1e3);
            }
        }
    }
    for (name, mut v) in ["first_eight_icons", "all_icons", "sizes", "first_eight_sizes", "both_batches"].into_iter().zip(samples) {
        v.sort_by(f64::total_cmp);
        println!("deferred {name} n={} median_ms={:.2} p90_ms={:.2} max_ms={:.2}", v.len(), v[4], v[8], v[9]);
    }
}

/// Read-only: the real machine's services and scheduled tasks as the leftover scan sees them. Prints the elevation, the service type
/// counts, the milliseconds of `services()` and `tasks()`, the third-party services whose key cannot be captured (an unreadable
/// `Security` subkey without admin), the task counts, and every service or task candidate in the dry run of every listed program
/// (hidden ones too) with its tier, score and blocks. Checks the selection of complete and unread plans.
/// `cargo test -p uni-core --test real_system real_system_services_tasks -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry, the service manager and the task scheduler"]
fn real_system_services_tasks() {
    use uni_core::model::Target;
    use uni_core::{registry, sysobj};
    let env = Env::system().unwrap();
    println!("elevated: {}", uni_core::elevation::is_elevated());
    let t = Instant::now();
    let svcs = sysobj::services(&env).unwrap();
    let ms_services = t.elapsed().as_millis();
    let count = |f: &dyn Fn(&sysobj::Svc) -> bool| svcs.iter().filter(|s| f(s)).count();
    println!(
        "services: {} keys in {ms_services} ms: {} drivers, {} Win32, {} per-user, {} without ImagePath, {} with ServiceDll, {} marked for deletion",
        svcs.len(),
        count(&|s| s.kind & sysobj::TYPE_DRIVERS != 0),
        count(&|s| s.kind & sysobj::TYPE_WIN32 != 0),
        count(&|s| s.kind & sysobj::TYPE_USER != 0),
        count(&|s| s.image.is_empty()),
        count(&|s| s.dll.is_some()),
        count(&|s| s.marked),
    );
    let win = env.folders.windows_dir.to_string_lossy().to_lowercase();
    let third: Vec<&sysobj::Svc> = svcs.iter().filter(|s| s.kind & sysobj::TYPE_WIN32 != 0 && !s.image.is_empty() && !s.image.trim_start_matches('"').to_lowercase().starts_with(&win)).collect();
    let unreadable: Vec<String> = third.iter().filter(|s| registry::capture(&env.services.child(&s.name)).is_err()).map(|s| s.name.clone()).collect();
    println!("third-party Win32 services: {}, whose key cannot be captured: {} {unreadable:?}", third.len(), unreadable.len());
    let t = Instant::now();
    let tasks = sysobj::tasks(&env).unwrap();
    let ms_tasks = t.elapsed().as_millis();
    let ms = tasks.iter().filter(|t| sysobj::is_windows_task(&t.path)).count();
    println!("tasks: {} in {ms_tasks} ms: {ms} under \\Microsoft, {} elsewhere, {} with non-exec actions", tasks.len(), tasks.len() - ms, tasks.iter().filter(|t| t.other > 0).count());

    let t = Instant::now();
    let apps = list_apps(&env, true).unwrap();
    let (mut scanned, mut found) = (0, 0);
    for a in &apps {
        let Ok(plan) = ops::preview(&env, &a.id) else { continue };
        scanned += 1;
        selection::check(&plan).unwrap();
        for c in plan.candidates.iter().filter(|c| matches!(c.target, Target::Service { .. } | Target::Task { .. })) {
            found += 1;
            let mut b: Vec<String> = c.blocks.iter().map(|b| format!("{:?}: {}", b.code, b.detail)).collect();
            b.sort();
            println!("candidate\t{}\t{}\t{:?}\t{}\t{}\t{}", a.display_name, c.id, c.tier, c.score, c.selected, b.join(" | "));
        }
    }
    println!("{scanned} programs scanned, {} unread, {found} service or task candidates, {} ms", apps.len() - scanned, t.elapsed().as_millis());
    assert!(scanned > 0, "no program could be previewed");
}

/// Read-only: the Restart Manager's answer for files this machine holds open. `NTUSER.DAT` is always held by system processes; paths
/// in `UNI_LOCK_PATHS` (`;`-separated) are printed too. Never closes anything.
#[test]
#[ignore = "asks the real Restart Manager (read-only)"]
fn real_system_lock_holders() {
    use uni_core::model::{HolderBlock, HolderKind};
    use uni_core::rm;
    let ntuser = PathBuf::from(std::env::var("USERPROFILE").unwrap()).join("NTUSER.DAT");
    let t = Instant::now();
    let (hs, reasons) = rm::holders(std::slice::from_ref(&ntuser)).unwrap();
    println!("NTUSER.DAT: {} ms, reasons {reasons:#x}", t.elapsed().as_millis());
    for h in &hs {
        println!("  holder pid {} {:?} image {:?} kind {:?} -> {:?}", h.pid, h.name, h.image, h.kind, rm::block(h, std::process::id(), &[], false));
    }
    assert!(!hs.is_empty());
    assert!(hs.iter().all(|h| h.kind == HolderKind::Critical));
    assert!(hs.iter().all(|h| rm::block(h, std::process::id(), &[], false) == Some(HolderBlock::Critical)));
    for p in std::env::var("UNI_LOCK_PATHS").unwrap_or_default().split(';').filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        let t = Instant::now();
        let kind = if p.is_dir() { uni_core::model::PathKind::Dir } else { uni_core::model::PathKind::File };
        let b = rm::blockers(&p, kind, rm::MAX_PROBE);
        let probe_ms = t.elapsed().as_millis();
        let t = Instant::now();
        let r = if b.files.is_empty() { Ok((vec![], 0)) } else { rm::holders(&b.files) };
        println!("{}: probe {probe_ms} ms ({} files, {} folders, truncated {}), RM {} ms", p.display(), b.files.len(), b.folders, b.truncated, t.elapsed().as_millis());
        match r {
            Ok((hs, reasons)) => {
                for h in &hs {
                    println!("  holder pid {} {:?} image {:?} kind {:?} -> {:?} (reasons {reasons:#x})", h.pid, h.name, h.image, h.kind, rm::block(h, std::process::id(), &[], false));
                }
            }
            Err(e) => println!("  error: {e}"),
        }
    }
}

/// Read-only: the environment check and the ProgramData permissions that `store::open` verifies before it writes anything. Creates
/// nothing: `store::dir` only resolves the path.
#[test]
#[ignore = "reads the real registry and the ProgramData permissions"]
fn real_system_store_env() {
    use uni_core::store;
    store::system_env_check().unwrap();
    let env = Env::system().unwrap();
    let user_dir = store::dir(&env).unwrap();
    let pd = user_dir.parent().and_then(|p| p.parent()).unwrap();
    let r = store::sd_report(pd).unwrap();
    println!("ProgramData {}: owner {}, protected {}", pd.display(), r.owner, r.protected);
    for a in &r.aces {
        println!("  kind {} flags {:#x} mask {:#x} {}", a.kind, a.flags, a.mask, a.sid);
    }
    store::check_parent(&r).unwrap();
    println!("the store would be {} (exists: {})", user_dir.display(), user_dir.exists());
}

/// "Who references this file" on the real machine (docs/who-references.md), read-only, counts and milliseconds only: no name, path or hash is
/// printed. Targets: this test binary, `svchost.exe`, the System32 folder, the confirmed folder of the first listed program that has one, `Program Files`
/// in its 8.3 spelling and a path that is not there. Not elevated unless the shell is.
/// `cargo test -p uni-core --test real_system real_system_who -- --ignored --nocapture`
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_who() {
    use std::collections::BTreeMap;
    use uni_core::model::{DirStatus, WhoNote, WhoSource, WhyUnchecked};
    use uni_core::paths::is_local_abs;
    use uni_core::who;
    let env = Env::system().unwrap();
    let mut targets: Vec<(&str, String)> = vec![
        ("test binary", std::env::current_exe().unwrap().display().to_string()),
        ("svchost.exe", env.folders.system_dir.join("svchost.exe").display().to_string()),
        ("System32 folder", env.folders.system_dir.display().to_string()),
    ];
    if let Some(d) = list_apps(&env, false).unwrap().iter().find_map(|a| {
        let p = ops::preview(&env, &a.id).ok()?;
        matches!(p.install_dir_status, DirStatus::Confirmed {}).then_some(p.install_dir).flatten()
    }) {
        targets.push(("program folder", d.display().to_string()));
    }
    let pf = env.folders.program_files[0].display().to_string();
    match who::find(&env, &pf).unwrap().spellings.into_iter().find(|s| s.contains('~')) {
        Some(s) => targets.push(("Program Files, 8.3", s)),
        None => println!("Program Files has no separate 8.3 spelling: skipped"),
    }
    targets.push(("missing path", r"C:\uniinstaller-who-missing\gone.exe".to_string()));
    for (label, input) in targets {
        let t = Instant::now();
        let r = who::find(&env, &input).unwrap();
        let ms = t.elapsed().as_millis();
        assert!(is_local_abs(&r.target), "{label}: target is not a local absolute path");
        let mut hits: BTreeMap<String, usize> = BTreeMap::new();
        for h in &r.found {
            *hits.entry(format!("{:?}", h.source)).or_default() += 1;
        }
        let mut unchecked: BTreeMap<String, u32> = BTreeMap::new();
        for u in &r.unchecked {
            *unchecked.entry(format!("{:?}/{:?}", u.source, u.why)).or_default() += u.count.max(1);
        }
        let hash = r.facts.sha256.as_ref().map_or_else(|| format!("skipped {:?}", r.facts.hash_skipped), |_| "present".to_string());
        println!("{label}: {ms} ms, folder {}, elevated {}, hits {hits:?}, unchecked {unchecked:?}, dropped {}/{}, notes {:?}, hash {hash}", r.folder, r.elevated, r.dropped, r.dropped_unchecked, r.notes);
        let wmi_unread = r.unchecked.iter().any(|u| u.source == WhoSource::Wmi && u.place.eq_ignore_ascii_case(r"ROOT\subscription") && u.why != WhyUnchecked::Rights);
        assert!(!wmi_unread, "{label}: WMI ROOT\\subscription was not read");
        match label {
            "svchost.exe" => assert!(r.found.iter().any(|h| h.source == WhoSource::Service), "svchost.exe has no Service hit"),
            "missing path" => assert!(r.notes.contains(&WhoNote::NotOnDisk), "the missing path is not marked"),
            _ => {}
        }
    }
}

/// Read-only measurements for the machine-wide expansion rules (docs/handlers.md, docs/services.md). Counts and variable names only, no value, path or
/// key name. Section 1: which variables the no-token system block has and whether each equals the process value.
/// `cargo test --release -p uni-core --test real_system real_system_expansion -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_expansion() {
    use uni_core::expand;
    let sys = expand::system_vars();
    println!("system block: {} variables", sys.len());
    let norm = |s: &str| s.trim_end_matches('\\').to_lowercase();
    for name in [
        "SystemRoot", "windir", "SystemDrive", "ProgramData", "ALLUSERSPROFILE", "PUBLIC", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles",
        "CommonProgramFiles(x86)", "CommonProgramW6432", "LOCALAPPDATA", "APPDATA", "USERPROFILE", "TEMP", "TMP", "HOMEDRIVE", "HOMEPATH", "USERNAME", "COMPUTERNAME", "Path",
    ] {
        let s = sys.get(&name.to_uppercase());
        let p = std::env::var(name).ok();
        let equal = match (s, &p) {
            (Some(a), Some(b)) => norm(a) == norm(b),
            _ => false,
        };
        println!("{name}: system {}, process {}, equal {}", s.is_some(), p.is_some(), equal);
    }
    let mut names: Vec<&String> = sys.keys().collect();
    names.sort();
    println!("system variable names: {names:?}");

    // Section 2: HKLM file-type shells with a command. `windows` = the command lies under a Windows folder.
    use std::collections::BTreeMap;
    use uni_core::model::{Hive, RefKind, RegPath, View};
    use uni_core::registry;
    use winreg::enums::KEY_READ;
    const TI: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
    let class = |sid: &str| match sid {
        TI => "TrustedInstaller",
        "S-1-5-18" => "SYSTEM",
        "S-1-5-32-544" => "Administrators",
        _ => "other",
    };
    let env = Env::system().unwrap();
    let pf = std::env::var("ProgramFiles").unwrap_or_default().to_lowercase();
    let win = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    let under_windows = |cmd: &str| {
        let c = cmd.to_lowercase().replace('"', "");
        c.starts_with(&win) || [r"\windows ", r"\internet explorer", r"\windows nt"].iter().any(|s| c.starts_with(&format!("{pf}{s}")))
    };
    let root = &env.classes[0];
    assert_eq!(root.hive, Hive::Hklm);
    // the subset seeded by missing handler records of the listed programs
    let mut seeded: std::collections::HashSet<String> = std::collections::HashSet::new();
    for a in list_apps(&env, true).unwrap() {
        let Ok(p) = ops::preview(&env, &a.id) else { continue };
        for x in p.references.iter().flat_map(|r| &r.found).filter(|x| x.kind == RefKind::Handler && x.missing && x.key.hive == Hive::Hklm) {
            if let Some((rest, _)) = x.key.path.rsplit_once('\\').and_then(|(r, _)| r.rsplit_once('\\')) {
                seeded.insert(rest.to_lowercase());
            }
        }
    }
    println!("HKLM shells seeded by missing records: {}", seeded.len());
    // (all shells, seeded shells) per bucket
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut bump = |k: String, is_seeded: bool| {
        let e = counts.entry(k).or_default();
        e.0 += 1;
        e.1 += usize::from(is_seeded);
    };
    let classes = registry::open(root, KEY_READ).unwrap();
    for base in classes.enum_keys().flatten() {
        let shell_path = format!(r"{}\{base}\shell", root.path);
        let Ok(sk) = registry::open(&RegPath::new(Hive::Hklm, View::V64, shell_path.clone()), KEY_READ) else { continue };
        let is_seeded = seeded.contains(&shell_path.to_lowercase());
        let mut owners = std::collections::BTreeSet::new();
        owners.insert(class(&registry::key_owner(&sk).unwrap_or_default()));
        let mut commands = Vec::new();
        for v in sk.enum_keys().flatten() {
            let Ok(vk) = sk.open_subkey_with_flags(&v, KEY_READ) else { continue };
            owners.insert(class(&registry::key_owner(&vk).unwrap_or_default()));
            if let Ok(ck) = vk.open_subkey_with_flags("command", KEY_READ) {
                owners.insert(class(&registry::key_owner(&ck).unwrap_or_default()));
                if let Some(raw) = registry::read_string(&ck, "", false) {
                    commands.push(raw);
                }
            }
        }
        if commands.is_empty() {
            continue;
        }
        bump("shells with a command".into(), is_seeded);
        let any_win = commands.iter().any(|c| under_windows(&registry::expand_env(c)));
        bump(format!("command under Windows folders: {any_win}"), is_seeded);
        let ti = owners.contains("TrustedInstaller");
        bump(format!("windows={any_win} any key owned by TrustedInstaller={ti}"), is_seeded);
        let key = owners.iter().copied().collect::<Vec<_>>().join("+");
        bump(format!("windows={any_win} owners {key}"), is_seeded);
        for c in &commands {
            if c.contains('%') {
                bump("commands with a variable".into(), is_seeded);
                if let Err(n) = expand::expand_agreed(c) {
                    bump(format!("agreed expansion fails on {}", n.to_uppercase()), is_seeded);
                }
            }
        }
    }
    for (k, (all, seeded)) in &counts {
        println!("{k}: all {all}, seeded {seeded}");
    }

    // Section 3: services and tasks. Texts with a variable by name, and how many expand differently in the system environment
    // (services) or by the principal rule (tasks) than in the process environment.
    use uni_core::sysobj;
    let var_names = |t: &str| -> Vec<String> {
        t.split('%').enumerate().filter(|(i, n)| i % 2 == 1 && !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '(' || c == ')')).map(|(_, n)| n.to_uppercase()).collect()
    };
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    let (mut total, mut with_var, mut differ) = (0, 0, 0);
    let services = registry::open(&env.services, KEY_READ).unwrap();
    for name in services.enum_keys().flatten() {
        let Ok(k) = services.open_subkey_with_flags(&name, KEY_READ) else { continue };
        let mut texts = vec![registry::read_string(&k, "ImagePath", false)];
        if let Ok(p) = k.open_subkey_with_flags("Parameters", KEY_READ) {
            texts.push(registry::read_string(&p, "ServiceDll", false));
        }
        for raw in texts.into_iter().flatten() {
            total += 1;
            let names = var_names(&raw);
            if names.is_empty() {
                continue;
            }
            with_var += 1;
            for n in names {
                *by_name.entry(n).or_default() += 1;
            }
            differ += usize::from(registry::expand_env(&raw) != expand::expand_system(&raw));
        }
    }
    println!("service texts (ImagePath, ServiceDll): {total}, with a variable {with_var}, expand differently in the system environment {differ}");
    println!("service variables by name: {by_name:?}");
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut per: BTreeMap<&'static str, (usize, usize, usize)> = BTreeMap::new();
    let profile = sysobj::own_profile(&env);
    for (raw, who) in sysobj::measure_tasks(&env).unwrap() {
        let e = per.entry(who.name()).or_default();
        e.0 += 1;
        let names = var_names(&raw);
        if names.is_empty() {
            continue;
        }
        e.1 += 1;
        for n in names {
            *by_name.entry(n).or_default() += 1;
        }
        let mine = if who == sysobj::Principal::Me { profile.as_deref() } else { None };
        e.2 += usize::from(registry::expand_env(&raw) != sysobj::task_text(&raw, mine));
    }
    println!("task texts (action and working folder) by principal: (texts, with a variable, expand differently): {per:?}");
    println!("task variables by name: {by_name:?}");
}

/// Cross-check the publisher block on a system where the Windows Sandbox image has no such family.
/// Only the inventory and the card's read-only, unelevated facts are requested. Print counts, never names.
#[test]
#[ignore = "requires provisioned Windows-publisher families in the real registry"]
fn real_system_provisioned_windows_block() {
    use uni_core::msix::{self, provisioned};
    let env = Env::system().unwrap();
    let read = provisioned::read(&env).unwrap();
    let list = uni_core::inventory::list_with_status(&env, true).unwrap();
    assert!(list.packages_error.is_none(), "package inventory was unavailable");
    let mut verified = 0;
    for entry in read.entries.iter().filter(|e| e.family.ends_with("_cw5n1h2txyewy")) {
        let expected = if read.is_ambiguous(&entry.family) { provisioned::PROV_AMBIGUOUS } else { msix::PKG_SYSTEM };
        let row = list.apps.iter().filter_map(|a| a.package.as_ref()).find(|p| p.family_name.eq_ignore_ascii_case(&entry.family))
            .and_then(|p| p.provisioned.as_ref()).expect("Windows family missing from the list");
        assert_eq!(row.block.as_deref(), Some(expected));
        let facts = ops::provision_facts(&env, &msix::app_id(&entry.family), false).unwrap();
        assert!(facts.provisioned && !facts.rights && facts.users.is_none());
        assert_eq!(facts.block.as_deref(), Some(expected));
        if expected == msix::PKG_SYSTEM {
            assert!(facts.full_name.eq_ignore_ascii_case(&entry.full_name) && row.full_name.eq_ignore_ascii_case(&entry.full_name));
            verified += 1;
        }
    }
    println!("{} provisioned entries, {verified} Windows-publisher packages blocked in the list and the card", read.entries.len());
    assert!(verified > 0, "this image has no unambiguous Windows-publisher family to check");
}

/// Read-only (docs/store-apps.md): the current user's packages through the real package manager. Counts by kind, invalid identities (must be 0),
/// the time of the package read against the 300 ms budget, logos on disk, running packaged processes and the data folder.
#[test]
#[ignore = "reads the real package manager, registry and file system"]
fn real_system_packages() {
    use uni_core::model::HiddenReason;
    let env = Env::system().unwrap();
    let mut times = Vec::new();
    let mut read = None;
    for _ in 0..3 {
        let t = Instant::now();
        read = Some(uni_core::msix::read(&env).unwrap());
        times.push(t.elapsed().as_millis());
    }
    let read = read.unwrap();
    println!("package read: {times:?} ms (budget 300 ms for the warm read), {} listed, {} dropped (must be 0)", read.apps.len(), read.dropped);
    assert_eq!(read.dropped, 0, "an invalid identity from the real package manager");
    let mut by: HashMap<String, usize> = HashMap::new();
    for a in &read.apps {
        *by.entry(a.hidden.map_or("visible".to_string(), |h: HiddenReason| format!("{h:?}"))).or_default() += 1;
    }
    let mut kinds: Vec<_> = by.into_iter().collect();
    kinds.sort();
    println!("by kind: {kinds:?}");
    let mut sigs: HashMap<String, usize> = HashMap::new();
    for a in &read.apps {
        *sigs.entry(format!("{:?}", a.package.as_ref().unwrap().signature)).or_default() += 1;
    }
    println!("by signature: {sigs:?}");
    let with = |f: &dyn Fn(&uni_core::model::PackageInfo) -> bool| read.apps.iter().filter(|a| f(a.package.as_ref().unwrap())).count();
    println!(
        "dev mode {}, optional {}, stub {}, sparse (external path) {}, with a status problem {}, with an installer uri {}, depends on something {}",
        with(&|p| p.dev_mode), with(&|p| p.optional), with(&|p| p.stub), with(&|p| p.external_path.is_some()), with(&|p| p.status.is_some()),
        with(&|p| p.installer_uri.is_some()), with(&|p| !p.depends_on.is_empty())
    );
    let logos = read.apps.iter().filter(|a| a.hidden.is_none()).filter_map(|a| a.package.as_ref()).filter(|p| p.logo.as_deref().is_some_and(|l| l.is_file())).count();
    let visible = read.apps.iter().filter(|a| a.hidden.is_none()).count();
    println!("visible {visible}, logo file exists as reported {logos}");
    for a in read.apps.iter().filter(|a| a.hidden.is_none()).take(3) {
        let p = a.package.as_ref().unwrap();
        println!("  {} | {} | {} | logo {:?} | date {:?} | aumids {:?}", a.display_name, p.full_name, a.publisher.as_deref().unwrap_or("-"), p.logo, a.install_date, p.app_ids);
    }
    let t = Instant::now();
    let mut running = 0;
    let mut names = Vec::new();
    for a in read.apps.iter().filter(|a| a.hidden.is_none()) {
        let (r, _) = uni_core::msix::running(&env, &a.package.as_ref().unwrap().family_name).unwrap();
        if !r.is_empty() {
            running += 1;
            names.push(format!("{}: {}", a.display_name, r.join(",")));
        }
    }
    println!("{running} visible packages run now ({} ms for all): {names:?}", t.elapsed().as_millis());
    let t = Instant::now();
    let one = uni_core::msix::family(&env, &read.apps[0].package.as_ref().unwrap().family_name).unwrap();
    println!("find_app by family: {} ms, found {}", t.elapsed().as_millis(), one.is_some());
    println!("packages_data: {:?}, mutable_apps: {:?}", env.folders.packages_data, env.folders.mutable_apps);
    assert!(env.folders.packages_data.is_some(), "the packages data folder must lie inside the profile on this machine");
    let t = Instant::now();
    let regs = uni_core::inventory::list_programs(&env, true).unwrap().len();
    let all = uni_core::inventory::list_apps(&env, true).unwrap().len();
    println!("list_programs {regs} in {} ms; list_apps (with hidden) {all} in total ({} ms with both)", t.elapsed().as_millis(), t.elapsed().as_millis());
    // Two-sided measurer of `msix::NON_REMOVABLE` (roadmap 14 round 3, U3): Windows' own NonRemovable flag against the warned families. Both lists must be empty.
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-AppxPackage | ? { $_.NonRemovable -and -not $_.IsFramework } | % PackageFamilyName"])
        .output()
        .expect("powershell");
    let windows: std::collections::BTreeSet<String> = String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let warned: std::collections::BTreeSet<String> =
        read.apps.iter().map(|a| a.package.as_ref().unwrap()).filter(|p| uni_core::msix::likely_non_removable(p)).map(|p| p.family_name.clone()).collect();
    let store_signed: std::collections::BTreeSet<String> = read
        .apps
        .iter()
        .map(|a| a.package.as_ref().unwrap())
        .filter(|p| p.signature == uni_core::model::PackageSignature::Store)
        .map(|p| p.family_name.clone())
        .collect();
    let missed: Vec<_> = windows.iter().filter(|f| store_signed.contains(*f) && !warned.contains(*f)).collect();
    let needless: Vec<_> = warned.iter().filter(|f| !windows.contains(*f)).collect();
    println!("NonRemovable by Windows (not frameworks): {windows:?}; we warn about {warned:?}");
    println!("Store-signed families Windows marks that we do not warn about (must be empty): {missed:?}");
    println!("families we warn about that Windows calls removable (must be empty): {needless:?}");
}

/// Read-only: every `Steam App <id>` entry with a name goes through `describe` (docs/launchers.md): a launcher game or a `STEAM_*` code, never a
/// panic; where InstallLocation is set it equals the folder the acf names; every acf and vdf of every library parses.
#[test]
#[ignore = "reads the real registry and the Steam folder"]
fn real_system_steam() {
    use uni_core::kv::{self, ACF_CAP};
    let env = Env::system().unwrap();
    let apps: Vec<_> = uni_core::inventory::list_programs(&env, true).unwrap().into_iter().filter(|a| a.key_name.starts_with("Steam App ")).collect();
    let (mut detected, mut equal, mut derived, mut coded) = (0, 0, 0, 0);
    let mut roots = std::collections::HashSet::new();
    for a in &apps {
        let d = ops::describe(&env, &a.id).unwrap();
        match (d.launch.as_ref().and_then(|l| l.launcher.as_ref()), &d.launch_error) {
            (Some(g), None) => {
                detected += 1;
                match (&a.install_location, &g.install_dir) {
                    (Some(loc), Some(dir)) => {
                        assert_eq!(uni_core::paths::norm(loc), uni_core::paths::norm(dir), "{}", a.display_name);
                        equal += 1;
                    }
                    (None, Some(_)) => derived += 1,
                    _ => {}
                }
                let launch = d.launch.as_ref().unwrap();
                assert_eq!(uni_core::launcher::game_state(launch), Some(uni_core::launcher::GameState::Listed), "{}", a.display_name);
                // the preview of a listed game: its key is blocked, nothing is selected, and every place is blocked as well
                let plan = ops::preview(&env, &a.id).unwrap();
                assert!(plan.candidates.iter().all(|c| !c.selected || c.tier == Tier::Safe), "{}", a.display_name);
                assert!(
                    plan.candidates.iter().filter(|c| matches!(&c.target, uni_core::model::Target::RegKey { key } if key.path.ends_with(&a.key_name))).all(|c| c.blocks.iter().any(|b| b.code == uni_core::model::BlockCode::AppStillInstalled)),
                    "{}: the key of a listed game is blocked",
                    a.display_name
                );
                roots.insert(uni_core::launcher::root(launch).unwrap().to_path_buf());
            }
            (None, Some(code)) => {
                assert!(code.starts_with("STEAM_"), "{}: {code}", a.display_name);
                coded += 1;
            }
            other => panic!("{}: {other:?}", a.display_name),
        }
    }
    println!("{} named Steam entries: {detected} detected ({equal} with an InstallLocation equal to the acf folder, {derived} derived), {coded} with a code", apps.len());
    for root in roots {
        println!("{}: Steam account {:?}", root.display(), uni_core::launcher::account(&env, &root));
        for lib in uni_core::launcher::libraries(&root).unwrap() {
            let Ok(rd) = std::fs::read_dir(&lib) else { continue };
            let mut n = 0;
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                    kv::read_file(&e.path(), ACF_CAP).unwrap_or_else(|e2| panic!("{}: {e2}", e.path().display()));
                    n += 1;
                }
            }
            println!("{}: {n} acf files parse", lib.display());
        }
    }
}

/// Read-only (roadmap 3b): maps the process of every visible top-level window of this machine with the finder and prints the number of each answer kind and
/// the time, never a name. Reads processes with PROCESS_QUERY_LIMITED_INFORMATION or the handle-less NT query; nothing is started, closed or changed.
#[test]
#[ignore = "reads the real registry, file system and processes"]
fn real_system_finder() {
    use std::collections::{BTreeMap, BTreeSet};
    use uni_core::finder::{self, Source};
    use uni_core::model::{FinderAnswer, FinderVia};
    let env = Env::system().unwrap();
    let own = (std::process::id(), uni_core::paths::canonical(&std::env::current_exe().unwrap()).unwrap());
    let t = Instant::now();
    let wins = finder::windows(own.0);
    println!("{} visible top-level windows in {} ms, {} listable", wins.len(), t.elapsed().as_millis(), wins.iter().filter(|w| finder::listable(w, own.0)).count());
    let pids: BTreeSet<u32> = wins.iter().filter(|w| w.pid != own.0).map(|w| w.pid).collect();
    let (mut kinds, mut no_handle): (BTreeMap<&str, usize>, usize) = (BTreeMap::new(), 0);
    for pid in &pids {
        let t = Instant::now();
        let a = finder::resolve(&env, (own.0, &own.1), Source::Process { pid: *pid, aumid: None, title: None, via: FinderVia::Window }).unwrap();
        let ms = t.elapsed().as_millis();
        let (kind, facts) = match &a {
            FinderAnswer::Program { facts, .. } => ("program", facts),
            FinderAnswer::Several { facts, .. } => ("several", facts),
            FinderAnswer::Unlisted { facts, .. } => ("unlisted", facts),
            FinderAnswer::SteamUnlisted { facts } => ("steamUnlisted", facts),
            FinderAnswer::Windows { facts } => ("windows", facts),
            FinderAnswer::Temporary { facts } => ("temporary", facts),
            FinderAnswer::SystemPackage { facts, .. } => ("systemPackage", facts),
            FinderAnswer::Own { facts } => ("own", facts),
            FinderAnswer::Unreadable { facts } => ("unreadable", facts),
            FinderAnswer::Refused { facts, .. } => ("refused", facts),
            FinderAnswer::NotProgram { facts, .. } => ("notProgram", facts),
            FinderAnswer::Gone { facts } => ("gone", facts),
        };
        no_handle += usize::from(facts.no_handle);
        *kinds.entry(kind).or_default() += 1;
        println!("pid answer {kind} in {ms} ms");
    }
    println!("{} processes own a window: {kinds:?}, {no_handle} read without a handle", pids.len());
}

/// The browser manager's read on this machine (docs/browser-extensions.md): the browsers found, their profiles and the registry entries, with the time. Reads
/// the registry, the Group Policy folders, `Local State`, `Preferences` and `Secure Preferences` (capped, never written); nothing is started or changed. Prints
/// counts only, no extension names or ids.
#[test]
#[ignore = "reads the real registry and the browsers' profile files"]
fn real_system_browser() {
    let env = Env::system().unwrap();
    let t = Instant::now();
    let l = uni_core::browser::list(&env);
    let ms = t.elapsed().as_millis();
    for b in &l.browsers {
        println!(
            "{}: exe {}, running {}, profiles {} ({} unread: {:?}), extensions {}",
            b.name,
            b.exe.is_some(),
            b.running,
            b.profiles.len(),
            b.profiles.iter().filter(|p| p.unread.is_some()).count(),
            b.unread,
            b.profiles.iter().map(|p| p.extensions.len()).sum::<usize>()
        );
    }
    let by = |s: &str| l.entries.iter().filter(|e| e.kind == s).count();
    println!("{} registry entries (ext {}, moz {}, host {}, force {}), {} broken, {} empty, {} blocked, unread notes {:?}, {ms} ms", l.entries.len(), by("ext"), by("moz"), by("host"), by("force"), l.entries.iter().filter(|e| e.state == "broken").count(), l.entries.iter().filter(|e| e.state == "empty").count(), l.entries.iter().filter(|e| !e.blocks.is_empty()).count(), l.unread);
    assert!(l.entries.iter().all(|e| e.seen.len() == 64 && !e.id.is_empty()));
    assert!(l.entries.iter().all(|e| e.deletable == e.blocks.is_empty()));
}

/// Read-only (docs/quiet.md): which installer type `describe` finds for every listed program (hidden included) and how many get a quiet command.
/// Counts only. Starts nothing.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_quiet_kinds() {
    use std::collections::BTreeMap;
    use uni_core::model::{InstallerKind, QuietFrom};
    let env = Env::system().unwrap();
    let t = Instant::now();
    let apps = list_apps(&env, true).unwrap();
    let (mut with_command, mut visible_with_command, mut hidden_quiet, mut slowest) = (0, 0, 0, 0u128);
    let mut kinds: BTreeMap<String, (usize, usize)> = BTreeMap::new(); // kind -> (all, visible)
    let mut quiet: BTreeMap<String, (usize, usize)> = BTreeMap::new(); // "kind/from" -> (all, visible)
    for a in apps.iter().filter(|a| a.package.is_none()) {
        let t0 = Instant::now();
        let Ok(d) = ops::describe(&env, &a.id) else { continue };
        slowest = slowest.max(t0.elapsed().as_millis());
        let Some(l) = d.launch else { continue };
        let vis = usize::from(a.hidden.is_none());
        with_command += 1;
        visible_with_command += vis;
        let k = l.kind.map_or("none".to_string(), |k| format!("{k:?}"));
        let e = kinds.entry(k.clone()).or_default();
        (e.0, e.1) = (e.0 + 1, e.1 + vis);
        if let Some(q) = &l.quiet {
            let e = quiet.entry(format!("{k}/{}", if q.from == QuietFrom::Rule { "rule" } else { "registered" })).or_default();
            (e.0, e.1) = (e.0 + 1, e.1 + vis);
            hidden_quiet += 1 - vis;
        }
        assert!(l.kind != Some(InstallerKind::Unknown));
    }
    println!("{} programs with a command ({} visible), describe of all: {} ms, slowest {slowest} ms", with_command, visible_with_command, t.elapsed().as_millis());
    println!("kinds (all, visible): {kinds:?}");
    println!("quiet commands (all, visible): {quiet:?}; hidden with a quiet command: {hidden_quiet}");
}

/// Read-only (docs/package-managers.md): where Scoop and Chocolatey live on this machine, how many rows each adds, how many registry programs a
/// Chocolatey package maps onto (route and label only), the cost of the list with and without the manager reads, and one `winget list` read with the
/// number of programs it maps. Never runs an uninstall or an upgrade; winget is skipped in an elevated process.
#[test]
#[ignore = "reads the real registry and file system, and runs one `winget list`"]
fn real_system_managers() {
    use uni_core::manager;
    let env = Env::system().unwrap();
    let r = manager::roots(&env);
    println!("scoop {:?}\nscoop global {:?}\nscoop cache {:?}\nscoop ambiguous {}\nchoco {:?} (user override {})", r.scoop, r.scoop_global, r.scoop_cache, r.scoop_ambiguous, r.choco, r.choco_user_override);
    let t = Instant::now();
    let registry_only = uni_core::inventory::list_programs(&env, true).unwrap();
    let base_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let apps = list_apps(&env, true).unwrap();
    let all_ms = t.elapsed().as_millis();
    let by = |k: uni_core::model::ManagerKind| apps.iter().filter(|a| a.manager.as_ref().is_some_and(|m| m.kind == k)).collect::<Vec<_>>();
    let scoop = by(uni_core::model::ManagerKind::Scoop);
    let choco = by(uni_core::model::ManagerKind::Chocolatey);
    let rows = |v: &[&uni_core::model::InstalledApp]| v.iter().filter(|a| a.sources.is_empty()).count();
    println!("registry programs {} ({base_ms} ms), whole list {} ({all_ms} ms)", registry_only.len(), apps.len());
    println!("scoop rows {} (route {}, no route {}), global {}", scoop.len(), scoop.iter().filter(|a| a.manager.as_ref().unwrap().route).count(), scoop.iter().filter(|a| !a.manager.as_ref().unwrap().route).count(), scoop.iter().filter(|a| a.manager.as_ref().unwrap().global).count());
    println!("choco rows {} (hidden parts {}), registry programs labelled {} (route {})", rows(&choco), choco.iter().filter(|a| a.hidden.is_some()).count(), choco.len() - rows(&choco), choco.iter().filter(|a| !a.sources.is_empty() && a.manager.as_ref().unwrap().route).count());
    assert!(apps.len() >= registry_only.len());
    if uni_core::elevation::is_elevated() {
        println!("elevated: winget is not read");
        return;
    }
    let t = Instant::now();
    match manager::winget::read(&env) {
        Ok(info) => println!("winget: {} programs mapped, {} with an upgrade, {} ms (tool {} ms)", info.by_app.len(), info.by_app.values().filter(|e| e.upgrade.is_some()).count(), t.elapsed().as_millis(), info.read_ms),
        Err(e) => println!("winget: {e:?} after {} ms", t.elapsed().as_millis()),
    }
}

/// Read-only (docs/orphans.md): one search of the real machine. Prints counts per root, reason and group and the milliseconds per phase, never a name.
#[test]
#[ignore = "reads the real registry, file system, processes, tasks and packages"]
fn real_system_orphans() {
    use uni_core::orphans::{self, OrphanGroup};
    let env = Env::system().unwrap();
    let t = Instant::now();
    let r = orphans::find(&env, orphans::DEFAULT_DAYS, &std::sync::atomic::AtomicBool::new(false));
    println!("{} ms, complete {}, incomplete {:?}, error {:?}", t.elapsed().as_millis(), r.complete, r.incomplete, r.error);
    for root in &r.roots {
        let n = r.found.iter().filter(|o| o.root == root.kind).count();
        let x = r.excluded.iter().filter(|x| x.root == root.kind).count();
        println!("{:?}: {} children, {n} listed, {x} excluded", root.kind, root.children);
    }
    println!("excluded by reason: {:?} (+{} not kept)", r.excluded_counts.iter().map(|c| (c.reason, c.count)).collect::<Vec<_>>(), r.excluded_more);
    for g in [OrphanGroup::Gone, OrphanGroup::Hint, OrphanGroup::Empty, OrphanGroup::Binaries, OrphanGroup::None] {
        println!("{g:?}: {}", r.found.iter().filter(|o| o.group == g).count());
    }
    println!("phases: {:?}", r.phases.iter().map(|p| (p.name.as_str(), p.ms)).collect::<Vec<_>>());
    println!("facts: {:?}", r.facts.iter().map(|f| (f.name.as_str(), f.value)).collect::<Vec<_>>());
    println!("unchecked: {:?}; who unchecked {}; other profiles {}", r.unchecked.iter().map(|u| (u.kind.as_str(), u.count)).collect::<Vec<_>>(), r.who_unchecked.len(), r.other_profiles);
    assert!(r.roots.len() >= 5, "the real roots exist");
    assert!(r.elapsed_ms < 60_000, "the deadline is 60 s");
}

/// Read-only gate of roadmap 7 (docs/inno.md): every Inno Setup log on this machine parses, and its size, version, `NumRecs`, block count and the
/// `DeleteFile` (0x82) and `DeleteDirOrFiles` (0x81) counts equal the table below, which an independent Python reader of the published format produced on
/// 2026-12-12 (counts only, no names). A log whose size is not in the table (a program updated since) is parsed and printed only. Then each program's
/// `capture_detail`: the tier, the binding, the kept paths and the time.
/// `cargo test --release -p uni-core --test real_system real_system_inno_counts -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_inno_counts() {
    use uni_core::inno;
    // (size, version, NumRecs, blocks, 0x82, 0x81)
    const TABLE: [(u64, i32, u32, u32, u32, u32); 9] = [
        (657_474, 1054, 4_290, 162, 4_061, 162),
        (96_069, 1048, 575, 24, 488, 77),
        (322_995, 1054, 1_401, 79, 1_026, 371),
        (1_926_286, 1055, 10_506, 469, 9_541, 910),
        (19_232, 1054, 133, 5, 89, 8),
        (34_593, 1054, 151, 9, 130, 15),
        (9_949, 1048, 39, 3, 9, 26),
        (19_625_346, 1048, 77_480, 4_788, 58_288, 8_751),
        (3_253, 1054, 17, 1, 7, 6),
    ];
    let env = Env::system().unwrap();
    let (mut logs, mut checked) = (0, 0);
    for a in list_apps(&env, true).unwrap() {
        let Some(launch) = ops::describe(&env, &a.id).ok().and_then(|d| d.launch) else { continue };
        let name = launch.exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !(name.starts_with("unins") && name.ends_with(".exe")) {
            continue;
        }
        let log = launch.exe.with_extension("dat");
        let Ok(f) = std::fs::File::open(&log) else { continue };
        logs += 1;
        let len = f.metadata().unwrap().len();
        let (mut n82, mut n81) = (0u32, 0u32);
        let t = Instant::now();
        let h = inno::read_log(f, len, Instant::now() + std::time::Duration::from_secs(30), |kind, _, _| match kind {
            0x82 => n82 += 1,
            0x81 => n81 += 1,
            _ => {}
        })
        .unwrap_or_else(|e| panic!("{}: {e}", a.display_name));
        let parse_ms = t.elapsed().as_millis();
        let row = TABLE.iter().find(|r| r.0 == len);
        if let Some(r) = row {
            assert_eq!((h.version, h.num_recs, h.blocks, n82, n81), (r.1, r.2, r.3, r.4, r.5), "{}: counts differ from the Python reader", a.display_name);
            checked += 1;
        }
        let t = Instant::now();
        let cap = inno::capture_detail(&env, &a, &launch);
        let cap_ms = t.elapsed().as_millis();
        match cap {
            Ok((m, tier, listed)) => println!("{} [{len} bytes, v{}, {} recs, in table {}]: parse {parse_ms} ms, capture {cap_ms} ms, tier {tier:?}, {listed} clean paths outside the folder, {} kept", a.display_name, h.version, h.num_recs, row.is_some(), m.paths.len()),
            Err(e) => println!("{} [{len} bytes]: parse {parse_ms} ms, no manifest: {e}", a.display_name),
        }
    }
    println!("{logs} logs, {checked} checked against the table");
}

/// Roadmap 13a, read only: how many Start Menu, desktop and pinned links the machine has, how many carry an ID, and what the lazy shared-ID walk costs
/// (the plan's gate: at most +100 ms; `links_into` alone takes about 60 ms for 155 links).
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_aumids() {
    let env = Env::system().unwrap();
    let t = Instant::now();
    let links = uni_core::usage::live_links(&env);
    let ms = t.elapsed().as_millis();
    let ids = links.iter().filter(|l| l.id.is_some()).count();
    println!("{} links, {ids} with an explicit ID, {} without a readable target; live_links {ms} ms", links.len(), links.iter().filter(|l| l.target.is_none()).count());
    for p in [&env.tile_props, &env.feature_usage, &env.notify_settings, &env.aumid_classes] {
        println!("{}: {} subkeys", p.display(), uni_core::registry::capture(p).map(|n| n.keys.len()).unwrap_or(0));
    }
    assert!(ms < 1000, "{ms} ms");
}

/// Roadmap 13b, read only (docs/mentions.md): the registry search on the real machine for every program with a confirmed install folder, as the preview
/// plan sees it (the program is still installed, so its live registrations are all there). Prints counts and milliseconds, never a name. The walk must
/// not follow registry links (about 460,000 HKLM keys when it does), must hold no mappable `WOW6432Node` in a shown HKLM path, and must repeat no row.
/// `cargo test --release -p uni-core --test real_system real_system_mentions -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_mentions() {
    use std::collections::HashSet;
    use uni_core::mentions::{self, MentionGroup as G};
    use uni_core::model::{DirStatus, Hive, View};
    use uni_core::{references, registry};
    let mut machine_checks = 0;
    let env = Env::system().unwrap();
    let no = std::sync::atomic::AtomicBool::new(false);
    let apps = list_apps(&env, false).unwrap();
    let (mut programs, mut total_ms, mut worst_ms, mut hits) = (0u32, 0u128, 0u128, [0usize; 4]);
    let (mut keys, mut links, mut denied) = (0u64, 0u32, 0u32);
    for a in &apps {
        let Ok(plan) = ops::preview(&env, &a.id) else { continue };
        if !matches!(plan.install_dir_status, DirStatus::Confirmed {}) {
            continue;
        }
        assert!(plan.mention_ids.is_none() && plan.mentions_cut.is_none(), "read-only previews never integrate registry records");
        let m = mentions::for_app(&env, &a.id, &no).unwrap();
        let n = |g: G| m.found.iter().filter(|r| r.group == g).count();
        let s = &m.skipped;
        println!(
            "{} MENTIONS {} {} {} {} {} {} {} {} {} {} {:?} {}",
            programs,
            n(G::Program),
            n(G::Installer),
            n(G::Windows),
            n(G::Other),
            s.offered,
            s.targeted,
            s.installer,
            s.nested,
            m.denied,
            m.vanished,
            m.cut,
            m.ms
        );
        let unique: HashSet<_> = m.found.iter().map(|r| (r.key.hive == Hive::Hklm, r.key.view == View::V32, r.key.path.to_lowercase(), r.value.clone(), format!("{:?}", r.at))).collect();
        assert_eq!(unique.len(), m.found.len(), "a row is repeated: a key was walked twice");
        for r in m.found.iter().filter(|r| r.key.hive == Hive::Hklm) {
            if matches!(r.offered.as_str(), "yes" | "waits") {
                let owner = registry::open(&r.key, winreg::enums::KEY_READ).and_then(|k| registry::key_owner(&k));
                assert!(references::owner_block(owner).is_none(), "an eligible HKLM record has a protected or unreadable owner");
                machine_checks += 1;
            }
            let p = r.key.path.to_lowercase();
            assert!(!p.starts_with(r"software\wow6432node\") && !REDIRECTED.iter().any(|x| p.starts_with(&format!(r"software\classes\wow6432node\{x}\"))), "an unmapped WOW6432Node path: {p}");
        }
        programs += 1;
        total_ms += m.ms as u128;
        worst_ms = worst_ms.max(m.ms as u128);
        (keys, links, denied) = (m.keys.max(keys), m.links.max(links), m.denied.max(denied));
        for (i, g) in [G::Program, G::Installer, G::Windows, G::Other].into_iter().enumerate() {
            hits[i] += n(g);
        }
        assert_eq!(m.cut, None, "the deadline or a cap fired");
    }
    println!("Verified {machine_checks} eligible machine records");
    println!("TOTAL {programs} programs; program {} installer {} windows {} other {}; mean {} ms, worst {worst_ms} ms; keys {keys}, links {links}, denied keys {denied}", hits[0], hits[1], hits[2], hits[3], total_ms / programs.max(1) as u128);
    assert!(links >= 1 || programs == 0, "HKLM has registry links, and they are counted, not walked");
    assert!(keys < 300_000, "{keys} keys: a link was followed");
}

/// Read only (KEY_READ, nothing is written): every registry place `Env` holds, and the Classes places in both views, pass the check a registry write applies
/// (the handle's own name lies in the hive that was asked for, `registry::check_hive`). A place that is not on this machine is skipped and counted; any other
/// failure, a refusal included, fails the test. Run: `cargo test -p uni-core --test real_system real_system_registry_hives -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real registry"]
fn real_system_registry_hives() {
    use std::io::ErrorKind;
    use uni_core::model::{Hive, RegPath, View};
    use uni_core::registry;
    let env = Env::system().unwrap();
    let mut places: Vec<RegPath> = vec![];
    places.extend(env.uninstall_roots.iter().chain(&env.run_roots).chain(&env.autoruns).chain(&env.ifeo).chain(&env.winlogon).chain(&env.appinit).chain(&env.app_compat).cloned());
    places.extend(env.app_paths_roots.iter().chain(&env.software_roots).chain(&env.shared_dlls).chain(&env.classes).chain(&env.clsid).chain(&env.firewall_policy).chain(&env.installer_products).cloned());
    places.extend(env.orphans.env_vars.iter().chain(&env.orphans.installer_deps).chain(env.mention_roots.iter().map(|r| &r.key)).cloned());
    places.extend(env.startup.keys.iter().flat_map(|k| std::iter::once(k.key.clone()).chain(k.approved.clone())));
    places.extend([&env.installer_data, &env.services, &env.profile_list, &env.firewall_rules, &env.provisioned, &env.event_log, &env.package_repo, &env.mui_cache, &env.user_assist].map(Clone::clone));
    places.extend([&env.tile_props, &env.feature_usage, &env.notify_settings, &env.aumid_classes, &env.steam, &env.pending_renames, &env.menu.classes, &env.menu.marker, &env.startup.packages].map(Clone::clone));
    places.extend([&env.orphans.installer_folders, &env.orphans.current_version].map(Clone::clone));
    // the places a removal of a registry record would write: both views of both Classes roots, and the registration places below them
    for (hive, root) in [(Hive::Hkcu, r"Software\Classes"), (Hive::Hklm, r"SOFTWARE\Classes")] {
        for view in [View::V64, View::V32] {
            for sub in ["", r"\TypeLib", r"\Applications", r"\CLSID", r"\*\shell", r"\Directory\shell", r"\Folder\shell", r"\AllFilesystemObjects\shell"] {
                places.push(RegPath::new(hive, view, format!("{root}{sub}")));
            }
        }
    }
    for hive in [Hive::Hkcu, Hive::Hklm] {
        for view in [View::V64, View::V32] {
            places.push(RegPath::new(hive, view, ""));
            places.push(RegPath::new(hive, view, "Software"));
        }
    }
    places.push(RegPath::new(Hive::Hkcu, View::V64, "Environment"));
    places.push(RegPath::new(Hive::Hklm, View::V64, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"));
    let (mut passed, mut skipped, mut refused) = (0, 0, vec![]);
    for p in &places {
        match registry::check_hive(p) {
            Ok(()) => passed += 1,
            Err(e) if e.kind() == ErrorKind::NotFound => skipped += 1,
            Err(e) => refused.push(format!("{:?} {:?} {}: {e}", p.hive, p.view, p.path)),
        }
    }
    println!("{} places: {passed} pass the hive check, {skipped} not on this machine, {} refused", places.len(), refused.len());
    for r in &refused {
        println!("REFUSED {r}");
    }
    assert!(refused.is_empty(), "{refused:?}");
    assert!(passed > 40, "{passed} places passed: the list did not reach the real keys");
}

const REDIRECTED: [&str; 5] = ["clsid", "directshow", "interface", "media type", "mediafoundation"];

/// Read-only and unelevated: the documented sources of the components page (WMI features, hot fixes, the update history), with timings. Writes nothing.
#[test]
#[ignore = "reads the real WMI and Windows Update history"]
fn real_system_components() {
    let t = Instant::now();
    let l = uni_core::wincomp::read::list();
    println!("{} features, {} updates, errors {:?}, {} ms", l.features.len(), l.updates.len(), l.errors, t.elapsed().as_millis());
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert!(!l.features.is_empty());
    assert!(l.features.iter().all(|f| uni_core::wincomp::valid_name(&f.name)), "a real feature name outside the accepted set");
    for u in l.updates.iter().take(5) {
        println!("{} | {}", u.kb.as_deref().unwrap_or("-"), u.title);
    }
}

/// Read-only: the location rule (docs/portable.md) for the installed exe and for the repository's build output, printed. The installed copy must be Private.
#[test]
#[ignore = "reads the real file system permissions"]
fn real_system_location() {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
    let exe = local.join("Uniinstaller").join("uniinstaller.exe");
    if !exe.is_file() {
        println!("no installed copy at {}: skipped", exe.display());
        return;
    }
    let l = uni_core::portable::location(&exe);
    println!("{}: {l:?}", exe.display());
    assert_eq!(l, uni_core::portable::Location::Private);
}

/// Roadmap 3l, S0a, read only: a hostile "friend's log" names every first- and second-level folder of the user's AppData roots, `Local\Programs`, the user Start Menu
/// Programs and every HKCU Software key. For every listed registry program, how many of those rows would survive a test-local approximation of the blocks (other
/// programs' install folders and names, the publisher's folder, the chain rule, reserved names) with and without rule T (created no earlier than the program's folder
/// minus 10 minutes). `docs/shared-logs.md` holds the numbers; S0b repeats it through the product (`real_system_shared_hostile_product`).
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_shared_hostile() {
    use std::time::{Duration, SystemTime};
    use uni_core::scan::{name_variants, publisher_variants};
    let env = Env::system().unwrap();
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let apps = uni_core::inventory::list_programs(&env, false).unwrap();
    let mut names: Vec<(usize, Vec<String>)> = apps.iter().enumerate().map(|(i, a)| (i, name_variants(&a.display_name).iter().map(|n| squash(n)).filter(|n| !n.is_empty()).collect())).collect();
    names.sort();
    let named = |k: &str| env.folders.named.get(k).cloned();
    // (root label, folder, protected first components)
    let roots: Vec<(&str, PathBuf, &[&str])> = [
        ("roaming", "RoamingAppData", &["microsoft"][..]),
        ("local", "LocalAppData", &["microsoft", "packages", "temp", "programs"][..]),
        ("locallow", "LocalAppDataLow", &["microsoft"][..]),
        ("userPrograms", "UserProgramFiles", &[][..]),
        ("startMenu", "Programs", &[][..]),
    ]
    .iter()
    .filter_map(|(l, k, p)| named(k).map(|d| (*l, d, *p)))
    .collect();
    let list = |d: &std::path::Path| -> Vec<(String, PathBuf, bool)> {
        std::fs::read_dir(d).map(|rd| rd.flatten().filter_map(|e| {
            use std::os::windows::fs::MetadataExt;
            let md = std::fs::symlink_metadata(e.path()).ok()?;
            (md.file_attributes() & 0x400 == 0).then(|| (e.file_name().to_string_lossy().to_string(), e.path(), md.is_dir()))
        }).collect()).unwrap_or_default()
    };
    // the universe: (label, display, creation time, is_dir, path, depth)
    struct Row { label: &'static str, comps: Vec<String>, created: Option<SystemTime>, key: bool, path: Option<PathBuf>, dir: bool, oldest: Option<SystemTime> }
    let mut universe: Vec<Row> = vec![];
    for (label, dir, prot) in &roots {
        for (n1, p1, d1) in list(dir) {
            if prot.contains(&n1.to_lowercase().as_str()) {
                continue;
            }
            let kids = if d1 { list(&p1) } else { vec![] };
            universe.push(Row { label, comps: vec![n1.clone()], created: std::fs::metadata(&p1).and_then(|m| m.created()).ok(), key: false, path: Some(p1.clone()), dir: d1, oldest: None });
            for (n2, p2, d2) in kids {
                universe.push(Row { label, comps: vec![n1.clone(), n2], created: std::fs::metadata(&p2).and_then(|m| m.created()).ok(), key: false, path: Some(p2), dir: d2, oldest: None });
            }
        }
    }
    fn lw(k: &winreg::RegKey) -> Option<SystemTime> {
        let t = k.query_info().ok()?.get_last_write_time_system();
        let (y, m, d) = (i64::from(t.wYear) - i64::from(t.wMonth <= 2), i64::from(t.wMonth), i64::from(t.wDay));
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs((days * 86_400 + i64::from(t.wHour) * 3600 + i64::from(t.wMinute) * 60 + i64::from(t.wSecond)) as u64))
    }
    let sw = env.software_roots.iter().find(|r| r.hive == uni_core::model::Hive::Hkcu).cloned().unwrap();
    let rk = uni_core::registry::open(&sw, winreg::enums::KEY_READ).unwrap();
    let reserved = ["microsoft", "classes", "policies", "wow6432node", "clients", "registeredapplications"];
    for n1 in rk.enum_keys().flatten() {
        if reserved.contains(&n1.to_lowercase().as_str()) {
            continue;
        }
        let Ok(k1) = rk.open_subkey_with_flags(&n1, winreg::enums::KEY_READ) else { continue };
        universe.push(Row { label: "hkcu", comps: vec![n1.clone()], created: lw(&k1), key: true, path: None, dir: true, oldest: None });
        for n2 in k1.enum_keys().flatten() {
            let t = k1.open_subkey_with_flags(&n2, winreg::enums::KEY_READ).ok().and_then(|k| lw(&k));
            universe.push(Row { label: "hkcu", comps: vec![n1.clone(), n2], created: t, key: true, path: None, dir: false, oldest: None });
        }
    }
    // rule C approximation: the oldest creation or modification time of the first 3,000 entries below a folder (a file or an unreadable one: its own time)
    for r in universe.iter_mut().filter(|r| r.path.is_some()) {
        let p = r.path.clone().unwrap();
        let mut oldest = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
        let (mut stack, mut seen) = (vec![p], 0);
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                seen += 1;
                if seen > 3000 {
                    stack.clear();
                    break;
                }
                let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
                for t in [md.created().ok(), md.modified().ok()].into_iter().flatten() {
                    oldest = Some(oldest.map_or(t, |o| o.min(t)));
                }
                if md.is_dir() {
                    stack.push(e.path());
                }
            }
        }
        r.oldest = oldest;
    }
    println!("universe: {} rows", universe.len());
    let margin = Duration::from_secs(600);
    let (mut wo, mut with, mut keys_with, mut paths_with, mut with_c) = (vec![], vec![], vec![], vec![], vec![]);
    let mut worst: Vec<(usize, String)> = vec![];
    for (i, a) in apps.iter().enumerate() {
        let own: Vec<String> = name_variants(&a.display_name).iter().map(|n| squash(n)).filter(|n| !n.is_empty()).collect();
        let pubs: Vec<String> = a.publisher.as_deref().map(publisher_variants).unwrap_or_default().iter().map(|n| squash(n)).filter(|n| !n.is_empty()).collect();
        let others: Vec<&(usize, Vec<String>)> = names.iter().filter(|(j, _)| *j != i).collect();
        let others_dirs: Vec<PathBuf> = apps.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, o)| o.install_location.clone()).collect();
        let since: Option<SystemTime> = a.install_location.as_ref().and_then(|d| std::fs::metadata(d).and_then(|m| m.created()).ok()).map(|t| t.checked_sub(margin).unwrap_or(t));
        let mut n_wo = 0usize;
        let mut n_with = 0usize;
        let (mut nk, mut np, mut nc) = (0usize, 0usize, 0usize);
        for r in &universe {
            let comps: Vec<String> = r.comps.iter().map(|c| squash(c)).collect();
            let leaf = comps.last().unwrap();
            if leaf.is_empty() || pubs.contains(&comps[0]) && comps.len() == 1 {
                continue;
            }
            // chain rule: a depth-1 folder or key that has logged children is skipped unless named like the program
            if r.comps.len() == 1 && r.dir && !own.contains(leaf) && universe.iter().any(|c| c.label == r.label && c.comps.len() == 2 && c.comps[0] == r.comps[0]) {
                continue;
            }
            // claimed by another program: a component is its name, the first component starts with its name (4+ letters)
            let claimed = others.iter().any(|(_, ns)| ns.iter().any(|n| comps.iter().any(|c| c == n) || (comps.len() > 1 && n.chars().count() >= 4 && comps[0].starts_with(n.as_str()))));
            if claimed {
                continue;
            }
            if let Some(p) = &r.path
                && (others_dirs.iter().any(|d| uni_core::paths::same_or_inside(p, d) || uni_core::paths::same_or_inside(d, p)) || a.install_location.as_ref().is_some_and(|d| uni_core::paths::same_or_inside(p, d) || uni_core::paths::same_or_inside(d, p)))
            {
                continue;
            }
            n_wo += 1;
            if since.zip(r.created).is_some_and(|(s, c)| c >= s) {
                n_with += 1;
                if r.key { nk += 1 } else { np += 1 }
                if !r.key && since.zip(r.oldest).is_some_and(|(s, o)| o >= s) {
                    nc += 1;
                }
                if worst.len() < 400 {
                    worst.push((i, format!("{}\\{}", r.label, r.comps.join("\\"))));
                }
            }
        }
        wo.push(n_wo);
        with.push(n_with);
        keys_with.push(nk);
        paths_with.push(np);
        with_c.push(nc);
        println!("{:<40} since {:<5} without T {n_wo:>4}  with T {n_with:>3} (paths {np}, keys {nk}), K+C {nc}", a.display_name.chars().take(40).collect::<String>(), since.is_some());
    }
    let med = |v: &mut Vec<usize>| {
        v.sort();
        v.get(v.len() / 2).copied().unwrap_or(0)
    };
    println!("programs {}: median without T {}, with T {}; max with T {}; over 3 with T: {}; median keys-only drop: paths median {}, keys median {}",
        apps.len(), med(&mut wo.clone()), med(&mut with.clone()), with.iter().max().unwrap_or(&0), with.iter().filter(|n| **n > 3).count(), med(&mut paths_with.clone()), med(&mut keys_with.clone()));
    println!("rules K and C together (no keys; no entry older than the program's folder minus 10 min): median {}, max {}, over 3: {}, programs with a time: {}", med(&mut with_c.clone()), with_c.iter().max().unwrap_or(&0), with_c.iter().filter(|n| **n > 3).count(), with.iter().filter(|n| **n > 0).count());
    let mut by_row: HashMap<String, usize> = HashMap::new();
    for (_, r) in &worst {
        *by_row.entry(r.clone()).or_default() += 1;
    }
    let mut top: Vec<_> = by_row.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("rows that survive for the most programs (up to 400 samples): {:?}", &top[..top.len().min(25)]);
}

/// Read-only: the programs `NoRemove` hides (docs/hidden-programs.md). An entry with both `NoRemove` and `SystemComponent` counts as `SystemComponent`,
/// so these are the ones that left the main list because of `NoRemove` (Microsoft Edge on the owner's machine).
#[test]
#[ignore = "reads the real registry"]
fn real_system_no_remove() {
    use uni_core::model::HiddenReason;
    let env = Env::system().unwrap();
    let hidden: Vec<_> = list_apps(&env, true).unwrap().into_iter().filter(|a| a.hidden == Some(HiddenReason::NoRemove)).collect();
    println!("{} programs hidden as NoRemove (they were visible before)", hidden.len());
    for a in &hidden {
        println!("  {} {}", a.id, a.display_name);
    }
}

/// Read-only (roadmap 14 round 3, U1): the programs whose uninstaller file is gone for no other reason (`ops::uninstallers_gone`), with the path, and how many
/// listed programs name an uninstaller on each drive. Expected on the owner's machine (2026-12-14): LM Studio and the Silent Hill 2 mod.
#[test]
#[ignore = "reads the real registry and file system"]
fn real_system_uninstallers_gone() {
    let env = Env::system().unwrap();
    let all = uni_core::inventory::list_programs(&env, true).unwrap();
    let gone = ops::uninstallers_gone(&env, &all);
    println!("{} of {} programs have a gone uninstaller:", gone.len(), all.len());
    for (id, p) in &gone {
        let name = all.iter().find(|a| a.id == *id).map_or("?", |a| a.display_name.as_str());
        let d = ops::describe(&env, id).unwrap();
        println!("  {id} | {name} | {} | describe agrees: {} | folder present: {:?}", p.display(), d.uninstaller_gone.as_deref() == Some(p.as_path()), all.iter().find(|a| a.id == *id).and_then(|a| a.install_location.as_ref()).map(|l| l.exists()));
        assert_eq!(d.uninstaller_gone.as_deref(), Some(p.as_path()));
    }
}
