//! Select and restore individual Environment list entries. The string and its raw suffix
//! (the first NUL and any trailing bytes) are kept separate throughout.
// shortcut: sandbox edits send no WM_SETTINGCHANGE broadcast. Decide how to refresh running
// programs only after the real-machine measurements and a separate release decision.
use super::{Check, Judge, MAX_DATA, local};
use crate::model::{Candidate, EvidenceCode, Group, Hive, Ident, RegPath, RegVal, RestoreStatus, Target, View};
use crate::{references, registry, scan};
use winreg::enums::KEY_READ;

const KEEP: &[&str] = &["path", "pathext", "comspec", "windir", "temp", "tmp", "os", "psmodulepath", "driverdata"];

fn indirect(raw: &str, roots: &[RegPath]) -> Check<bool> {
    let mut percent = raw.match_indices('%').map(|(i, _)| i);
    let Some(mut left) = percent.next() else { return Ok(false) };
    for right in percent {
        let name = &raw[left + 1..right];
        left = right;
        if name.is_empty() {
            continue;
        }
        for root in roots {
            match registry::open(root, KEY_READ).and_then(|k| k.get_raw_value(name).map(|_| ())) {
                Ok(()) => return Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err("unreadable environment"),
            }
        }
    }
    Ok(false)
}

fn split_text(v: &RegVal) -> Check<(String, &[u8])> {
    if v.name.is_empty() || !matches!(v.kind, 1 | 2) || v.data.len() > MAX_DATA {
        return Err("unsupported environment value");
    }
    if !v.data.len().is_multiple_of(2) && !v.data.as_chunks::<2>().0.contains(&[0, 0]) {
        return Err("invalid UTF-16");
    }
    let body: Vec<_> = v.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
    let raw = String::from_utf16(&body).map_err(|_| "invalid UTF-16")?;
    if raw.split(';').any(|p| !p.matches('"').count().is_multiple_of(2)) {
        return Err("unbalanced quotes");
    }
    Ok((raw, &v.data[body.len() * 2..]))
}

fn rebuilt(v: &RegVal, text: &str, suffix: &[u8]) -> RegVal {
    let mut data: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    data.extend_from_slice(suffix);
    RegVal { name: v.name.clone(), kind: v.kind, data }
}

/// None denotes a whole, non-reserved variable. A list always retains its type, even if emptied.
fn edited(v: &RegVal, mut ours: impl FnMut(&str) -> Check<bool>) -> Check<Option<RegVal>> {
    let (raw, suffix) = split_text(v)?;
    let mut keep = Vec::new();
    let mut removed = false;
    for part in raw.split(';') {
        if !part.trim().is_empty() && ours(part)? {
            removed = true;
        } else {
            keep.push(part);
        }
    }
    if !removed {
        return Err("no direct owned entry");
    }
    let name = v.name.to_ascii_lowercase();
    if !raw.contains(';') && name != "path" {
        if KEEP.contains(&name.as_str()) {
            return Err("reserved variable");
        }
        return Ok(None);
    }
    Ok(Some(rebuilt(v, &keep.join(";"), suffix)))
}

/// Difference in original order. A valid edit may only omit complete, nonempty pieces.
/// An empty result can mean one empty piece survived or all nonempty pieces were removed.
fn removed(before: &RegVal, after: &RegVal) -> Option<Vec<String>> {
    if before.name != after.name || before.kind != after.kind {
        return None;
    }
    let (old, old_suffix) = split_text(before).ok()?;
    let (new, new_suffix) = split_text(after).ok()?;
    if old_suffix != new_suffix || (!old.contains(';') && !before.name.eq_ignore_ascii_case("path")) {
        return None;
    }
    let mut kept = new.split(';').peekable();
    if new.is_empty() && !old.split(';').any(str::is_empty) {
        kept.next();
    }
    let mut entries = Vec::new();
    for piece in old.split(';') {
        if kept.next_if_eq(&piece).is_none() {
            if piece.trim().is_empty() {
                return None;
            }
            entries.push(piece.to_owned());
        }
    }
    (kept.next().is_none() && !entries.is_empty()).then_some(entries)
}

/// Display and confirmation only. A trace revert always keeps its own confirmation, even
/// when its name resembles an environment variable. Apply checks the actual live unit.
pub fn list_entries(c: &Candidate) -> Option<Vec<String>> {
    let (Target::RegRevert { key, name, previous }, Ident::Value { val }) = (&c.target, &c.ident) else { return None };
    if c.group != Group::Registry || key.hive != Hive::Hkcu || key.view != View::V64
        || *name != val.name || c.evidence.iter().any(|e| e.code == EvidenceCode::TraceModified)
    {
        return None;
    }
    let base = registry::sandbox_base(&key.path)?;
    let place = key.path[base.len()..].to_ascii_lowercase();
    if !matches!(place.as_str(), r"\envuser" | r"\envmachine") {
        return None;
    }
    removed(val, previous)
}

