//! Chocolatey packages (docs/package-managers.md): `<root>\lib\<id>` with its nuspec, and `<root>\.chocolatey\<id>.<version>\.registry`, the snapshot of the
//! Uninstall keys the package's installer added. The snapshot is the only evidence tying a package to a program of the list, and a route is offered only for a
//! one-to-one match. Every file is untrusted: our own XML scanner (no DOCTYPE, no entities but the five predefined ones and numeric references, depth and
//! size limits, no panics), a read budget, and sanitized text.
use super::*;
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MANAGER_LABEL_ONLY: &str = "MANAGER_LABEL_ONLY";

const LIB_MAX: usize = 5000;
const FILE_MAX: u64 = 1024 * 1024;
const BUDGET_BYTES: u64 = 64 * 1024 * 1024;
const BUDGET_TIME: Duration = Duration::from_secs(2);
const CACHE_TTL: Duration = Duration::from_secs(60);
const DEPS_MAX: usize = 200;
const XML_DEPTH: usize = 32;
const XML_ELEMS: usize = 20_000;
const TEXT_MAX: usize = 64 * 1024;

// ------------------------------------------------------------------------------------------------------------------------------------------
// The XML scanner
// ------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Elem {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Elem>,
}

impl Elem {
    pub fn child(&self, name: &str) -> Option<&Elem> {
        self.children.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    /// Every descendant (and this element) named `name`, depth first.
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Elem>) {
        if self.name.eq_ignore_ascii_case(name) {
            out.push(self);
        }
        for c in &self.children {
            c.find_all(name, out);
        }
    }
}

fn decode(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(rest.get(..i)?);
        let tail = rest.get(i + 1..)?;
        let end = tail.find(';').filter(|e| *e <= 10)?;
        let ent = tail.get(..end)?;
        match ent {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                let num = ent.strip_prefix('#')?;
                let n = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => num.parse::<u32>().ok()?,
                };
                out.push(char::from_u32(n)?);
            }
        }
        rest = tail.get(end + 1..)?;
    }
    out.push_str(rest);
    Some(out)
}

fn push_text(e: &mut Elem, t: &str) {
    if e.text.len() < TEXT_MAX {
        let room = TEXT_MAX - e.text.len();
        e.text.extend(t.chars().scan(0usize, |n, c| {
            *n += c.len_utf8();
            (*n <= room).then_some(c)
        }));
    }
}

fn valid_name(n: &str) -> bool {
    (1..=100).contains(&n.len()) && n.starts_with(|c: char| c.is_alphabetic() || c == '_') && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
}

/// The attributes of a start tag's inside text (after the name).
fn attrs_of(mut s: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    loop {
        s = s.trim_start();
        if s.is_empty() {
            return Some(out);
        }
        let eq = s.find('=')?;
        let name = s.get(..eq)?.trim();
        if !valid_name(name) || out.len() >= 64 {
            return None;
        }
        let v = s.get(eq + 1..)?.trim_start();
        let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let body = v.get(1..)?;
        let end = body.find(q)?;
        out.push((name.to_string(), decode(body.get(..end)?)?));
        s = body.get(end + 1..)?;
    }
}

