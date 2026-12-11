//! Settings files, one per store (docs/backups.md "Settings file"): `<store data folder>\settings.json`. Today it holds one section,
//! `backups`: whether the start-up sweep deletes old backups and after how many days. Read by every build that knows it, ignored by older ones.
//!
//! Rules that never change: a file that cannot be read means "off" (fail closed); the two stores merge to the safer value (`effective`), so a
//! file of one store can only delay or stop a deletion in the other, never bring it forward; a less safe write needs `confirmed`.
use crate::env::Env;
use crate::{Error, Result, now_ms, ops};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

/// The shortest period the core takes (a hand edit or a later build); the GUI offers 30 and more.
pub const DAYS_FLOOR: u32 = 7;
pub const DAYS_CEIL: u32 = 3650;
pub const DAYS_DEFAULT: u32 = 90;
/// Largest file read. A bigger one is not ours.
const MAX_BYTES: u64 = 64 * 1024;
/// `changedMs` above this would be rounded by JavaScript, so the compare-and-set could never match.
const MAX_MS: u64 = 1 << 53;

pub const SETTINGS_DAYS: &str = "the period must be between 7 and 3650 days";
pub const SETTINGS_CONFIRM: &str = "a shorter period or turning automatic deletion on needs a confirmation";
pub const SETTINGS_CHANGED: &str = "the settings changed since they were shown; look at them again";
pub const SETTINGS_BUSY: &str = "another Uniinstaller window is saving the settings; try again";

/// The `backups` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backups {
    pub auto_delete: bool,
    pub days: u32,
    /// When this store's section was last written: used only by the compare-and-set of `set`, never to merge the two stores.
    pub changed_ms: u64,
}

pub const DEFAULT: Backups = Backups { auto_delete: true, days: DAYS_DEFAULT, changed_ms: 0 };
/// What an unreadable file stands for.
const OFF: Backups = Backups { auto_delete: false, days: DAYS_DEFAULT, changed_ms: 0 };

/// Why a file was not used. A fixed code: the GUI never gets serde's text, which would echo the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    Parse,
    Type,
    Size,
    Link,
    Io,
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    Missing,
    Ok(Backups),
    Corrupt(Why),
}

/// Which store of this window a request is about (the Tauri command's argument).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Store {
    Own,
    Other,
}

fn path(env: &Env) -> PathBuf {
    env.data_dir.join("settings.json")
}

/// The file's text; `Ok(None)` when it does not exist. Opened as itself (a link is not followed), with the default share mode so that a writer's
/// rename over it never fails because a reader has it open; it must be a plain file with one hard link (an elevated reader is never pointed at
/// an admin-only file through a link) of at most 64 KB.
fn fetch(env: &Env) -> std::result::Result<Option<String>, Why> {
    use crate::paths::CapErr;
    let bytes = match crate::paths::read_capped(&path(env), MAX_BYTES) {
        Ok(b) => b,
        Err(CapErr::NotFound) => return Ok(None),
        Err(CapErr::Io) => return Err(Why::Io),
        Err(CapErr::Link) => return Err(Why::Link),
        Err(CapErr::TooLarge) => return Err(Why::Size),
    };
    String::from_utf8(bytes).map(Some).map_err(|_| Why::Parse)
}

fn parse(text: &str) -> std::result::Result<(Backups, Map<String, Value>), Why> {
    let Value::Object(doc) = serde_json::from_str::<Value>(text).map_err(|_| Why::Parse)? else { return Err(Why::Type) };
    let mut b = DEFAULT;
    match doc.get("backups") {
        None => {}
        Some(Value::Object(s)) => {
            if let Some(v) = s.get("autoDelete") {
                b.auto_delete = v.as_bool().ok_or(Why::Type)?;
            }
            if let Some(v) = s.get("days") {
                // an integer of any size is clamped; a float, a string or a negative number is not ours
                b.days = v.as_u64().ok_or(Why::Type)?.clamp(u64::from(DAYS_FLOOR), u64::from(DAYS_CEIL)) as u32;
            }
            if let Some(v) = s.get("changedMs") {
                b.changed_ms = v.as_u64().ok_or(Why::Type)?;
                if b.changed_ms > MAX_MS {
                    return Err(Why::Clock);
                }
            }
        }
        Some(_) => return Err(Why::Type),
    }
    Ok((b, doc))
}

