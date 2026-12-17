//! Model an edit in memory, retaining the exact bytes after the string.
use super::{Check, Judge, MAX_DATA, local};
use crate::model::{RegPath, RegVal};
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

/// None denotes a whole, non-reserved variable. A list always retains its type, even if emptied.
fn edited(v: &RegVal, mut ours: impl FnMut(&str) -> Check<bool>) -> Check<Option<RegVal>> {
    if v.name.is_empty() || !matches!(v.kind, 1 | 2) || v.data.len() > MAX_DATA {
        return Err("unsupported environment value");
    }
    if !v.data.len().is_multiple_of(2) && !v.data.as_chunks::<2>().0.contains(&[0, 0]) {
        return Err("invalid UTF-16");
    }
    let body: Vec<_> = v.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
    let raw = String::from_utf16(&body).map_err(|_| "invalid UTF-16")?;
    let mut keep = Vec::new();
    let mut removed = false;
    for part in raw.split(';') {
        if !part.matches('"').count().is_multiple_of(2) {
            return Err("unbalanced quotes");
        }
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
    let mut data: Vec<u8> = keep.join(";").encode_utf16().flat_map(u16::to_le_bytes).collect();
    data.extend_from_slice(&v.data[body.len() * 2..]);
    Ok(Some(RegVal { data, ..v.clone() }))
}

impl Judge<'_> {
    pub(super) fn environment(&mut self, key: &RegPath, v: &RegVal) -> Check<bool> {
        let ctx = &self.rules.ctx;
        let _edit = edited(v, |part| {
            let item = part.trim();
            let item = item.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(item);
            let path = registry::expand_env(item).replace('/', "\\");
            if !self.owned(&path) || !local(&path) || path.contains(['"', ';', '%', '\n']) || indirect(item, &ctx.env.orphans.env_vars)? {
                return Ok(false);
            }
            if references::user_dependent_block(key.hive, item).is_some() {
                return Err("user-dependent expansion");
            }
            let data = item.encode_utf16().flat_map(u16::to_le_bytes).collect();
            if scan::value_refers(ctx, &RegVal { data, ..v.clone() }).is_some() {
                return Err("another program's folder");
            }
            self.gone(&path)?;
            Ok(true)
        })?;
        Ok(true)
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