/// Parses one XML document into a tree. `None` for anything it does not accept: a DOCTYPE or entity declaration, an unknown entity, a bad tag, a
/// mismatched close, more than 32 levels or 20 000 elements, text outside the root, invalid UTF-8.
pub fn parse_xml(input: &[u8]) -> Option<Elem> {
    let s = std::str::from_utf8(input).ok()?;
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let mut i = 0usize;
    let mut stack: Vec<Elem> = Vec::new();
    let mut root: Option<Elem> = None;
    let mut count = 0usize;
    let close = |e: Elem, stack: &mut Vec<Elem>, root: &mut Option<Elem>| -> Option<()> {
        match stack.last_mut() {
            Some(p) => p.children.push(e),
            None if root.is_none() => *root = Some(e),
            None => return None,
        }
        Some(())
    };
    while i < s.len() {
        let rest = s.get(i..)?;
        if let Some(t) = rest.strip_prefix("<![CDATA[") {
            let end = t.find("]]>")?;
            push_text(stack.last_mut()?, t.get(..end)?);
            i += 9 + end + 3;
        } else if let Some(t) = rest.strip_prefix("<!--") {
            i += 4 + t.find("-->")? + 3;
        } else if rest.starts_with("<?") {
            i += rest.find("?>")? + 2;
        } else if rest.starts_with("<!") {
            return None;
        } else if let Some(t) = rest.strip_prefix("</") {
            let end = t.find('>')?;
            let e = stack.pop()?;
            if e.name != t.get(..end)?.trim() {
                return None;
            }
            close(e, &mut stack, &mut root)?;
            i += 2 + end + 1;
        } else if let Some(t) = rest.strip_prefix('<') {
            // the closing `>` outside quotes
            let mut q: Option<char> = None;
            let end = t.char_indices().find_map(|(n, c)| match (q, c) {
                (None, '"' | '\'') => {
                    q = Some(c);
                    None
                }
                (Some(x), c) if c == x => {
                    q = None;
                    None
                }
                (None, '>') => Some(n),
                _ => None,
            })?;
            let inner = t.get(..end)?;
            let (inner, selfclose) = match inner.strip_suffix('/') {
                Some(x) => (x, true),
                None => (inner, false),
            };
            let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
            let name = inner.get(..name_end)?;
            if !valid_name(name) {
                return None;
            }
            count += 1;
            if count > XML_ELEMS || stack.len() >= XML_DEPTH {
                return None;
            }
            let e = Elem { name: name.to_string(), attrs: attrs_of(inner.get(name_end..)?)?, ..Default::default() };
            if selfclose {
                close(e, &mut stack, &mut root)?;
            } else {
                stack.push(e);
            }
            i += 1 + end + 1;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let txt = decode(rest.get(..end)?)?;
            match stack.last_mut() {
                Some(top) => push_text(top, &txt),
                None if txt.trim().is_empty() => {}
                None => return None,
            }
            i += end;
        }
    }
    if stack.is_empty() { root } else { None }
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// The packages
// ------------------------------------------------------------------------------------------------------------------------------------------

/// One Uninstall key a package's installer added (`.registry`).
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub hive: Hive,
    /// None when the snapshot does not say (matches either view).
    pub view: Option<View>,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pkg {
    pub id: String,
    pub version: Option<String>,
    pub title: Option<String>,
    pub authors: Option<String>,
    pub deps: Vec<String>,
    pub keys: Vec<Key>,
    /// The folder holds nothing but `.nuspec` and `.nupkg` files (a meta package).
    pub meta_only: bool,
}

const UNINSTALL_TAIL: &str = r"\microsoft\windows\currentversion\uninstall\";

/// One `KeyPath` and the `RegistryView` beside it as a `Key`; None for anything that is not an Uninstall key of HKLM or HKCU.
fn key_of(key_path: &str, view: Option<&str>) -> Option<Key> {
    let p = key_path.trim();
    let (hive, rest) = match (p.strip_prefix("HKEY_LOCAL_MACHINE\\"), p.strip_prefix("HKEY_CURRENT_USER\\")) {
        (Some(r), _) => (Hive::Hklm, r),
        (_, Some(r)) => (Hive::Hkcu, r),
        _ => return None,
    };
    let lower = rest.to_lowercase();
    let after_software = lower.strip_prefix("software\\")?;
    let (wow, tail) = match after_software.strip_prefix("wow6432node\\") {
        Some(t) => (true, t),
        None => (false, after_software),
    };
    let tail_full = format!("\\{tail}");
    let name_lower = tail_full.strip_prefix(UNINSTALL_TAIL)?;
    // the key name in its original case: the same number of bytes from the end
    let name = rest.get(rest.len().checked_sub(name_lower.len())?..)?.to_string();
    if name.is_empty() || name.contains('\\') || name.len() > 255 {
        return None;
    }
    let view = match view.map(|v| v.to_lowercase()) {
        Some(v) if v.contains("32") => Some(View::V32),
        Some(v) if v.contains("64") => Some(View::V64),
        _ => (hive == Hive::Hklm && wow).then_some(View::V32),
    };
    Some(Key { hive, view, name })
}

fn keys_of(root: &Elem) -> Vec<Key> {
    let mut paths = Vec::new();
    root.find_all("KeyPath", &mut paths);
    fn parent_of<'a>(e: &'a Elem, target: &Elem) -> Option<&'a Elem> {
        if e.children.iter().any(|c| std::ptr::eq(c, target)) { Some(e) } else { e.children.iter().find_map(|c| parent_of(c, target)) }
    }
    let mut out: Vec<Key> = Vec::new();
    for kp in paths {
        let view = parent_of(root, kp).and_then(|p| p.child("RegistryView")).map(|v| v.text.as_str());
        if let Some(k) = key_of(&kp.text, view)
            && !out.contains(&k)
        {
            out.push(k);
        }
    }
    out
}