/// This store's settings file as it is now.
pub fn read(env: &Env) -> Read {
    match fetch(env) {
        Ok(None) => Read::Missing,
        Ok(Some(text)) => parse(&text).map_or_else(Read::Corrupt, |(b, _)| Read::Ok(b)),
        Err(w) => Read::Corrupt(w),
    }
}

/// How safe a setting is for the backups, as a total order: off keeps everything, then the longer the period the safer.
pub fn rank(b: &Backups) -> u32 {
    if b.auto_delete { b.days } else { u32::MAX }
}

/// The one with the higher rank (a tie: `a`).
pub fn safer(a: &Backups, b: &Backups) -> Backups {
    if rank(b) > rank(a) { *b } else { *a }
}

/// Whether going from `cur` to `want` deletes sooner: automatic deletion on, or a shorter period while on.
pub fn less_safe(cur: &Backups, want: &Backups) -> bool {
    rank(want) < rank(cur)
}

/// What the file stands for on its own: no file is the default, a file that cannot be read is off.
pub fn value(r: &Read) -> Backups {
    match r {
        Read::Missing => DEFAULT,
        Read::Ok(b) => *b,
        Read::Corrupt(_) => OFF,
    }
}

/// What the sweep of the store `own` uses: the safer of its own file and the other store's. A missing file of the other store has no opinion
/// (most people never have one); an unreadable one is off. `safer` is a maximum over a total order, so it is monotone in each argument: a file
/// that gets safer never makes any store's value less safe, and the other store's file can only keep backups longer here, never shorter.
// shortcut: the safer store wins, so a shorter period or turning deletion on takes effect only when both files allow it (a normal window with
// the helper writes both; an elevated window cannot write the user store's file); upgrade: sync the protected file when rights are granted.
pub fn effective(own: &Read, other: Option<&Read>) -> Backups {
    let own = value(own);
    match other {
        None | Some(Read::Missing) => own,
        Some(o) => safer(&own, &value(o)),
    }
}

/// The ticket of the settings lock: held until dropped.
fn hold(env: &Env) -> Result<fs::File> {
    fs::create_dir_all(&env.data_dir)?;
    ops::hold_lock_file(&env.data_dir.join("settings.lock"), SETTINGS_BUSY)
}

/// Writes this store's `backups` section. `seen_ms` is the `changedMs` the caller saw (0 when the file was missing or unreadable); a change in
/// between is `SETTINGS_CHANGED`. A less safe value than the file now holds needs `confirmed` (`SETTINGS_CONFIRM`); with the monotone merge in
/// `effective` that one check is exact for both stores. Unknown top-level fields of the file are kept.
// shortcut: older builds ignore settings.json and delete after 90 days, so a downgrade with "off" or "365" set deletes sooner; upgrade: none
// is possible for builds already out, the release notes say so.
pub fn set(env: &Env, seen_ms: u64, auto_delete: bool, days: u32, confirmed: bool) -> Result<Backups> {
    ops::guard(env)?;
    if !(DAYS_FLOOR..=DAYS_CEIL).contains(&days) {
        return Err(Error(SETTINGS_DAYS.into()));
    }
    let _lock = hold(env)?;
    let (cur, mut doc) = match fetch(env) {
        Ok(None) => (Read::Missing, Map::new()),
        Ok(Some(text)) => match parse(&text) {
            Ok((b, doc)) => (Read::Ok(b), doc),
            Err(w) => (Read::Corrupt(w), serde_json::from_str::<Map<String, Value>>(&text).unwrap_or_default()),
        },
        Err(w) => (Read::Corrupt(w), Map::new()),
    };
    let stored = if let Read::Ok(b) = cur { b.changed_ms } else { 0 };
    if stored != seen_ms {
        return Err(Error(SETTINGS_CHANGED.into()));
    }
    let want = Backups { auto_delete, days, changed_ms: now_ms().max(stored.saturating_add(1)) };
    if less_safe(&value(&cur), &want) && !confirmed {
        return Err(Error(SETTINGS_CONFIRM.into()));
    }
    doc.insert("backups".into(), serde_json::to_value(want)?);
    write_doc(env, &doc)?;
    Ok(want)
}

