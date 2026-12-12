//! Look-alike folders (docs/lookalike-names.md, roadmap 13): folders in the AppData and ProgramData roots whose names are a deterministic variant of a
//! program's own name, found by four fixed rules. Report only: a row is never a candidate, never removed, moved or restored, and no score, anchor or
//! evidence of the scan changes. The rules are pure functions of names (`matches`); the disk is read once per scan (`listing`, two levels).
use crate::env::Env;
use crate::model::{Candidate, InstalledApp, Lookalike, LookalikeRule, Target};
use crate::orphans::{RootKind, disk, rules};
use crate::paths::{is_inside, norm, same_or_inside};
use crate::safety::{Anchors, DATA_DIR_NAMES};
use std::path::{Path, PathBuf};

// shortcut: report only until the owner's other machines are measured (`uni lookalikes --csv`, docs/lookalike-names.md); folders only (no registry key by
// look-alike name), two levels only, registry programs only (no forced removal, package, Microsoft program or manager program), the suffixes `-updater`
// and `-desktop` only; upgrade: make a rule removable when its labelled rows pass the protocol's thresholds.

/// A root with more entries than this, or a folder with more children, is not judged at all (fail closed).
const LIST_MAX: usize = 20_000;
/// Rows kept per plan.
const ROWS_MAX: usize = 50;
/// Every name, remainder and leaf must have this many letters and digits.
const MIN_SQUASHED: usize = 4;

/// Words that make a publisher-less remainder too common to name a program (`Riot Games\Client`, `AMD\Software`). One machine's list.
// shortcut: the generic-word and tool-manager lists are from one machine; extend them with every row the owner labels false.
const GENERIC_REST: &[&str] = &[
    "launcher", "client", "software", "service", "services", "stable", "beta", "edition", "games", "game", "hub", "connect", "drive", "studio", "player",
    "browser", "center", "centre", "manager", "suite", "app", "tools", "диск", "браузер", "клиент", "игры", "сервис", "центр", "менеджер",
];

/// Folders that hold other things' folders by name, never a vendor: Windows, temporary files, and the tool managers that keep one folder per tool
/// (`uv\python`, `npm-cache\...`).
const NOT_A_VENDOR: &[&str] = &[
    "microsoft", "windows", "packages", "programs", "temp", "tmp", "common files", "crashdumps", "virtualstore", "uv", "pip", "pipx", "npm", "npm-cache",
    "pnpm", "pnpm-store", "yarn", "nvm", "fnm", "volta", "conda", ".conda", "jetbrains", "nuget", "pypoetry", "hatch", "deno", "bun",
];

/// One folder of the listing: depth 1 (`parent` None) or depth 2 under a plain folder. Links and names that are not Unicode are never listed.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub parent: Option<String>,
    pub root: RootKind,
}

/// The folders of the four data roots, two levels, read once. A root that cannot be read or holds too many entries gives nothing; a folder that cannot
/// be read, or holds too many, gives nothing below it.
pub(crate) fn listing(env: &Env) -> Vec<Entry> {
    list_with(env, LIST_MAX)
}

fn list_with(env: &Env, max: usize) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (key, root) in [("RoamingAppData", RootKind::Roaming), ("LocalAppData", RootKind::Local), ("LocalAppDataLow", RootKind::LocalLow), ("ProgramData", RootKind::ProgramData)] {
        let Some(dir) = env.folders.named.get(key) else { continue };
        if seen.contains(&norm(dir)) {
            continue;
        }
        seen.push(norm(dir));
        let Ok(top) = disk::list_dir(dir) else { continue };
        if top.len() > max {
            continue;
        }
        for t in top.iter().filter(|t| t.is_dir() && !t.is_link() && !t.bad_name) {
            let path = dir.join(&t.name);
            let kids = disk::list_dir(&path).ok().filter(|k| k.len() <= max).unwrap_or_default();
            out.push(Entry { path: path.clone(), name: t.name.clone(), parent: None, root });
            out.extend(kids.iter().filter(|k| k.is_dir() && !k.is_link() && !k.bad_name).map(|k| Entry { path: path.join(&k.name), name: k.name.clone(), parent: Some(t.name.clone()), root }));
        }
    }
    out
}