struct Budget {
    bytes: u64,
    start: Instant,
}

impl Budget {
    fn read(&mut self, p: &Path) -> std::result::Result<Option<Vec<u8>>, String> {
        if self.start.elapsed() > BUDGET_TIME {
            return Err("time budget".into());
        }
        match read_capped(p, FILE_MAX) {
            Ok(b) => {
                self.bytes += b.len() as u64;
                if self.bytes > BUDGET_BYTES { Err("size budget".into()) } else { Ok(Some(b)) }
            }
            Err(_) => Ok(None),
        }
    }
}

pub(crate) fn nuspec_of(bytes: &[u8], id: &str) -> (Option<String>, Option<String>, Option<String>, Vec<String>) {
    let Some(root) = parse_xml(bytes) else { return (None, None, None, vec![]) };
    let Some(meta) = root.child("metadata") else { return (None, None, None, vec![]) };
    // the folder name is the id; a nuspec that says another id is not trusted for anything
    if !meta.child("id").is_some_and(|x| x.text.trim().eq_ignore_ascii_case(id)) {
        return (None, None, None, vec![]);
    }
    let text = |n: &str, max: usize| meta.child(n).map(|e| sanitize(&e.text, max)).filter(|s| !s.is_empty());
    let mut deps = Vec::new();
    let mut all = Vec::new();
    meta.find_all("dependency", &mut all);
    for d in all.into_iter().take(DEPS_MAX) {
        if let Some(i) = d.attr("id").map(str::trim).filter(|i| valid_choco_id(i) || i.eq_ignore_ascii_case("chocolatey")) {
            deps.push(i.to_string());
        }
    }
    (text("version", 64), text("title", 200), text("authors", 200), deps)
}

#[derive(Clone)]
enum Packages {
    Ok(Arc<Vec<Pkg>>),
    Unread(String),
}

