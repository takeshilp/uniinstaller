//! The reverse index of the orphans report (docs/orphans.md, section 4.1): every place that can name a folder is read once, and each path into one of
//! the seven roots is registered under `(root, child)` and `(root, child, grandchild)`. Pure: no disk, no registry. Matching is lexical and permissive,
//! because a hit only removes a row from the report, never adds one.
// shortcut: matching is lexical and permissive (prefixes cut at spaces, at most 16; 32 occurrences per text, 64 KiB per text, 20 hits per key; the
// cuts are counted and an overfull key counts as referenced): fewer rows, never more. Parse command lines per host if a real case needs it.
use super::RootKind;
use std::collections::HashMap;

pub(crate) const MAX_TEXT: usize = 65_536;
const MAX_PREFIXES: usize = 16;
const MAX_OCCURRENCES: usize = 32;
const MAX_HITS: usize = 20;
const MAX_TOKEN: usize = 4_096;
/// Ends a path component (a command line may continue after any of them).
const STOP: &[char] = &['\\', '"', ';', '|', '\n', '\r', '\t', ',', '<', '>', '*', '?'];
/// Ends a quoted component (a folder name may hold `,` and `;` between quotes).
const QUOTE_STOP: &[char] = &['\\', '"', '\n', '\r'];
/// Ends the token that is probed for being still there.
const TOKEN_STOP: &[char] = &['"', ';', '|', '\n', '\r', ','];

/// Where a text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Src {
    MsiComponent,
    MsiFolder,
    SharedDll,
    Uninstall,
    Service,
    Task,
    Run,
    Winlogon,
    AppInit,
    AppPaths,
    Ifeo,
    Wmi,
    Env,
    Shortcut,
    FileType,
    Com,
    Firewall,
    EventSource,
    OtherUser,
    Vendor,
    Process,
}

/// What a hit does to a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// A program is registered there: counts even when the file it names is gone.
    Installed,
    /// A live reference: counts only while the file it names is still there (a dangling one hides nothing).
    Live,
    /// A vendor registry key: as `Live`, listed apart.
    Vendor,
    /// A process runs from there.
    Running,
}