/// Whether a program gets look-alike rows: a registry program that is not Microsoft's and was not forced.
pub(crate) fn eligible(app: &InstalledApp, forced: bool) -> bool {
    !forced && !crate::scan::is_package(app) && !crate::manager::is_manager_id(&app.id) && !crate::scan::is_microsoft_any(app.publisher.as_deref())
}

/// What the rules compare the folders with: the program's names and publishers, and the words of every other listed program's name.
pub(crate) struct Subject {
    names: Vec<String>,
    pubs: Vec<String>,
    others: Vec<Vec<String>>,
}

impl Subject {
    pub fn new(app: &InstalledApp, others: &[InstalledApp]) -> Subject {
        Subject {
            names: crate::scan::name_variants(&app.display_name),
            pubs: app.publisher.as_deref().map(crate::scan::publisher_variants).unwrap_or_default(),
            others: others.iter().map(|o| rules::tokens(&o.display_name)).collect(),
        }
    }
}

fn squash(s: &str) -> String {
    rules::squash_name(s)
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A name the squashed comparison may use: long enough, no leading dot (`.minecraft`), no `+` or `#` (`Notepad++`, `C#` name another product).
fn squashable(s: &str) -> bool {
    !s.starts_with('.') && !s.contains(['+', '#']) && squash(s).chars().count() >= MIN_SQUASHED
}

fn same_squash(leaf: &str, n: &str) -> bool {
    squashable(leaf) && squashable(n) && squash(leaf) == squash(n)
}

/// `s` without a trailing `suffix` (ASCII, any case); None when it does not end with it or nothing would be left.
fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = s.len().checked_sub(suffix.len()).filter(|c| *c > 0 && s.is_char_boundary(*c))?;
    s[cut..].eq_ignore_ascii_case(suffix).then(|| &s[..cut])
}

/// Rule 2's extra names: for each name that starts with the first word of a publisher (three letters at least) and a space, the rest, when it can name
/// a program by itself and no other listed program has it as a whole word (`Firefox Developer Edition` keeps `Mozilla\Firefox` out of "Mozilla Firefox").
fn rests(s: &Subject) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in &s.names {
        for p in &s.pubs {
            let Some(first) = p.split_whitespace().next().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3) else { continue };
            let (ln, lf) = (n.to_lowercase(), first.to_lowercase());
            let Some(rest) = ln.strip_prefix(&lf).and_then(|r| r.strip_prefix(' ')) else { continue };
            // the rest in the name's own spelling (lowercasing may change a length, so take it by chars)
            let r: String = n.chars().skip(first.chars().count() + 1).collect::<String>().trim().to_string();
            let words: Vec<String> = rest.split_whitespace().map(str::to_string).collect();
            let want = rules::tokens(&r);
            let sibling = !want.is_empty() && s.others.iter().any(|o| want.iter().all(|w| o.contains(w)));
            if squashable(&r) && crate::scan::usable_name(&r) && !words.iter().all(|w| GENERIC_REST.contains(&w.as_str())) && !sibling && !out.iter().any(|x| eq_ci(x, &r)) {
                out.push(r);
            }
        }
    }
    out
}

/// The rule that makes `e` a look-alike of the program, if any (the first of the four). The program's own exact places (`<root>\<name>`,
/// `<root>\<publisher>\<name>`) are the scan's and match no rule.
pub(crate) fn matches(e: &Entry, s: &Subject, rests: &[String]) -> Option<LookalikeRule> {
    let leaf = e.name.as_str();
    let exact = s.names.iter().any(|n| eq_ci(n, leaf));
    let under_publisher = e.parent.as_deref().is_some_and(|p| s.pubs.iter().any(|x| eq_ci(x, p)));
    // 1. the name without spaces and punctuation
    if !exact && (e.parent.is_none() || under_publisher) && s.names.iter().any(|n| same_squash(leaf, n)) {
        return Some(LookalikeRule::Squashed);
    }
    // 2. the name without the publisher's first word: a one-word rest only under the publisher's folder
    if rests.iter().any(|r| eq_ci(r, leaf) && (under_publisher || (e.parent.is_none() && r.split_whitespace().count() > 1))) {
        return Some(LookalikeRule::NoPublisher);
    }
    // 3. the exact name (or its squashed form) inside another vendor's folder
    if let Some(p) = e.parent.as_deref()
        && !under_publisher
        && !NOT_A_VENDOR.contains(&p.to_lowercase().as_str())
        && !rules::known(e.root, &p.to_lowercase())
        && s.names.iter().any(|n| same_squash(leaf, n))
    {
        return Some(LookalikeRule::OtherVendor);
    }
    // 4. the name plus `-updater` and/or `-desktop` (electron-builder and desktop shells), depth 1 only
    if e.parent.is_none() {
        let a = strip_suffix_ci(leaf, "-updater");
        let b = strip_suffix_ci(a.unwrap_or(leaf), "-desktop");
        if (a.is_some() || b.is_some()) && s.names.iter().any(|n| same_squash(b.or(a).unwrap_or(leaf), n)) {
            return Some(LookalikeRule::Suffix);
        }
    }
    None
}