struct Cached {
    root: String,
    stamp: (u128, u128),
    at: Instant,
    packages: Packages,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// Forgets the per-process read (tests; a read changes by itself when a package folder is added or removed).
pub fn forget_cache() {
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

fn mtime(p: &Path) -> u128 {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

fn read_packages(root: &Path) -> Packages {
    let lib = root.join("lib");
    let reg = root.join(".chocolatey");
    if !is_real_dir(&lib) {
        return Packages::Ok(Arc::new(vec![]));
    }
    let mut b = Budget { bytes: 0, start: Instant::now() };
    let versions: Vec<String> = if is_real_dir(&reg) { fs::read_dir(&reg).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default() } else { vec![] };
    let Ok(rd) = fs::read_dir(&lib) else { return Packages::Unread("lib".into()) };
    let mut out = Vec::new();
    for e in rd.flatten().take(LIB_MAX) {
        let id = e.file_name().to_string_lossy().into_owned();
        let dir = e.path();
        if !valid_choco_id(&id) || !is_real_dir(&dir) {
            continue;
        }
        let nuspec = match b.read(&dir.join(format!("{id}.nuspec"))) {
            Ok(n) => n,
            Err(w) => return Packages::Unread(w),
        };
        let (version, title, authors, deps) = nuspec.as_deref().map_or((None, None, None, vec![]), |n| nuspec_of(n, &id));
        // the snapshot folder: `<id>.<version>`, the rest starting with a digit (`git.install.2.0` is not a folder of the package `git`)
        let prefix = format!("{}.", id.to_lowercase());
        let mut cands: Vec<&String> = versions.iter().filter(|v| v.to_lowercase().strip_prefix(&prefix).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))).collect();
        cands.sort_by_key(|v| std::cmp::Reverse(mtime(&reg.join(v))));
        let mut keys = Vec::new();
        for v in cands.into_iter().take(1) {
            let d = reg.join(v);
            if crate::paths::present(&d.join(".registry.bad")) {
                continue;
            }
            match b.read(&d.join(".registry")) {
                Ok(Some(bytes)) => keys = parse_xml(&bytes).map(|x| keys_of(&x)).unwrap_or_default(),
                Ok(None) => {}
                Err(w) => return Packages::Unread(w),
            }
        }
        let meta_only = fs::read_dir(&dir).is_ok_and(|rd| {
            let mut n = 0;
            let ok = rd.flatten().all(|f| {
                n += 1;
                let name = f.file_name().to_string_lossy().to_lowercase();
                crate::paths::look(&f.path()) == crate::paths::Look::File && (name.ends_with(".nuspec") || name.ends_with(".nupkg"))
            });
            ok && n > 0
        });
        out.push(Pkg { id, version, title, authors, deps, keys, meta_only });
    }
    out.sort_by_key(|p| p.id.to_lowercase());
    Packages::Ok(Arc::new(out))
}

fn packages(root: &Path) -> Packages {
    let stamp = (mtime(&root.join("lib")), mtime(&root.join(".chocolatey")));
    let key = norm(root);
    let mut c = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(x) = c.as_ref().filter(|x| x.root == key && x.stamp == stamp && x.at.elapsed() < CACHE_TTL) {
        return x.packages.clone();
    }
    let p = read_packages(root);
    *c = Some(Cached { root: key, stamp, at: Instant::now(), packages: p.clone() });
    p
}

// ------------------------------------------------------------------------------------------------------------------------------------------
// Mapping
// ------------------------------------------------------------------------------------------------------------------------------------------

fn key_matches(app: &InstalledApp, k: &Key) -> bool {
    app.sources.iter().any(|s| s.hive == k.hive && s.path.rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case(&k.name)) && (k.hive == Hive::Hkcu || k.view.is_none_or(|v| v == s.view)))
}