/// Only restore the whole backup over our own exact edit. Otherwise keep today's order,
/// spelling and suffix, appending each still-missing original entry at most once.
pub(in crate::mentions) fn restore_with(
    key: &RegPath, before: &RegVal, after: &RegVal,
    edit: impl FnOnce(&RegPath, &RegVal, &RegVal) -> std::io::Result<bool>,
) -> (RestoreStatus, Option<String>) {
    use RestoreStatus::*;
    let Some(entries) = removed(before, after) else {
        return (Failed, Some("invalid Environment list backup".into()));
    };
    let conflict = || (Conflict, Some(format!("environment list changed or missing: {}", entries.join(";"))));
    let live = match registry::read_value(key, &before.name) {
        Ok(v) if v.kind == before.kind => v,
        Ok(_) => return conflict(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return conflict(),
        Err(e) => return (Failed, Some(e.to_string())),
    };
    if &live == before {
        return (Restored, None);
    }
    let (new, detail) = if &live == after {
        (before.clone(), None)
    } else {
        let Ok((mut text, suffix)) = split_text(&live) else { return conflict() };
        let mut have: std::collections::HashSet<_> = text.split(';').map(str::to_lowercase).collect();
        for entry in &entries {
            if have.insert(entry.to_lowercase()) {
                if !text.is_empty() {
                    text.push(';');
                }
                text.push_str(entry);
            }
        }
        let new = rebuilt(&live, &text, suffix);
        if new == live {
            return (Restored, None);
        }
        if new.data.len() > MAX_DATA {
            return conflict();
        }
        (new, Some("put at the end of the list".into()))
    };
    match edit(key, &live, &new) {
        Ok(true) => (Restored, detail),
        Ok(false) => conflict(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => conflict(),
        Err(e) => (Failed, Some(e.to_string())),
    }
}

impl Judge<'_> {
    pub(super) fn environment(&mut self, key: &RegPath, v: &RegVal) -> Check<Option<RegVal>> {
        let ctx = &self.rules.ctx;
        edited(v, |part| {
            let item = part.trim();
            let item = item.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(item);
            let path = registry::expand_env(item).replace('/', "\\");
            if !self.owned(&path) || !local(&path) || path.contains(['"', ';', '%', '\n']) || indirect(item, &ctx.env.orphans.env_vars)? {
                return Ok(false);
            }
            let machine = ctx.env.sandbox && ctx.env.mention_roots.iter().any(|r| r.kind == crate::env::RootKind::Machine && r.key.same(key));
            if references::user_dependent_block(if machine { Hive::Hklm } else { key.hive }, item).is_some() {
                return Err("user-dependent expansion");
            }
            let data = item.encode_utf16().flat_map(u16::to_le_bytes).collect();
            if scan::value_refers(ctx, &RegVal { data, ..v.clone() }).is_some() {
                return Err("another program's folder");
            }
            self.gone(&path)?;
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable(name: &str, raw: &str) -> RegVal {
        let mut data: Vec<_> = raw.encode_utf16().flat_map(u16::to_le_bytes).collect();
        data.extend([0, 0, 12, 0, 0, 0, 255]);
        RegVal { name: name.into(), data, kind: 2 }
    }

    #[test]
    fn backup_difference_preserves_empty_entries_and_refuses_unrelated_edits() {
        let v = |s| variable("Path", s);
        for (old, left, entries) in [
            ("A;B", "", vec!["A", "B"]),
            (";A", "", vec!["A"]),
            ("A;;B;", ";", vec!["A", "B"]),
            ("A;B;C", "A;C", vec!["B"]),
            ("A;A;B", "B", vec!["A", "A"]),
        ] {
            assert_eq!(removed(&v(old), &v(left)).unwrap(), entries);
        }
        for left in ["A;B", "A;;B", "B;;A", "A;Z"] {
            assert!(removed(&v("A;;B"), &v(left)).is_none());
        }
        assert!(removed(&v("A;B"), &variable("Other", "B")).is_none());
        assert!(removed(&v("A;B"), &RegVal { kind: 1, ..v("A") }).is_none());
        let mut tail = v("B");
        tail.data.pop();
        assert!(removed(&v("A;B"), &tail).is_none());
    }

    #[test]
    fn both_environment_keys_protect_indirection() {
        let d = tempfile::tempdir().unwrap();
        let tag = format!("varrefs{}", std::process::id());
        let env = crate::sandbox::seed(d.path(), &tag).unwrap();
        let roots = &env.orphans.env_vars;
        for (root, name) in roots.iter().zip(["JAVA_HOME", "IDE_HOME"]) {
            let k = registry::create(root, winreg::enums::KEY_ALL_ACCESS).unwrap();
            registry::set_string(&k, name, r"C:\App", false).unwrap();
            assert_eq!(indirect(&format!(r"%{name}%\bin"), roots), Ok(true));
        }
        assert_eq!(indirect(r"%ProgramFiles%\Mine", roots), Ok(false));
        assert_eq!(indirect(r"%JAVA_HOME%\bin", roots), Ok(true));
        crate::sandbox::clean(d.path(), &tag).unwrap();
    }

    #[test]
    fn exact_list_edit() {
        let remove = |s: &str| Ok(s.trim_matches('"').trim_end_matches('\\') == r"C:\App");
        for (raw, left) in [(r#"X;;"C:\App\";Y;;C:\App;C:\Apple;"#, r"X;;Y;;C:\Apple;"), (r"C:\App", ""), (r"C:\App;C:\App", ""), (r";C:\App;", ";")] {
            let v = variable("Path", raw);
            assert_eq!(edited(&v, remove), Ok(Some(variable("Path", left))));
        }
        assert!(edited(&variable("Path", r#"C:\App;"A;B""#), remove).is_err());
        assert_eq!(edited(&variable("APP_HOME", r"C:\App"), remove), Ok(None));
        for n in KEEP.iter().filter(|n| **n != "path") {
            assert!(edited(&variable(n, r"C:\App"), remove).is_err());
        }
    }
}
