//! Files Windows will delete or rename at the next restart (`PendingFileRenameOperations`, docs/locked.md "A restart scheduled by the uninstaller").
//! An uninstaller whose file is in use schedules its deletion (`MoveFileEx` with delay-until-reboot, NSIS `Delete /REBOOTOK`) and often exits 0, so the exit code
//! says nothing. This module reads the two values before and after a native run; the sources that appeared during the run are kept on the run. Read only, and
//! nothing here offers, blocks or removes anything: it is a line for the user.
use crate::env::Env;
use crate::registry;
use std::io::ErrorKind;

/// The values read, in the order Windows uses them.
const VALUES: [&str; 2] = ["PendingFileRenameOperations", "PendingFileRenameOperations2"];
/// A value over this is not read at all: a tampered or runaway list never blocks a run.
const MAX_VALUE_BYTES: usize = 4 << 20;
/// Sources kept for one run.
pub const MAX_KEPT: usize = 100;
/// The longest path Windows accepts, in UTF-16 units.
const MAX_UNITS: usize = 32_767;
const REG_MULTI_SZ: u32 = 7;

/// The sources of both values (empty when they are absent); `None` when a read fails, a value is not `REG_MULTI_SZ` or it is over 4 MiB.
// shortcut: the whole value is read before its size is checked (the key is writable by administrators only); upgrade: a size query first.
pub fn sources(env: &Env) -> Option<Vec<String>> {
    let mut all = Vec::new();
    for name in VALUES {
        match registry::read_value(&env.pending_renames, name) {
            Ok(v) if v.kind == REG_MULTI_SZ && v.data.len() <= MAX_VALUE_BYTES => all.extend(parse_pairs(&v.data)),
            Ok(_) => return None,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(all)
}

/// The sources of a `REG_MULTI_SZ` value of (source, destination) pairs: UTF-16, split on NUL with empty strings kept (a delete is `source\0\0`), taken by
/// position. A destination (`!\??\...` or `\??\...`) is never a source; an odd tail is dropped; the `\??\` prefix is stripped.
pub fn parse_pairs(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let mut parts: Vec<String> = units.split(|u| *u == 0).map(String::from_utf16_lossy).collect();
    parts.pop(); // what follows the last NUL, or the whole value when it has none
    // a list ends with one more NUL after its last item: an empty last part is that terminator (Windows always writes it; a value without it loses a
    // trailing delete, which only under-reports)
    if parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    parts.as_chunks::<2>().0.iter().map(|[src, _]| src.strip_prefix(r"\??\").unwrap_or(src).to_string()).filter(|s| !s.is_empty()).collect()
}

/// The sources in `after` that were not in `before` (case-insensitive), at most 100. Empty when either read failed: a failed first read never
/// attributes old entries to this run.
pub fn new_since(before: Option<&[String]>, after: Option<&[String]>) -> Vec<String> {
    let (Some(before), Some(after)) = (before, after) else { return Vec::new() };
    let known: std::collections::HashSet<String> = before.iter().map(|s| s.to_lowercase()).collect();
    let mut seen = std::collections::HashSet::new();
    after.iter().filter(|s| !known.contains(&s.to_lowercase()) && seen.insert(s.to_lowercase())).take(MAX_KEPT).cloned().collect()
}

/// A client's list bounded as the run's own: at most 100 entries, each of 1 to 32,767 UTF-16 units and no NUL; the rest is dropped.
pub fn bound(list: Vec<String>) -> Vec<String> {
    list.into_iter().filter(|s| !s.is_empty() && s.encode_utf16().count() <= MAX_UNITS && !s.contains('\0')).take(MAX_KEPT).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn multi(items: &[&str], terminated: bool) -> Vec<u8> {
        let mut u: Vec<u16> = Vec::new();
        for i in items {
            u.extend(i.encode_utf16());
            u.push(0);
        }
        if terminated {
            u.push(0);
        }
        u.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn pairs_are_taken_by_position() {
        // a rename pair, a delete (empty destination) in the middle, a delete as the last pair
        let v = multi(&[r"\??\C:\a\one.dll", r"!\??\C:\a\one.new", r"\??\C:\a\two.dll", "", r"\??\C:\a\three.dll", ""], true);
        assert_eq!(parse_pairs(&v), s(&[r"C:\a\one.dll", r"C:\a\two.dll", r"C:\a\three.dll"]));
        // a plain `\??\` destination inside a folder is a destination, never a source
        let v = multi(&[r"\??\C:\a\x.tmp", r"\??\C:\Prog\x.dll"], true);
        assert_eq!(parse_pairs(&v), s(&[r"C:\a\x.tmp"]));
    }

    #[test]
    fn malformed_values_never_panic() {
        assert!(parse_pairs(&[]).is_empty(), "empty value");
        assert!(parse_pairs(&multi(&[], true)).is_empty());
        assert!(parse_pairs(&multi(&[r"\??\C:\odd.dll"], true)).is_empty(), "an odd tail has no destination");
        // no final terminator: a complete rename pair is read, a trailing delete is lost (it looks like a terminator)
        assert_eq!(parse_pairs(&multi(&[r"\??\C:\a.dll", r"!\??\C:\a.new"], false)), s(&[r"C:\a.dll"]));
        assert!(parse_pairs(&multi(&[r"\??\C:\a.dll", ""], false)).is_empty());
        // an odd byte count and a lone surrogate
        let mut v = multi(&[r"\??\C:\a.dll", ""], true);
        v.push(1);
        assert_eq!(parse_pairs(&v), s(&[r"C:\a.dll"]));
        assert_eq!(parse_pairs(&[0x00, 0xD8, 0, 0, 0, 0, 0, 0]).len(), 1, "an unpaired surrogate is read lossily");
    }

    #[test]
    fn new_since_ignores_old_entries() {
        let before = s(&[r"C:\Old\a.dll", r"C:\Old\b.dll"]);
        let after = s(&[r"C:\old\A.DLL", r"C:\Old\b.dll", r"C:\New\c.dll", r"C:\new\C.DLL"]);
        assert_eq!(new_since(Some(&before), Some(&after)), s(&[r"C:\New\c.dll"]), "case-insensitive, deduplicated");
        assert!(new_since(None, Some(&after)).is_empty(), "a failed first read gives none");
        assert!(new_since(Some(&before), None).is_empty());
        let many: Vec<String> = (0..250).map(|i| format!(r"C:\N\{i}.dll")).collect();
        assert_eq!(new_since(Some(&[]), Some(&many)).len(), MAX_KEPT);
    }

    #[test]
    fn a_clients_list_is_bounded() {
        let long = format!(r"C:\{}", "a".repeat(MAX_UNITS));
        let mut list: Vec<String> = (0..150).map(|i| format!(r"C:\N\{i}.dll")).collect();
        list.insert(3, long);
        list.insert(4, String::new());
        list.insert(5, "C:\\bad\0name".into());
        let b = bound(list);
        assert_eq!(b.len(), MAX_KEPT);
        assert!(b.iter().all(|x| x.starts_with(r"C:\N\")));
    }
}