/// The look-alike rows of one program: the folders the rules match that the scan does not already know. A row is dropped when it is, holds or lies
/// inside a candidate or the confirmed folder, or touches another program (`Anchors::covering`, or inside one of its folders or settings folders), so the
/// report never repeats or shadows a candidate and never points into another program. Sorted, at most `ROWS_MAX`.
pub(crate) fn find(list: &[Entry], app: &InstalledApp, others: &[InstalledApp], anchors: &Anchors, confirmed: Option<&Path>, candidates: &[Candidate]) -> Vec<Lookalike> {
    let subject = Subject::new(app, others);
    let rests = rests(&subject);
    let own: Vec<&Path> = candidates.iter().filter_map(|c| if let Target::Path { path, .. } = &c.target { Some(path.as_path()) } else { None }).chain(confirmed).collect();
    let mut rows: Vec<Lookalike> = list
        .iter()
        .filter_map(|e| matches(e, &subject, &rests).map(|rule| (e, rule)))
        .filter(|(e, _)| !own.iter().any(|o| same_or_inside(&e.path, o) || same_or_inside(o, &e.path)))
        .filter(|(e, _)| anchors.covering(&e.path, confirmed).is_none() && !anchors.dirs.iter().chain(&anchors.data_dirs).any(|a| is_inside(&e.path, a)))
        .map(|(e, rule)| Lookalike { path: e.path.clone(), rule, user_data: false })
        .collect();
    rows.sort_by_key(|r| norm(&r.path));
    rows.dedup_by(|a, b| norm(&a.path) == norm(&b.path));
    rows.truncate(ROWS_MAX);
    for r in &mut rows {
        r.user_data = holds_user_data(&r.path);
    }
    rows
}

/// The folder's own name, or the name of one of its direct children, is a profile or save folder name. One level, no walk (a look-alike such as
/// `Google\Chrome` holds hundreds of thousands of files), at most `LIST_MAX` children.
// shortcut: only the names of `DATA_DIR_NAMES` (Unreal's `Saved` is not one: measured on `Local\SouthOfMidnight`); upgrade: add the names the owner's labels show.
fn holds_user_data(dir: &Path) -> bool {
    let data = |n: &str| DATA_DIR_NAMES.contains(&n.to_lowercase().as_str());
    if dir.file_name().is_some_and(|n| data(&n.to_string_lossy())) {
        return true;
    }
    let (mut found, mut seen) = (false, 0usize);
    let _ = disk::scan_dir(dir, &mut |e| {
        seen += 1;
        found = found || (e.is_dir() && data(&e.name));
        !found && seen < LIST_MAX
    });
    found
}

/// One row of the measuring report: the program and one of its look-alike folders.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub app_id: String,
    pub name: String,
    pub publisher: String,
    pub lookalike: Lookalike,
}

const CSV_COLS: [&str; 8] = ["app", "name", "publisher", "path", "rule", "userData", "label", "note"];