/// The Chocolatey side of the list (docs/package-managers.md): mapped programs get their `manager` (route only for a one-to-one match, a label otherwise),
/// and with `rows` the packages no program of the list owns are appended as `choco:<id>` rows. Returns why Chocolatey could not be read, if it could not.
// shortcut: the mapping is the `.registry` snapshot only and one-to-one; a package with several keys, or a key several packages claim, is a label without a
// route; meta folding needs exactly one mapped dependency; upgrade: more evidence (the install folder) if the lab or users show real packages mapped badly.
pub fn attach(env: &Env, apps: &mut Vec<InstalledApp>, rows: bool) -> Option<String> {
    let r = roots(env);
    let root = r.choco.as_ref()?;
    let pk = match packages(&root.path) {
        Packages::Ok(p) => p,
        Packages::Unread(w) => return Some(w),
    };
    // every live row each package's keys match
    let live: Vec<Vec<usize>> = pk.iter().map(|p| (0..apps.len()).filter(|&i| apps[i].package.is_none() && p.keys.iter().any(|k| key_matches(&apps[i], k))).collect()).collect();
    let mut claims: HashMap<usize, Vec<usize>> = HashMap::new();
    for (pi, l) in live.iter().enumerate() {
        for &ai in l {
            claims.entry(ai).or_default().push(pi);
        }
    }
    let one_to_one = |pi: usize| pk[pi].keys.len() == 1 && live[pi].len() == 1 && claims.get(&live[pi][0]).is_some_and(|c| c.len() == 1);
    let mapped: Vec<bool> = (0..pk.len()).map(one_to_one).collect();
    let by_id: HashMap<String, usize> = pk.iter().enumerate().map(|(i, p)| (p.id.to_lowercase(), i)).collect();
    // meta packages folded into the one mapped dependency
    let mut folded: HashMap<usize, usize> = HashMap::new(); // meta pkg -> dependency pkg
    for (pi, p) in pk.iter().enumerate() {
        if mapped[pi] || !live[pi].is_empty() || !p.meta_only {
            continue;
        }
        let mapped_deps: Vec<usize> = p.deps.iter().filter_map(|d| by_id.get(&d.to_lowercase()).copied()).filter(|&d| mapped[d]).collect();
        if let [d] = mapped_deps[..] {
            folded.insert(pi, d);
        }
    }
    let user_override = r.choco_user_override;
    let info = |pi: usize, route: bool, meta: Option<String>| ManagerInfo {
        kind: ManagerKind::Chocolatey,
        id: pk[pi].id.clone(),
        version: pk[pi].version.clone(),
        global: false,
        root: root.path.clone(),
        root_from: root.from,
        bucket: None,
        description: None,
        meta,
        deps: pk[pi].deps.iter().filter(|d| !d.eq_ignore_ascii_case("chocolatey")).take(20).cloned().collect(),
        route,
        no_route: (!route).then(|| MANAGER_LABEL_ONLY.to_string()),
        user_override,
    };
    for (ai, claimants) in &claims {
        let app = &mut apps[*ai];
        // a program two packages claim is not labelled at all: a false join in the display is as bad as one in a route
        if let [pi] = claimants[..] {
            let meta = folded.iter().find(|(_, d)| **d == pi).map(|(m, _)| pk[*m].id.clone());
            app.manager = Some(info(pi, mapped[pi], meta));
        }
    }
    if rows {
        for (pi, p) in pk.iter().enumerate() {
            if !live[pi].is_empty() || folded.contains_key(&pi) {
                continue;
            }
            let lower = p.id.to_lowercase();
            let part = lower.ends_with(".extension") || lower.ends_with(".template") || pk.iter().enumerate().any(|(oi, o)| oi != pi && o.deps.iter().any(|d| d.eq_ignore_ascii_case(&p.id)));
            apps.push(InstalledApp {
                shared_component: false,
                id: format!("{CHOCO_PREFIX}{}", p.id),
                key_name: p.id.clone(),
                sources: vec![],
                display_name: p.title.clone().unwrap_or_else(|| p.id.clone()),
                display_version: p.version.clone(),
                publisher: p.authors.clone(),
                install_location: None,
                display_icon: None,
                uninstall_string: None,
                quiet_uninstall_string: None,
                modify_path: None,
                install_date: None,
                estimated_size_kb: None,
                windows_installer: false,
                product_code: None,
                per_user: false,
                hidden: part.then_some(HiddenReason::ManagerPart),
                package: None,
                manager: Some(info(pi, true, None)),
            });
        }
    }
    None
}

