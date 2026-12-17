#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Restore points before an uninstall, on the sandbox's fake backend (docs/restore-point.md). Nothing here reaches Windows' System Restore: a test never
//! calls the real backend, which a debug build refuses in any case.
mod common;
use common::Fixture;
use std::fs;
use std::time::{Duration, Instant};
use uni_core::model::*;
use uni_core::sandbox::{self, STORE_NOTES_FAMILY};
use uni_core::{msix, ops, registry, restore_point as rp};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";
const SUITE: &str = "HKCU64:SandboxSuite";
const WAIT: Duration = Duration::from_millis(200);

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn mode(f: &Fixture, m: &str) {
    fs::write(f.root.join("restore-point-mode"), m).unwrap();
}

/// The fake's list of points made.
fn made(f: &Fixture) -> Vec<serde_json::Value> {
    fs::read(f.root.join("restore-points.json")).ok().map(|b| serde_json::from_slice(&b).unwrap()).unwrap_or_default()
}

/// A fixture with the rate limit not in the way: each case that needs a fresh process state uses its own fixture (the state is per store).
fn make(f: &Fixture, list: &[&str]) -> uni_core::Result<RestorePoint> {
    rp::create(&f.env, &ids(list), WAIT)
}

#[test]
fn every_mode_gives_its_outcome() {
    let cases: [(&str, PointOutcome, Option<u32>); 6] = [
        ("", PointOutcome::Created, None),
        ("created\r\n", PointOutcome::Created, None),
        ("off", PointOutcome::Off, None),
        ("unavailable", PointOutcome::Unavailable, None),
        ("needsRights", PointOutcome::NeedsRights, None),
        ("failed:1460", PointOutcome::Failed, Some(1460)),
    ];
    for (m, outcome, code) in cases {
        let f = Fixture::new();
        mode(&f, m);
        let p = make(&f, &[NOTES]).unwrap();
        assert_eq!((p.outcome, p.code, p.reused), (outcome, code, false), "{m:?}");
        assert_eq!(p.seq.is_some(), outcome == PointOutcome::Created, "{m:?}");
        assert_eq!(made(&f).len(), usize::from(outcome == PointOutcome::Created), "{m:?}");
    }
    // a bad mode is an error, not an outcome
    let f = Fixture::new();
    mode(&f, "failed:x");
    assert!(make(&f, &[NOTES]).is_err());
}

#[test]
fn sequence_increments_and_a_skip_returns_the_previous_point() {
    let f = Fixture::new();
    let a = make(&f, &[NOTES]).unwrap();
    assert_eq!((a.outcome, a.seq), (PointOutcome::Created, Some(1)));
    // the rate limit is per store, so the next number is seen from another store that holds the same list
    let g = Fixture::new();
    fs::copy(f.root.join("restore-points.json"), g.root.join("restore-points.json")).unwrap();
    let b = make(&g, &[NOTES]).unwrap();
    assert_eq!(b.seq, Some(2), "the next number");
    let h = Fixture::new();
    fs::copy(g.root.join("restore-points.json"), h.root.join("restore-points.json")).unwrap();
    mode(&h, "skipped");
    let s = make(&h, &[NOTES]).unwrap();
    assert_eq!((s.outcome, s.seq, s.reused), (PointOutcome::Skipped, Some(2), false), "Windows answered with the earlier point");
    assert_eq!(s.at_ms, made(&h)[1]["atMs"].as_u64(), "and its time");
    assert_eq!(made(&h).len(), 2, "no new point");
    // a skip with nothing made before has no number
    let e = Fixture::new();
    mode(&e, "skipped");
    assert_eq!(make(&e, &[NOTES]).unwrap().seq, None);
    // everything stays under the sandbox root
    assert!(made(&f)[0]["description"].as_str().unwrap().starts_with("Uniinstaller: Sandbox Notes"));
}

#[test]
fn the_rate_limit_gives_the_point_again() {
    let f = Fixture::new();
    let a = make(&f, &[NOTES]).unwrap();
    assert_eq!(a.outcome, PointOutcome::Created);
    let b = make(&f, &[SUITE]).unwrap();
    assert_eq!((b.outcome, b.reused, b.seq, b.at_ms), (PointOutcome::Skipped, true, a.seq, a.at_ms), "the same point, said so");
    assert_eq!(made(&f).len(), 1, "no second snapshot");
    // a failed request does not count: no snapshot was made
    let g = Fixture::new();
    mode(&g, "failed:112");
    assert_eq!(make(&g, &[NOTES]).unwrap().outcome, PointOutcome::Failed);
    mode(&g, "created");
    assert_eq!(make(&g, &[NOTES]).unwrap().outcome, PointOutcome::Created);
}