/// The rows as the measuring protocol's CSV (docs/lookalike-names.md): `label` (`true`, `false`, `data`, `unsure`) and `note` are the owner's, empty here.
/// Every cell goes through `orphans::csv_cell` (control and bidi characters removed, a leading `= + - @` quoted).
pub fn csv(rows: &[Row]) -> String {
    let line = |cells: &[&str]| cells.iter().map(|c| crate::orphans::csv_cell(c)).collect::<Vec<_>>().join(",") + "\n";
    let mut out = line(&CSV_COLS);
    for r in rows {
        let rule = serde_json::to_value(r.lookalike.rule).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        out += &line(&[r.app_id.as_str(), r.name.as_str(), r.publisher.as_str(), &r.lookalike.path.to_string_lossy(), &rule, if r.lookalike.user_data { "1" } else { "" }, "", ""]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, publisher: Option<&str>) -> InstalledApp {
        serde_json::from_value(serde_json::json!({
            "id": format!("HKCU64:{name}"), "keyName": name, "sources": [], "displayName": name, "displayVersion": null, "publisher": publisher,
            "installLocation": null, "displayIcon": null, "uninstallString": null, "quietUninstallString": null, "modifyPath": null, "installDate": null,
            "estimatedSizeKb": null, "windowsInstaller": false, "productCode": null, "perUser": true
        }))
        .unwrap()
    }

    fn entry(root: RootKind, parent: Option<&str>, name: &str) -> Entry {
        let base = PathBuf::from(r"C:\T").join(format!("{root:?}"));
        let path = parent.map_or_else(|| base.join(name), |p| base.join(p).join(name));
        Entry { path, name: name.into(), parent: parent.map(str::to_string), root }
    }

    type Found<'a> = (&'a str, Option<&'a str>, RootKind, Option<&'a str>, &'a str, LookalikeRule);
    type Decoy<'a> = (&'a str, Option<&'a str>, &'a [&'a str], RootKind, Option<&'a str>, &'a str);

    /// The rule for `leaf` (at `parent`) of one program, with the other listed programs' names.
    fn rule(name: &str, publisher: Option<&str>, others: &[&str], root: RootKind, parent: Option<&str>, leaf: &str) -> Option<LookalikeRule> {
        let others: Vec<InstalledApp> = others.iter().map(|n| app(n, None)).collect();
        let s = Subject::new(&app(name, publisher), &others);
        matches(&entry(root, parent, leaf), &s, &rests(&s))
    }

    #[test]
    fn rules_find_the_measured_folders() {
        use LookalikeRule::*;
        use RootKind::*;
        let table: &[Found] = &[
            ("NoHesi Launcher", None, Local, None, "NoHesiLauncher", Squashed),
            ("South of Midnight", None, Local, None, "SouthOfMidnight", Squashed),
            ("Logitech G HUB", Some("Logitech, Inc."), Roaming, Some("Logitech"), "G HUB", NoPublisher),
            ("Logitech G HUB", Some("Logitech, Inc."), Roaming, None, "G HUB", NoPublisher),
            ("Google Chrome", Some("Google LLC"), Local, Some("Google"), "Chrome", NoPublisher),
            ("Armoury Crate Service", Some("ASUSTeK COMPUTER INC."), ProgramData, Some("ASUS"), "Armoury Crate Service", OtherVendor),
            ("ROG Live Service", Some("ASUSTeK COMPUTER INC."), ProgramData, Some("ASUS"), "ROG Live Service", OtherVendor),
            ("Kimi", Some("Beijing Moonshot"), Local, Some("Moonshot"), "Kimi", OtherVendor),
            ("Virtual Desktop Streamer", Some("Virtual Desktop, Inc."), Roaming, Some("Virtual Desktop, Inc"), "Virtual Desktop Streamer", OtherVendor),
            ("Obsidian", Some("Obsidian"), Local, None, "obsidian-updater", Suffix),
            ("Kimi", None, Local, None, "kimi-desktop-updater", Suffix),
            ("Kimi", None, Roaming, None, "kimi-desktop", Suffix),
        ];
        for (name, publisher, root, parent, leaf, want) in table {
            assert_eq!(rule(name, *publisher, &[], *root, *parent, leaf), Some(*want), "{name} -> {parent:?}\\{leaf}");
        }
    }

    #[test]
    fn rules_leave_the_decoys_alone() {
        use RootKind::*;
        let none: &[Decoy] = &[
            ("Claude", None, &[], Roaming, None, "Claude-3p"),
            ("Claude", None, &[], Roaming, None, "claude-cli-nodejs"),
            ("OpenAL", None, &[], Roaming, None, "OpenAI"),
            ("Steam", None, &[], Local, None, "SteamVR"),
            ("XBOX", None, &[], Local, None, "XboxLive"),
            ("Claude Code", None, &[], Local, Some("Temp"), "ClaudeCode"),
            ("Py Thon", None, &[], Local, Some("Programs"), "Python"),
            ("Edge Web", None, &[], Local, Some("Microsoft"), "EdgeWeb"),
            ("Edge Web", None, &[], Local, Some("Packages"), "EdgeWeb"),
            ("Py Thon", None, &[], Roaming, Some("uv"), "python"),
            ("Minecraft", None, &[], Roaming, None, ".minecraft"),
            ("Notepad++", None, &[], Roaming, None, "Notepad"),
            ("Notepad++", None, &[], Roaming, None, "Notepad++"),
            ("AMD Software", Some("Advanced Micro Devices, Inc."), &[], Roaming, None, "Software"),
            ("AMD Software", Some("AMD"), &[], Roaming, None, "Software"),
            ("Riot Client", Some("Riot Games, Inc."), &[], Local, None, "Client"),
            ("Riot Client", Some("Riot Games, Inc."), &[], Local, Some("Riot Games"), "Client"),
            ("Python Launcher", Some("Python Software Foundation"), &[], Local, None, "Launcher"),
            ("Opera Stable", Some("Opera Software"), &[], Roaming, Some("Opera Software"), "Stable"),
            ("Яндекс Диск", Some("Яндекс"), &[], Roaming, Some("Яндекс"), "Диск"),
            ("Mozilla Firefox", Some("Mozilla"), &["Firefox Developer Edition"], Roaming, Some("Mozilla"), "Firefox"),
            ("Adobe Acrobat", Some("Adobe"), &["Adobe Acrobat Reader"], Roaming, Some("Adobe"), "Acrobat"),
            ("Ab1", None, &[], Local, None, "AB 1"),
            ("NVIDIA Графический драйвер", Some("NVIDIA Corporation"), &[], Local, None, "NVIDIA"),
            ("NVIDIA Графический драйвер", Some("NVIDIA Corporation"), &[], Local, Some("Other"), "NVIDIA"),
            // the program's own exact places are the scan's, not a look-alike
            ("Kimi", None, &[], Local, None, "kimi"),
            ("Kimi", Some("Moonshot"), &[], Local, Some("Moonshot"), "Kimi"),
        ];
        for (name, publisher, others, root, parent, leaf) in none {
            assert_eq!(rule(name, *publisher, others, *root, *parent, leaf), None, "{name} -> {parent:?}\\{leaf}");
        }
        // each guard is what keeps its folder out: without it the same folder is a row
        assert!(rule("Mozilla Firefox", Some("Mozilla"), &[], Roaming, Some("Mozilla"), "Firefox").is_some());
        assert!(rule("Adobe Acrobat", Some("Adobe"), &[], Roaming, Some("Adobe"), "Acrobat").is_some());
        for parent in ["Temp", "Programs", "Microsoft", "Packages", "uv"] {
            let leaf = if parent == "Temp" { "ClaudeCode" } else if parent == "uv" { "python" } else if parent == "Programs" { "Python" } else { "EdgeWeb" };
            let name = if parent == "Temp" { "Claude Code" } else if parent == "uv" || parent == "Programs" { "Py Thon" } else { "Edge Web" };
            assert_eq!(rule(name, None, &[], Local, Some("Some Vendor"), leaf), Some(LookalikeRule::OtherVendor), "{name}: a plain vendor folder holds it");
        }
    }

    #[test]
    fn a_known_vendor_folder_is_not_a_vendor() {
        // `orphans::rules::known` lists Roaming\Adobe, Local\NVIDIA...: nothing is looked for inside them by rule 3
        assert_eq!(rule("Premiere", None, &[], RootKind::Roaming, Some("Adobe"), "Premiere"), None);
        assert_eq!(rule("Premiere", None, &[], RootKind::Roaming, Some("Other Vendor"), "Premiere"), Some(LookalikeRule::OtherVendor));
    }

    #[test]
    fn rows_drop_what_the_scan_knows() {
        let a = app("Kimi", None);
        let list = vec![entry(RootKind::Local, Some("Moonshot"), "Kimi"), entry(RootKind::Local, None, "kimi-desktop")];
        let mut anchors = Anchors::default();
        assert_eq!(find(&list, &a, &[], &anchors, None, &[]).len(), 2);
        // another program's settings folder holds the first row
        anchors.data_dirs.push(list[0].path.parent().unwrap().to_path_buf());
        let rows = find(&list, &a, &[], &anchors, None, &[]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rule, LookalikeRule::Suffix);
        // the confirmed folder holds the other
        assert!(find(&list, &a, &[], &Anchors::default(), Some(list[1].path.as_path()), &[]).len() == 1);
    }

    /// The listing: two levels, no link and no file, and it fails closed (a root or a folder over the limit is not judged).
    #[test]
    fn listing_is_two_levels_and_fails_closed() {
        let t = tempfile::tempdir().unwrap();
        let env = Env::sandbox(&crate::paths::canonical(t.path()).unwrap(), "lk_list");
        let (ro, lo, pd) = (env.folders.named["RoamingAppData"].clone(), env.folders.named["LocalAppData"].clone(), env.folders.named["ProgramData"].clone());
        let mk = |p: PathBuf| std::fs::create_dir_all(p).unwrap();
        mk(ro.join("A").join("x").join("deep"));
        mk(ro.join("A").join("y"));
        mk(ro.join("B"));
        for d in ["C", "D", "E"] {
            mk(lo.join(d));
        }
        for d in ["1", "2", "3"] {
            mk(pd.join("P").join(d));
        }
        mk(t.path().join("elsewhere"));
        crate::paths::make_junction(&ro.join("Link"), &t.path().join("elsewhere")).unwrap();
        std::fs::write(ro.join("file.txt"), b"x").unwrap();
        let names = |max: usize| {
            let mut v: Vec<String> = list_with(&env, max).iter().map(|e| format!("{}/{}", e.parent.as_deref().unwrap_or(""), e.name)).collect();
            v.sort();
            v
        };
        let all = ["/A", "/B", "/C", "/D", "/E", "/P", "A/x", "A/y", "P/1", "P/2", "P/3"];
        assert_eq!(names(100), all, "no junction, no file, nothing at depth 3");
        // Roaming holds 4 entries (two folders, a junction, a file): over 3 it is not judged at all
        assert_eq!(names(3), ["/C", "/D", "/E", "/P", "P/1", "P/2", "P/3"]);
        // Local holds 3, P holds 3 children: over 2 neither is judged, and P is listed with nothing below it
        assert_eq!(names(2), ["/P"]);
    }

    /// Read-only, on the real machine: what the report adds to one preview (the listing, and the rules over it for every listed program).
    /// `cargo test --release -p uni-core --lib lookalike::tests::real_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real file system"]
    fn real_cost() {
        let env = Env::system().unwrap();
        let apps = crate::inventory::list_programs(&env, false).unwrap();
        for round in 0..3 {
            let t = std::time::Instant::now();
            let list = listing(&env);
            let listed = t.elapsed();
            let t = std::time::Instant::now();
            let rows: usize = apps.iter().filter(|a| eligible(a, false)).map(|a| find(&list, a, &apps, &Default::default(), None, &[]).len()).sum();
            println!("round {round}: {} entries listed in {listed:?}; rules and rows for {} programs in {:?} ({rows} rows)", list.len(), apps.len(), t.elapsed());
        }
    }

    #[test]
    fn csv_cells_are_sanitised() {
        let rows = [Row {
            app_id: "=1+1".into(),
            name: "a\u{202E}b\"c".into(),
            publisher: "@x".into(),
            lookalike: Lookalike { path: PathBuf::from("C:\\R\\\u{7}x"), rule: LookalikeRule::OtherVendor, user_data: true },
        }];
        let out = csv(&rows);
        let row = out.lines().nth(1).unwrap();
        assert_eq!(row, r#""'=1+1","ab""c","'@x","C:\R\x","otherVendor","1","","""#);
        assert!(out.starts_with("\"app\",\"name\""));
    }
}