/// One `choco:` row by list id.
pub fn find(env: &Env, id: &str) -> Option<InstalledApp> {
    let name = id.strip_prefix(CHOCO_PREFIX)?;
    let mut apps = Vec::new();
    attach(env, &mut apps, true);
    apps.into_iter().find(|a| a.manager.as_ref().is_some_and(|m| m.id.eq_ignore_ascii_case(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_accepts_the_shapes_we_read() {
        let x = br#"<?xml version="1.0" encoding="utf-8"?><!-- c --><a x="1 &amp; 2" y='q'><b>t&lt;&#65;&#x42;</b><c><![CDATA[<raw>]]></c><d/></a>"#;
        let r = parse_xml(x).unwrap();
        assert_eq!(r.name, "a");
        assert_eq!(r.attr("x"), Some("1 & 2"));
        assert_eq!(r.child("b").unwrap().text, "t<AB");
        assert_eq!(r.child("c").unwrap().text, "<raw>");
        assert!(r.child("d").is_some());
        assert!(parse_xml(b"\xEF\xBB\xBF<a/>").is_some(), "BOM");
    }

    #[test]
    fn xml_refuses_everything_else() {
        for bad in [
            &b"<!DOCTYPE a><a/>"[..], b"<?xml?><!ENTITY x 'y'><a/>", b"<a>&foo;</a>", b"<a>&#xZZ;</a>", b"<a>&#1114112;</a>", b"<a><b></a>", b"<a>", b"</a>", b"<a/><b/>",
            b"text<a/>", b"<a x=1/>", b"<a x=\"1/>", b"<a b c></a>", b"<1a/>", b"\xFF\xFE<a/>", b"<a><![CDATA[x</a>", b"<a>&amp</a>", b"", b"   ",
        ] {
            assert!(parse_xml(bad).is_none(), "{}", String::from_utf8_lossy(bad));
        }
        let deep = format!("{}{}", "<a>".repeat(40), "</a>".repeat(40));
        assert!(parse_xml(deep.as_bytes()).is_none(), "depth");
        let wide = format!("<r>{}</r>", "<a/>".repeat(XML_ELEMS + 1));
        assert!(parse_xml(wide.as_bytes()).is_none(), "element count");
        // a billion laughs needs a declaration; none is read
        assert!(parse_xml(b"<!DOCTYPE l [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]><l>&b;</l>").is_none());
    }

    #[test]
    fn xml_never_panics_on_mutated_input() {
        let base = br#"<?xml version="1.0"?><package xmlns="x"><metadata><id>git</id><dependencies><dependency id="a" version="[1,2)"/></dependencies></metadata><k><![CDATA[v]]></k> &amp; &#x41; </package>"#;
        let mut seed = 0x9E37_79B9u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for _ in 0..4000 {
            let mut v = base.to_vec();
            for _ in 0..(1 + next() % 4) {
                let at = (next() as usize) % v.len();
                match next() % 3 {
                    0 => v[at] = (next() & 0xFF) as u8,
                    1 => {
                        v.remove(at);
                    }
                    _ => v.insert(at, b"<>&\"'/;!?[]"[(next() % 11) as usize]),
                }
            }
            let _ = parse_xml(&v);
            let cut = (next() as usize) % v.len();
            let _ = parse_xml(&v[..cut]);
        }
    }

    #[test]
    fn registry_keys() {
        let k = |p: &str, v: Option<&str>| key_of(p, v);
        assert_eq!(k(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{AB-1}", Some("Registry64")), Some(Key { hive: Hive::Hklm, view: Some(View::V64), name: "{AB-1}".into() }));
        assert_eq!(k(r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Git_is1", None).unwrap().view, Some(View::V32));
        assert_eq!(k(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\K", Some("Registry32")).unwrap().view, Some(View::V32));
        assert_eq!(k(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\K", None).unwrap().view, None, "unknown view: either");
        assert_eq!(k(r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall\Mine", None).unwrap().hive, Hive::Hkcu);
        for bad in [r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Run\K", r"HKEY_USERS\x\Uninstall\K", r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\", r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\A\B", "", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\K"] {
            assert_eq!(k(bad, None), None, "{bad}");
        }
    }

    #[test]
    fn nuspec_fields() {
        let n = br#"<package><metadata><id>Git.Install</id><version>2.0.1</version><title>Git (install)</title><authors>AB</authors>
        <dependencies><dependency id="chocolatey-core.extension" version="1.3"/><dependency id="bad id"/></dependencies></metadata></package>"#;
        let (v, t, a, d) = nuspec_of(n, "git.install");
        assert_eq!((v.as_deref(), t.as_deref()), (Some("2.0.1"), Some("Git (install)")));
        assert!(a.is_some());
        assert_eq!(d, ["chocolatey-core.extension"]);
        assert_eq!(nuspec_of(n, "other").0, None, "a nuspec that names another id is not trusted");
        assert_eq!(nuspec_of(b"not xml", "x").0, None);
    }
}