#[test]
fn a_hung_point_times_out_and_blocks_a_second_snapshot() {
    let f = Fixture::new();
    let hold = fs::File::create(f.root.join("restore-point-hold")).unwrap();
    hold.lock().unwrap();
    mode(&f, "hang");
    let t = Instant::now();
    let p = make(&f, &[NOTES]).unwrap();
    assert_eq!(p.outcome, PointOutcome::TimedOut);
    assert!(t.elapsed() < Duration::from_millis(450), "the wait is bounded by the parameter: {:?}", t.elapsed());
    // the operations lock is free again: a begin goes through
    assert!(ops::begin(&f.env, NOTES, false).is_ok());
    // a second request while the first still runs is TimedOut at once and makes nothing
    mode(&f, "created");
    let t = Instant::now();
    assert_eq!(make(&f, &[SUITE]).unwrap().outcome, PointOutcome::TimedOut);
    assert!(t.elapsed() < Duration::from_millis(150));
    assert!(made(&f).is_empty());
    // Let the first worker end. The next request must create one point.
    drop(hold);
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(make(&f, &[SUITE]).unwrap().outcome, PointOutcome::Created);
    assert_eq!(made(&f).len(), 1);
}

#[test]
fn refusals_make_nothing() {
    let f = Fixture::new();
    // an id that does not describe
    assert!(make(&f, &["HKCU64:NoSuchProgram"]).is_err());
    assert!(make(&f, &[NOTES, "HKCU64:NoSuchProgram"]).is_err(), "one unknown id refuses the whole list");
    assert_eq!(make(&f, &[]).unwrap_err().0, rp::NO_TARGET);
    // Uniinstaller itself
    let k = registry::create(&f.env.uninstall_roots[0].child("SandboxSelf"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "DisplayName", "Sandbox Self", false).unwrap();
    registry::set_string(&k, "UninstallString", "cmd /c exit 0", false).unwrap();
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    registry::set_string(&k, "InstallLocation", &exe_dir.to_string_lossy(), false).unwrap();
    assert_eq!(make(&f, &[NOTES, "HKCU64:SandboxSelf"]).unwrap_err().0, ops::SELF);
    // a list of Store packages only: Windows removes them and a point does not bring them back
    sandbox::seed_packages(&f.env).unwrap();
    let pkg = msix::app_id(STORE_NOTES_FAMILY);
    assert_eq!(make(&f, &[&pkg]).unwrap_err().0, rp::ONLY_PACKAGES);
    assert!(made(&f).is_empty(), "no refusal made a point");
    // a mixed list is fine, and the first program names the point
    let p = make(&f, &[&pkg, NOTES]).unwrap();
    assert_eq!(p.outcome, PointOutcome::Created);
    let d = made(&f)[0]["description"].as_str().unwrap().to_string();
    assert!(d.ends_with(" +1"), "{d}");
}

#[test]
fn the_point_is_noted_on_the_operation_once() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    assert!(op.restore_point.is_none());
    let p = make(&f, &[NOTES]).unwrap();
    let noted = ops::note_restore_point(&f.env, &op.id, &p).unwrap();
    assert_eq!(noted.restore_point.as_ref(), Some(&p));
    assert_eq!(ops::load(&f.env, &op.id).unwrap().restore_point, Some(p.clone()), "saved");
    let other = RestorePoint::of(PointOutcome::Off, 1);
    assert_eq!(ops::note_restore_point(&f.env, &op.id, &other).unwrap().restore_point, Some(p), "never overwritten");
    assert!(ops::note_restore_point(&f.env, "op-1/../x", &other).is_err());
    assert!(ops::note_restore_point(&f.env, "op-99", &other).is_err(), "an operation that does not exist");
}

#[test]
fn stored_format() {
    let f = Fixture::new();
    let op = ops::begin(&f.env, NOTES, false).unwrap();
    let path = f.env.data_dir.join("operations").join(&op.id).join("manifest.json");
    let before = fs::read(&path).unwrap();
    assert!(!String::from_utf8_lossy(&before).contains("restorePoint"), "absent when not asked, so manifests stay byte-identical");
    ops::save(&f.env, &ops::load(&f.env, &op.id).unwrap()).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before, "a manifest without the field re-serialises byte-identical");
    // with the field: round trip, and only the fields that are set are written
    let mut p = RestorePoint::of(PointOutcome::Created, 7);
    (p.seq, p.at_ms, p.end_code, p.com_code) = (Some(3), Some(9), Some(5), Some(-2_147_024_891));
    let mut o = ops::load(&f.env, &op.id).unwrap();
    o.restore_point = Some(p.clone());
    ops::save(&f.env, &o).unwrap();
    assert_eq!(ops::load(&f.env, &op.id).unwrap().restore_point, Some(p));
    let v: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let rpv = &v["restorePoint"];
    assert_eq!((rpv["outcome"].as_str(), rpv["seq"].as_u64(), rpv["askedMs"].as_u64()), (Some("created"), Some(3), Some(7)));
    assert!(rpv.get("code").is_none() && rpv.get("reused").is_none(), "unset fields are not written: {rpv}");
    // an outcome a later build adds loads as Unknown, and the operation still loads
    let mut v = v;
    v["restorePoint"]["outcome"] = "somethingNew".into();
    fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(ops::load(&f.env, &op.id).unwrap().restore_point.unwrap().outcome, PointOutcome::Unknown);
}