impl Src {
    pub fn class(self) -> Class {
        match self {
            Src::MsiComponent | Src::MsiFolder | Src::SharedDll | Src::Uninstall => Class::Installed,
            Src::Vendor => Class::Vendor,
            Src::Process => Class::Running,
            _ => Class::Live,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Src::MsiComponent => "msiComponent",
            Src::MsiFolder => "msiFolder",
            Src::SharedDll => "sharedDll",
            Src::Uninstall => "uninstall",
            Src::Service => "service",
            Src::Task => "task",
            Src::Run => "run",
            Src::Winlogon => "winlogon",
            Src::AppInit => "appInit",
            Src::AppPaths => "appPaths",
            Src::Ifeo => "ifeo",
            Src::Wmi => "wmi",
            Src::Env => "env",
            Src::Shortcut => "shortcut",
            Src::FileType => "fileType",
            Src::Com => "com",
            Src::Firewall => "firewall",
            Src::EventSource => "eventSource",
            Src::OtherUser => "otherUser",
            Src::Vendor => "vendorKey",
            Src::Process => "process",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Hit {
    pub src: Src,
    /// Where it was read (a key, a task, a link), cut for display.
    pub place: Box<str>,
    /// The text from the start of the path to the end of the command (lower case, environment expanded): probed for being still there, whole and then
    /// cut at spaces from the right. `None`: no probe, the hit counts as live.
    pub token: Option<Box<str>>,
}

#[derive(Default, Debug)]
pub(crate) struct Slot {
    pub hits: Vec<Hit>,
    /// More than `MAX_HITS` distinct hits: some were not kept, so the key counts as live.
    pub overflow: bool,
}

/// What the index did not read or keep, for the report's "unchecked" lines.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Counts {
    pub texts: u32,
    pub hits: u32,
    /// Texts over 64 KiB, not read.
    pub text_cut: u32,
    pub prefix_cut: u32,
    pub occurrence_cut: u32,
}

/// Every spelling of the seven roots, lower case with a trailing `\`, longest first (so `Local\Programs` wins over `Local`).
pub(crate) struct RootForms {
    forms: Vec<(String, RootKind)>,
}

impl RootForms {
    pub fn new(raw: impl IntoIterator<Item = (String, RootKind)>) -> RootForms {
        let mut forms: Vec<(String, RootKind)> = Vec::new();
        for (f, k) in raw {
            let mut t = f.trim().trim_matches('"').to_lowercase().replace('/', "\\");
            if let Some(r) = t.strip_prefix(r"\\?\").or_else(|| t.strip_prefix(r"\??\")) {
                t = r.to_string();
            }
            while t.contains(r"\\") {
                t = t.replace(r"\\", r"\");
            }
            let t = format!("{}\\", t.trim_end_matches('\\'));
            if t.len() >= 4 && t.as_bytes()[1] == b':' && !forms.iter().any(|(x, _)| *x == t) {
                forms.push((t, k));
            }
        }
        forms.sort_by_key(|f| std::cmp::Reverse(f.0.len()));
        RootForms { forms }
    }

    pub fn iter(&self) -> impl Iterator<Item = &(String, RootKind)> {
        self.forms.iter()
    }

    pub fn len(&self) -> usize {
        self.forms.len()
    }
}

#[derive(Default)]
pub(crate) struct Index {
    map: HashMap<String, Slot>,
    pub counts: Counts,
}

/// Every name a component can stand for when the text is not quoted: `foo bar /s` is `foo bar /s`, `foo bar`, `foo`. At most 16 names; a cut is
/// counted.
fn comp_names(c: &str, cut: &mut u32) -> Vec<String> {
    let c = c.trim_end_matches([' ', '.']);
    let mut out = Vec::new();
    if c.is_empty() {
        return out;
    }
    out.push(c.to_string());
    let mut at = c.rfind(' ');
    while let Some(i) = at.filter(|&i| i > 0) {
        if out.len() >= MAX_PREFIXES {
            *cut += 1;
            break;
        }
        let s = c[..i].trim_end_matches([' ', '.']);
        if !s.is_empty() {
            out.push(s.to_string());
        }
        at = c[..i].rfind(' ');
    }
    out
}

/// The text as the index reads it: lower case, `/` as `\`, runs of `\` collapsed.
fn prepare(text: &str) -> String {
    let mut t = text.to_lowercase().replace('/', "\\");
    while t.contains(r"\\") {
        t = t.replace(r"\\", r"\");
    }
    t
}

fn key(root: RootKind, parts: &[&str]) -> String {
    format!("{}|{}", root.code(), parts.join("|"))
}

impl Index {
    /// `text` read from `place`: every path into a root in it (as written, with `%VAR%` expanded for this user and for the machine) is registered.
    pub fn add(&mut self, forms: &RootForms, src: Src, place: &str, text: &str) {
        if text.len() > MAX_TEXT {
            self.counts.text_cut += 1;
            return;
        }
        self.counts.texts += 1;
        let mut variants = vec![prepare(text)];
        if text.contains('%') {
            for v in [crate::registry::expand_env(text), crate::expand::expand_system(text)] {
                let v = prepare(&v);
                if !variants.contains(&v) {
                    variants.push(v);
                }
            }
        }
        for v in variants {
            self.add_one(forms, src, place, &v);
        }
    }

    fn add_one(&mut self, forms: &RootForms, src: Src, place: &str, t: &str) {
        if !t.contains(":\\") {
            return;
        }
        let live = matches!(src.class(), Class::Live | Class::Vendor);
        let mut occ = 0;
        for (form, kind) in forms.iter() {
            let mut from = 0;
            while let Some(rel) = t[from..].find(form.as_str()) {
                let i = from + rel;
                from = i + form.len();
                if i > 0 && t[..i].chars().next_back().is_some_and(char::is_alphanumeric) {
                    continue;
                }
                // Local\Programs is its own root: a Local match that is really Local\Programs is skipped
                if *kind == RootKind::Local && t[from..].starts_with("programs\\") {
                    continue;
                }
                occ += 1;
                if occ > MAX_OCCURRENCES {
                    self.counts.occurrence_cut += 1;
                    return;
                }
                let e = t[from..].find(STOP).map_or(t.len(), |x| from + x);
                let c1 = &t[from..e];
                if c1.trim().is_empty() {
                    continue;
                }
                self.counts.hits += 1;
                let mut ended = e >= t.len() || t.as_bytes()[e] != b'\\';
                let token = if live { token_of(t, i) } else { None };
                let mut names = comp_names(c1, &mut self.counts.prefix_cut);
                // inside quotes a folder name may hold `,` `;` and spaces: the quoted component is registered whole as well
                if i > 0 && t.as_bytes()[i - 1] == b'"' {
                    let eq = t[from..].find(QUOTE_STOP).map_or(t.len(), |x| from + x);
                    let cq = t[from..eq].trim_end_matches([' ', '.']);
                    if !cq.is_empty() && cq != c1 {
                        names.push(cq.to_string());
                        if eq < t.len() && t.as_bytes()[eq] == b'\\' {
                            ended = false;
                        }
                    }
                }
                for n in &names {
                    self.record(key(*kind, &[n]), src, place, token.as_deref());
                }
                if !ended {
                    let f2 = e + 1;
                    let e2 = t.get(f2..).and_then(|r| r.find(STOP)).map_or(t.len(), |x| f2 + x);
                    let c2 = t.get(f2..e2).unwrap_or("");
                    if !c2.trim().is_empty() {
                        let c1t = c1.trim_end_matches([' ', '.']);
                        for n2 in comp_names(c2, &mut self.counts.prefix_cut) {
                            self.record(key(*kind, &[c1t, &n2]), src, place, token.as_deref());
                        }
                    }
                }
            }
        }
    }

    fn record(&mut self, k: String, src: Src, place: &str, token: Option<&str>) {
        let slot = self.map.entry(k).or_default();
        if slot.hits.iter().any(|h| h.src == src && h.token.as_deref() == token) {
            return;
        }
        if slot.hits.len() >= MAX_HITS {
            slot.overflow = true;
            return;
        }
        slot.hits.push(Hit { src, place: place.chars().take(160).collect::<String>().into_boxed_str(), token: token.map(|t| t.to_string().into_boxed_str()) });
    }

    /// The hits of `<root>\<name>` (lower case): the folder itself, or anything inside it.
    pub fn slot(&self, root: RootKind, name: &str) -> Option<&Slot> {
        self.map.get(&key(root, &[name]))
    }

    pub fn keys(&self) -> usize {
        self.map.len()
    }
}

/// The path from `at` to the end of its command, trimmed, or `None` when it is absurdly long (the hit then counts as live).
fn token_of(t: &str, at: usize) -> Option<Box<str>> {
    let end = t[at..].find(TOKEN_STOP).map_or(t.len(), |x| at + x);
    let tok = t[at..end].trim_end();
    (tok.len() <= MAX_TOKEN).then(|| tok.to_string().into_boxed_str())
}

/// The candidates of a token: whole, then cut at each space from the right (an unquoted command line): `c:\a b\x.exe /s` gives itself, `c:\a b\x.exe`
/// and `c:\a`. A cut at a space before the fourth character is never made.
pub(crate) fn token_cuts(tok: &str) -> Vec<&str> {
    let mut out = vec![tok];
    let mut cur = tok;
    while let Some(sp) = cur.rfind(' ').filter(|&sp| sp > 3) {
        cur = cur[..sp].trim_end();
        out.push(cur);
    }
    out
}

/// The product code or Uninstall key name of a folder named `{GUID}` or `GUID` with any suffix (`{guid}.bak`), lower case without braces.
pub(crate) fn guid_of(name: &str) -> Option<String> {
    let n = name.trim_start_matches('{');
    guid_at(n.as_bytes()).then(|| n[..36].to_lowercase())
}

fn guid_at(b: &[u8]) -> bool {
    b.len() >= 36 && b[..36].iter().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { *c == b'-' } else { c.is_ascii_hexdigit() })
}

/// Every GUID inside `s`, lower case without braces.
pub(crate) fn guids_in(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 36 <= b.len() {
        if guid_at(&b[i..]) && s.is_char_boundary(i) && s.is_char_boundary(i + 36) {
            out.push(s[i..i + 36].to_lowercase());
            i += 36;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forms() -> RootForms {
        RootForms::new([
            (r"C:\Program Files".to_string(), RootKind::ProgramFiles),
            (r"C:\Program Files (x86)".to_string(), RootKind::ProgramFilesX86),
            (r"C:\ProgramData".to_string(), RootKind::ProgramData),
            (r"C:\Users\me\AppData\Roaming".to_string(), RootKind::Roaming),
            (r"C:\Users\me\AppData\Local".to_string(), RootKind::Local),
            (r"C:\Users\me\AppData\Local\Programs".to_string(), RootKind::LocalPrograms),
            (r"C:\Users\me\AppData\LocalLow".to_string(), RootKind::LocalLow),
            // an 8.3 spelling and the legacy aliases
            (r"C:\PROGRA~1".to_string(), RootKind::ProgramFiles),
            (r"C:\Users\All Users".to_string(), RootKind::ProgramData),
            (r"C:\Documents and Settings\All Users\Application Data".to_string(), RootKind::ProgramData),
            (r"C:\Users\me\Application Data".to_string(), RootKind::Roaming),
            (r"C:\Users\me\Local Settings\Application Data".to_string(), RootKind::Local),
            (r"C:\Documents and Settings\me\Local Settings\Application Data".to_string(), RootKind::Local),
            (r"C:\Users\me\Local Settings\Programs".to_string(), RootKind::LocalPrograms),
        ])
    }

    fn add(i: &mut Index, f: &RootForms, src: Src, text: &str) {
        i.add(f, src, "test", text);
    }

    #[test]
    fn index_table() {
        let f = forms();
        let mut i = Index::default();
        use RootKind::*;
        // quoted, unquoted with arguments, `/` and doubled `\`, `\\?\`
        add(&mut i, &f, Src::Service, r#""C:\Program Files\Foo\foo.exe" /s"#);
        add(&mut i, &f, Src::Run, r"c:/program files//Bar Baz/bar.exe -x");
        add(&mut i, &f, Src::Run, r"\\?\C:\Program Files\Verbatim\v.exe");
        add(&mut i, &f, Src::Task, r"C:\Program Files\Unq Prog /silent --x");
        for n in ["foo", "bar baz", "bar", "verbatim", "unq prog", "unq"] {
            assert!(i.slot(ProgramFiles, n).is_some(), "{n}");
        }
        // the grandchild
        assert!(i.map.contains_key(&key(ProgramFiles, &["foo", "foo.exe"])));
        // a left boundary: `xC:\Program Files\Nope` is not a path into the root
        add(&mut i, &f, Src::Run, r"xC:\Program Files\Nope\n.exe");
        assert!(i.slot(ProgramFiles, "nope").is_none());
        // Local versus Local\Programs
        add(&mut i, &f, Src::Run, r"C:\Users\me\AppData\Local\Programs\Lp\lp.exe");
        add(&mut i, &f, Src::Run, r"C:\Users\me\AppData\Local\Plain\p.exe");
        assert!(i.slot(LocalPrograms, "lp").is_some() && i.slot(Local, "programs").is_none() && i.slot(Local, "lp").is_none());
        assert!(i.slot(Local, "plain").is_some() && i.slot(LocalPrograms, "plain").is_none());
        // `%VAR%` (the machine and the user) and a `;` list
        add(&mut i, &f, Src::Env, r"C:\Program Files\Sdk\bin;C:\ProgramData\Tool\bin;D:\other");
        assert!(i.slot(ProgramFiles, "sdk").is_some() && i.slot(ProgramData, "tool").is_some());
        // every root form
        for (text, root, name) in [
            (r"C:\PROGRA~1\Short\s.exe", ProgramFiles, "short"),
            (r"C:\Users\All Users\Legacy\l.exe", ProgramData, "legacy"),
            (r"C:\Documents and Settings\All Users\Application Data\Old\o.exe", ProgramData, "old"),
            (r"C:\Users\me\Application Data\Roamy\r.exe", Roaming, "roamy"),
            (r"C:\Users\me\Local Settings\Application Data\Loc\l.exe", Local, "loc"),
            (r"C:\Documents and Settings\me\Local Settings\Application Data\Loc2\l.exe", Local, "loc2"),
            (r"C:\Users\me\Local Settings\Programs\Pr\p.exe", LocalPrograms, "pr"),
            (r"C:\Users\me\AppData\LocalLow\Studio\s.exe", LocalLow, "studio"),
            (r"C:\Program Files (x86)\X86\x.exe", ProgramFilesX86, "x86"),
        ] {
            let mut j = Index::default();
            add(&mut j, &f, Src::Com, text);
            assert!(j.slot(root, name).is_some(), "{text}");
        }
        // a quoted folder name with `,` and `;`: both variants are registered
        let mut j = Index::default();
        add(&mut j, &f, Src::Run, r#""C:\ProgramData\Acme, Inc; Tools\a.exe" /x"#);
        assert!(j.slot(ProgramData, "acme").is_some(), "the unquoted cut");
        assert!(j.slot(ProgramData, "acme, inc; tools").is_some(), "the quoted component whole");
        // a REG_MULTI_SZ is one text with newlines
        let mut j = Index::default();
        add(&mut j, &f, Src::Env, "C:\\ProgramData\\M1\\x\r\nC:\\ProgramData\\M2\\y");
        assert!(j.slot(ProgramData, "m1").is_some() && j.slot(ProgramData, "m2").is_some());
        // over 64 KiB: counted, not read
        let mut j = Index::default();
        add(&mut j, &f, Src::Run, &format!(r"C:\ProgramData\Big\{}", "x".repeat(MAX_TEXT)));
        assert_eq!((j.slot(ProgramData, "big").is_none(), j.counts.text_cut), (true, 1));
        // an unrelated drive or text
        let mut j = Index::default();
        add(&mut j, &f, Src::Run, r"D:\Program Files\Other\o.exe");
        add(&mut j, &f, Src::Run, "no path here");
        assert_eq!(j.keys(), 0);
    }

    #[test]
    fn caps_are_counted() {
        let f = forms();
        // a component of 40 spaces registers 16 names and counts a cut
        let mut i = Index::default();
        let c = (0..40).map(|n| format!("w{n}")).collect::<Vec<_>>().join(" ");
        add(&mut i, &f, Src::Task, &format!(r"C:\ProgramData\{c}"));
        assert_eq!(i.map.keys().filter(|k| k.starts_with("pd|")).count(), MAX_PREFIXES);
        assert_eq!(i.counts.prefix_cut, 1);
        // a text of 100 paths registers 32 and counts a cut
        let mut i = Index::default();
        let t = (0..100).map(|n| format!(r"C:\ProgramData\P{n}\x.exe")).collect::<Vec<_>>().join(";");
        add(&mut i, &f, Src::Env, &t);
        assert_eq!(i.map.keys().filter(|k| k.starts_with("pd|") && !k[3..].contains('|')).count(), MAX_OCCURRENCES);
        assert_eq!(i.counts.occurrence_cut, 1);
        // more than 20 distinct hits on one key: overflow, which counts as referenced
        let mut i = Index::default();
        for n in 0..25 {
            add(&mut i, &f, Src::Task, &format!(r"C:\ProgramData\Busy\t{n}.exe"));
        }
        let s = i.slot(RootKind::ProgramData, "busy").unwrap();
        assert_eq!((s.hits.len(), s.overflow), (MAX_HITS, true));
    }

    #[test]
    fn tokens_and_cuts() {
        let f = forms();
        let mut i = Index::default();
        add(&mut i, &f, Src::Service, r#"C:\Program Files\Foo Bar\foo.exe /s, "x""#);
        let h = &i.slot(RootKind::ProgramFiles, "foo bar").unwrap().hits[0];
        assert_eq!(h.token.as_deref(), Some(r"c:\program files\foo bar\foo.exe \s"));
        assert_eq!(token_cuts(r"c:\a b\x.exe \s"), vec![r"c:\a b\x.exe \s", r"c:\a b\x.exe", r"c:\a"]);
        assert_eq!(token_cuts(r"c:\a"), vec![r"c:\a"]);
        // an installer registration is never probed
        let mut i = Index::default();
        add(&mut i, &f, Src::MsiComponent, r"C:\Program Files\Foo\foo.exe");
        assert!(i.slot(RootKind::ProgramFiles, "foo").unwrap().hits[0].token.is_none());
        assert_eq!(Src::MsiComponent.class(), Class::Installed);
        assert_eq!(Src::Vendor.class(), Class::Vendor);
        assert_eq!(Src::Process.class(), Class::Running);
        assert_eq!(Src::Com.class(), Class::Live);
    }

    #[test]
    fn guid_names() {
        let g = "8b1e2b3a-0000-4c4c-9999-abcdef012345";
        for n in [format!("{{{g}}}"), g.to_string(), format!("{{{g}}}.bak"), format!("{g}_x")] {
            assert_eq!(guid_of(&n).as_deref(), Some(g), "{n}");
        }
        for n in ["Plain", "{8b1e2b3a-0000-4c4c-9999-abcdef01234}", "x{8b1e2b3a-0000-4c4c-9999-abcdef012345}"] {
            assert_eq!(guid_of(n), None, "{n}");
        }
        assert_eq!(guids_in(&format!("a {{{g}}} b {}", g.to_uppercase())), vec![g.to_string(), g.to_string()]);
    }
}