fn write_doc(env: &Env, doc: &Map<String, Value>) -> Result<()> {
    let (file, tmp) = (path(env), env.data_dir.join("settings.json.tmp"));
    let mut f = fs::File::create(&tmp)?;
    f.write_all(serde_json::to_string_pretty(doc)?.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, file)?;
    Ok(())
}

/// Whether the program list reads winget's data at start (`winget.autoRead`, docs/package-managers.md): off unless the file of this store says true.
/// A file that cannot be read, or a field of another type, means off. The user's own store holds it; it is never merged with the protected store's.
pub fn winget_auto(env: &Env) -> bool {
    let Ok(Some(text)) = fetch(env) else { return false };
    serde_json::from_str::<Value>(&text).ok().and_then(|d| d.get("winget")?.get("autoRead")?.as_bool()).unwrap_or(false)
}

/// Writes `winget.autoRead` and keeps every other section (the backups' included, even when that one cannot be read). A file that is not a JSON object
/// is replaced only when it cannot be read at all as one: then nothing of it is ours to keep.
pub fn set_winget_auto(env: &Env, on: bool) -> Result<()> {
    ops::guard(env)?;
    let _lock = hold(env)?;
    let mut doc = match fetch(env) {
        Ok(None) => Map::new(),
        Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(m)) => m,
            _ => return Err(Error("the settings file cannot be read; it was left as it is".into())),
        },
        Err(_) => return Err(Error("the settings file cannot be read; it was left as it is".into())),
    };
    let mut w = match doc.remove("winget") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    w.insert("autoRead".into(), Value::Bool(on));
    doc.insert("winget".into(), Value::Object(w));
    write_doc(env, &doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(days: u32) -> Backups {
        Backups { auto_delete: true, days, changed_ms: 0 }
    }
    fn off() -> Backups {
        Backups { auto_delete: false, days: 90, changed_ms: 0 }
    }
    /// A store folder inside a sandbox environment (the file lives in `data_dir`).
    fn store(t: &tempfile::TempDir, tag: &str, dir: &str) -> Env {
        let mut e = Env::sandbox(t.path(), tag);
        e.data_dir = t.path().join(dir);
        std::fs::create_dir_all(&e.data_dir).unwrap();
        e
    }
    fn put(e: &Env, text: &str) {
        std::fs::write(path(e), text).unwrap();
    }

    #[test]
    fn winget_auto_keeps_the_other_sections() {
        let t = tempfile::tempdir().unwrap();
        let e = store(&t, "st_winget", "s");
        assert!(!winget_auto(&e), "off by default");
        put(&e, r#"{"backups": {"autoDelete": false, "days": 30, "changedMs": 5}, "future": [1]}"#);
        set_winget_auto(&e, true).unwrap();
        assert!(winget_auto(&e));
        assert_eq!(read(&e), Read::Ok(Backups { auto_delete: false, days: 30, changed_ms: 5 }));
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path(&e)).unwrap()).unwrap();
        assert_eq!(doc["future"], serde_json::json!([1]));
        set_winget_auto(&e, false).unwrap();
        assert!(!winget_auto(&e));
        for bad in ["not json", "[1]", r#"{"winget": {"autoRead": "yes"}}"#] {
            put(&e, bad);
            assert!(!winget_auto(&e), "{bad}");
        }
        put(&e, "not json");
        assert!(set_winget_auto(&e, true).is_err());
        assert_eq!(std::fs::read_to_string(path(&e)).unwrap(), "not json", "an unreadable file is left alone");
    }

    #[test]
    fn rank_and_less_safe() {
        assert_eq!(rank(&off()), u32::MAX);
        assert_eq!(rank(&on(30)), 30);
        assert!(rank(&off()) > rank(&on(3650)));
        assert!(less_safe(&on(90), &on(30)));
        assert!(!less_safe(&on(30), &on(90)));
        assert!(!less_safe(&on(90), &on(90)), "equal is not less safe");
        assert!(less_safe(&off(), &on(3650)), "turning deletion on is less safe than any period");
        assert!(!less_safe(&on(30), &off()));
        assert!(!less_safe(&off(), &off()));
        assert_eq!(safer(&on(30), &on(90)), on(90));
        assert_eq!(safer(&on(90), &off()), off());
        let (a, b) = (Backups { changed_ms: 1, ..on(90) }, Backups { changed_ms: 2, ..on(90) });
        assert_eq!(safer(&a, &b), a, "a tie keeps the first");
    }

    #[test]
    fn effective_table() {
        let others = [None, Some(Read::Missing), Some(Read::Ok(off())), Some(Read::Ok(on(30))), Some(Read::Ok(on(90))), Some(Read::Ok(on(365))), Some(Read::Corrupt(Why::Parse))];
        let owns = [Read::Missing, Read::Ok(off()), Read::Ok(on(30)), Read::Ok(on(365)), Read::Corrupt(Why::Size)];
        // expected rank by hand: own value (Missing 90, Corrupt off), other value (None and Missing: no opinion, Corrupt off)
        let own_rank = [90, u32::MAX, 30, 365, u32::MAX];
        let other_rank = [0, 0, u32::MAX, 30, 90, 365, u32::MAX];
        for (o, own) in owns.iter().enumerate() {
            for (p, other) in others.iter().enumerate() {
                let got = effective(own, other.as_ref());
                assert_eq!(rank(&got), own_rank[o].max(other_rank[p]), "own {own:?} other {other:?}");
            }
        }
        assert_eq!(effective(&Read::Corrupt(Why::Io), None), off(), "unreadable means off, not the default");
        assert_eq!(effective(&Read::Missing, Some(&Read::Missing)), DEFAULT, "two missing files are the default");
    }

    #[test]
    fn read_table() {
        let t = tempfile::tempdir().unwrap();
        let e = store(&t, "st_read", "s");
        assert_eq!(read(&e), Read::Missing);
        let mut gone = e.clone();
        gone.data_dir = t.path().join("no-such-folder");
        assert_eq!(read(&gone), Read::Missing, "a missing store folder is a missing file");
        put(&e, "{}");
        assert_eq!(read(&e), Read::Ok(DEFAULT), "no section: the defaults");
        put(&e, r#"{"backups":{"autoDelete":false}}"#);
        assert_eq!(read(&e), Read::Ok(Backups { auto_delete: false, days: 90, changed_ms: 0 }), "a missing field takes its default");
        put(&e, r#"{"backups":{"days":1}}"#);
        assert_eq!(read(&e), Read::Ok(on(7)), "raised to the floor");
        put(&e, r#"{"backups":{"days":99999999999}}"#);
        assert_eq!(read(&e), Read::Ok(on(3650)), "lowered to the ceiling");
        let why = |text: &str| {
            put(&e, text);
            read(&e)
        };
        assert_eq!(why("{ not json"), Read::Corrupt(Why::Parse));
        assert_eq!(why(""), Read::Corrupt(Why::Parse));
        assert_eq!(why("[]"), Read::Corrupt(Why::Type));
        assert_eq!(why(r#"{"backups":5}"#), Read::Corrupt(Why::Type));
        assert_eq!(why(r#"{"backups":{"autoDelete":"yes"}}"#), Read::Corrupt(Why::Type));
        assert_eq!(why(r#"{"backups":{"days":"90"}}"#), Read::Corrupt(Why::Type));
        assert_eq!(why(r#"{"backups":{"days":-1}}"#), Read::Corrupt(Why::Type));
        assert_eq!(why(r#"{"backups":{"days":30.5}}"#), Read::Corrupt(Why::Type));
        assert_eq!(why(r#"{"backups":{"changedMs":9007199254740993}}"#), Read::Corrupt(Why::Clock), "2^53 + 1");
        assert!(matches!(why(r#"{"backups":{"changedMs":9007199254740992}}"#), Read::Ok(_)), "2^53 itself is exact in JavaScript");
        assert_eq!(read(&e), Read::Ok(Backups { changed_ms: 1 << 53, ..DEFAULT }));
        // the reason is a code, never a piece of the file
        let secret = "SECRET-TEXT-OF-THE-FILE";
        let r = why(&format!(r#"{{"backups":{{"days":"{secret}"}}}}"#));
        assert!(!format!("{r:?}").contains(secret) && !serde_json::to_string(&Why::Parse).unwrap().contains(secret));
        // too big
        put(&e, &format!(r#"{{"x":"{}"}}"#, "a".repeat(65 * 1024)));
        assert_eq!(read(&e), Read::Corrupt(Why::Size));
        put(&e, &format!(r#"{{"x":"{}"}}"#, "a".repeat(60 * 1024)));
        assert_eq!(read(&e), Read::Ok(DEFAULT), "60 KB is fine");
        // not UTF-8
        std::fs::write(path(&e), [0xff, 0xfe, b'{', b'}']).unwrap();
        assert_eq!(read(&e), Read::Corrupt(Why::Parse));
        // a folder named settings.json
        std::fs::remove_file(path(&e)).unwrap();
        std::fs::create_dir(path(&e)).unwrap();
        assert!(matches!(read(&e), Read::Corrupt(_)));
        std::fs::remove_dir(path(&e)).unwrap();
        // a second hard link: an elevated reader must not be pointed at an admin-only file through one
        put(&e, r#"{"backups":{"autoDelete":false}}"#);
        let elsewhere = t.path().join("elsewhere.json");
        std::fs::hard_link(path(&e), &elsewhere).unwrap();
        assert_eq!(read(&e), Read::Corrupt(Why::Link));
        std::fs::remove_file(&elsewhere).unwrap();
        assert!(matches!(read(&e), Read::Ok(_)), "one link again");
        // a symbolic link, where this account may make one: opened as itself, so it is refused
        std::fs::remove_file(path(&e)).unwrap();
        std::fs::write(&elsewhere, r#"{"backups":{"autoDelete":false}}"#).unwrap();
        if std::os::windows::fs::symlink_file(&elsewhere, path(&e)).is_ok() {
            assert_eq!(read(&e), Read::Corrupt(Why::Link));
        }
    }

    /// Puts a store's file in one of the states of the grid; returns the `changedMs` a GUI would have seen.
    fn arrange(e: &Env, state: &str) -> u64 {
        let _ = std::fs::remove_file(path(e));
        match state {
            "missing" => 0,
            "corrupt" => {
                put(e, "{ not json");
                0
            }
            _ => {
                let (auto, days) = if state == "off" { (false, 90) } else { (true, state.parse::<u32>().unwrap()) };
                put(e, &format!(r#"{{"backups":{{"autoDelete":{auto},"days":{days},"changedMs":5}}}}"#));
                5
            }
        }
    }

    /// The critic's grid: `set` without `confirmed` succeeds exactly when the own file does not get less safe, and then neither store's
    /// effective value gets less safe. Mutations this catches: `confirmed` checked against an effective value instead of the own file,
    /// a merge that is not monotone ("newer wins"), Corrupt read as the default instead of off, a missing other store read as the default.
    #[test]
    fn set_is_exact_for_both_stores() {
        let t = tempfile::tempdir().unwrap();
        let (own, other) = (store(&t, "st_grid", "own"), store(&t, "st_grid", "other"));
        let states = ["missing", "corrupt", "off", "30", "90", "365"];
        let wants = [(false, 90), (true, 30), (true, 90), (true, 365)];
        let mut ok = 0;
        for o in states {
            for p in states.iter().copied().chain(["none"]) {
                for (auto, days) in wants {
                    let seen = arrange(&own, o);
                    if p != "none" {
                        arrange(&other, p);
                    }
                    let other_before = (p != "none").then(|| read(&other));
                    let (own_before, eff_own_before) = (read(&own), effective(&read(&own), other_before.as_ref()));
                    let eff_other_before = other_before.map(|r| effective(&r, Some(&own_before)));
                    let before = std::fs::read(path(&own)).ok();
                    let want = Backups { auto_delete: auto, days, changed_ms: 0 };
                    let got = set(&own, seen, auto, days, false);
                    let case = format!("own {o} other {p} want {want:?}");
                    assert_eq!(got.is_ok(), !less_safe(&value(&own_before), &want), "{case}");
                    match got {
                        Ok(_) => {
                            ok += 1;
                            let own_after = read(&own);
                            let other_now = (p != "none").then(|| read(&other));
                            assert!(rank(&effective(&own_after, other_now.as_ref())) >= rank(&eff_own_before), "own store got less safe: {case}");
                            if let Some(r) = other_now {
                                assert!(rank(&effective(&r, Some(&own_after))) >= rank(&eff_other_before.unwrap()), "other store got less safe: {case}");
                            }
                        }
                        Err(e) => {
                            assert_eq!(e.0, SETTINGS_CONFIRM, "{case}");
                            assert_eq!(std::fs::read(path(&own)).ok(), before, "a refused write leaves the file byte-identical: {case}");
                        }
                    }
                }
            }
        }
        assert!(ok > 50, "the grid is not vacuous: {ok}");
    }
}
