//! Look-alike folders (docs/lookalike-names.md, roadmap 13): folders in the AppData and ProgramData roots whose names are a deterministic variant of a
//! program's own name, found by four fixed rules. The rules are pure functions of names (`matches`); the disk is read once per scan (`listing`, two levels).
//! Every row is reported (`Plan.lookalikes`). The rules `otherVendor` and `squashed` can also be offered as removable candidates (`Group::Lookalike`, Weak,
//! pre-ticked like every unblocked row), while `offering` is true: everywhere since `OFFER` went on in 0.11 (docs/lookalike-names.md "Removal").
use crate::env::Env;
use crate::model::{Block, BlockCode, Candidate, Group, Hive, InstalledApp, Lookalike, LookalikeRule, Target};
use crate::orphans::{RootKind, disk, rules};
use crate::paths::{self, is_inside, norm, same_or_inside};
use crate::safety::{Anchors, DATA_DIR_NAMES};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

// shortcut: `suffix` and `noPublisher` stay report only (their labelled rows do not pass the gate, docs/lookalike-names.md); folders only (no registry key by
// look-alike name), two levels only, registry programs only (no forced removal, package, Microsoft program or manager program), the suffixes `-updater`
// and `-desktop` only; upgrade: make a rule removable when its labelled rows pass the protocol's thresholds.

/// The offer switch (docs/lookalike-names.md "The switch"; precedent `firewall::ENABLED`). Off: every row stays in the report and `eval_path` blocks any
/// `Group::Lookalike` row, so the real system's plans are what they were. On since 0.11 (the owner's choice of 2026-12-13,
/// after the re-measurement): every row under LocalLow warns of user data (`likely_data`).
pub const OFFER: bool = true;
/// Set by the lab driver inside Windows Sandbox (after its guest check) and by the read-only measuring callers; nothing in the product's acting code sets it.
static ON: AtomicBool = AtomicBool::new(false);

/// The lab guest tests the offer before `OFFER` flips; outside the guest nothing calls this.
pub fn allow_in_guest() {
    ON.store(true, Ordering::SeqCst);
}

/// Read-only callers (`uni lookalikes`, the real dump's second pass) see the offer to measure it; never called by the GUI or by the acting CLI flows (test).
pub fn measure_only() {
    ON.store(true, Ordering::SeqCst);
}

/// Whether look-alike folders are offered in this process: the switch, the sandbox of the tests, the lab guest, or a measuring run.
pub(crate) fn offering(env: &Env) -> bool {
    OFFER || env.sandbox || ON.load(Ordering::SeqCst)
}

/// Removable rows per plan; the rest stay report rows.
pub(crate) const OFFER_ROWS: usize = 20;
/// Entries one row may hold (12 times the largest true row measured: 828); more is `TooLarge`.
pub(crate) const LOOKALIKE_WALK_MAX: u64 = 10_000;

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

/// The name without the publisher's first word (three letters at least) and a space, in the name's own spelling, and the same lower-cased and split in words.
fn publisher_rest(n: &str, p: &str) -> Option<(String, Vec<String>)> {
    let first = p.split_whitespace().next().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3)?;
    let (ln, lf) = (n.to_lowercase(), first.to_lowercase());
    let rest = ln.strip_prefix(&lf).and_then(|r| r.strip_prefix(' '))?;
    // the rest in the name's own spelling (lowercasing may change a length, so take it by chars)
    let r: String = n.chars().skip(first.chars().count() + 1).collect::<String>().trim().to_string();
    Some((r, rest.split_whitespace().map(str::to_string).collect()))
}

/// Rule 2's extra names: for each name that starts with the first word of a publisher (three letters at least) and a space, the rest, when it can name
/// a program by itself and no other listed program has it as a whole word (`Firefox Developer Edition` keeps `Mozilla\Firefox` out of "Mozilla Firefox").
fn rests(s: &Subject) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in &s.names {
        for p in &s.pubs {
            let Some((r, words)) = publisher_rest(n, p) else { continue };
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

/// The four roots a look-alike folder may lie in, with the key of `Folders::named`.
const ROOTS: [(&str, RootKind); 4] = [("RoamingAppData", RootKind::Roaming), ("LocalAppData", RootKind::Local), ("LocalAppDataLow", RootKind::LocalLow), ("ProgramData", RootKind::ProgramData)];

/// The anchor side: another listed program as the removal sees it. Read only by `claimed_by`; no other rule of `Anchors` reads it.
#[derive(Debug, Clone)]
pub struct Other {
    app: String,
    /// `wide` forms of every name variant.
    names: Vec<String>,
    /// The words of every name variant (`rules::tokens`).
    tokens: Vec<String>,
    /// `wide` forms of the name minus the publisher's first word: no generic-word, sibling or length exclusion.
    rests: Vec<String>,
}

/// Lower case, letters and digits of every script; no minimum length and no refusal of `.`, `+` or `#` (the anchor side is wider than the candidate side).
fn wide(s: &str) -> String {
    rules::squash_name(s)
}

impl Other {
    pub(crate) fn of(o: &InstalledApp) -> Other {
        let names = crate::scan::name_variants(&o.display_name);
        let pubs = o.publisher.as_deref().map(crate::scan::publisher_variants).unwrap_or_default();
        let mut w: Vec<String> = names.iter().map(|n| wide(n)).filter(|n| !n.is_empty()).collect();
        let mut rests: Vec<String> = names.iter().flat_map(|n| pubs.iter().filter_map(|p| publisher_rest(n, p))).map(|(r, _)| wide(&r)).filter(|r| !r.is_empty()).collect();
        let mut tokens: Vec<String> = names.iter().flat_map(|n| rules::tokens(n)).collect();
        for v in [&mut w, &mut rests, &mut tokens] {
            v.sort();
            v.dedup();
        }
        Other { app: o.display_name.clone(), names: w, tokens, rests }
    }
}

/// `c` as another program's folder name may spell it: itself, without `-updater`, without `-desktop` (`wide` forms, never empty).
fn forms(c: &str) -> Vec<String> {
    let a = strip_suffix_ci(c, "-updater");
    let b = strip_suffix_ci(a.unwrap_or(c), "-desktop");
    [Some(c), a, b].into_iter().flatten().map(wide).filter(|f| !f.is_empty()).collect()
}

// shortcut: the anchor side knows registry programs only: a portable tool or a mod manager that keeps a folder named like a game is not an anchor, and the publisher folder of a
// ProgramData row is not either; upgrade: read the tool manager's own list when a label shows a false row.
/// Why the folder is another listed program's (D6 of docs/lookalike-names.md): `comps` are the path's components below its root (`[leaf]` or `[parent, leaf]`),
/// `kids` its direct children, `matched` the words of the target's names that the leaf squash-equals. Strictly wider than `matches`: no exclusion of the
/// candidate side applies here.
pub(crate) fn claimed_by(comps: &[&str], kids: &[&str], matched: &[Vec<String>], others: &[Other]) -> Option<String> {
    let parent = if comps.len() > 1 { Some(wide(comps[0])) } else { None };
    for o in others {
        let hit = |why: &str| Some(format!("{why} {}", o.app));
        // a. equal: a component is the program's name (or its updater or desktop form)
        if comps.iter().any(|c| forms(c).iter().any(|f| o.names.contains(f))) {
            return hit("named like the other program");
        }
        // b. a tool's own parent: `r2modmanPlus-local\LethalCompany` while r2modman is listed
        if let Some(p) = &parent
            && o.names.iter().any(|n| n.chars().count() >= 4 && p.starts_with(n.as_str()))
        {
            return hit("lies in the folder of the other program");
        }
        // c. sibling: every word of the matched name is a word of the other program's name ("Foo Bar Beta" for "Foo Bar")
        if matched.iter().any(|m| !m.is_empty() && m.iter().all(|t| o.tokens.contains(t))) {
            return hit("a sibling of");
        }
        // d. the leaf is the program's name without its publisher's first word
        if let Some(leaf) = comps.last().map(|c| wide(c))
            && !leaf.is_empty()
            && o.rests.contains(&leaf)
        {
            return hit("named like the short name of");
        }
        // e. the folder holds a folder named like the program
        if kids.iter().any(|k| {
            let k = wide(k);
            !k.is_empty() && o.names.contains(&k)
        }) {
            return hit("holds a folder of");
        }
    }
    None
}

/// The folder and file names a game's save data goes by; none is in `DATA_DIR_NAMES` (that would change other candidates).
const SAVE_DIRS: &[&str] = &["saved", "savesystem", "saveslots", "savedata", "savedgames"];
/// A Steam Cloud file: the folder holds a game's saves.
const SAVE_FILE: &str = "steam_autocloud.vdf";

/// The data warning of an offered row: every row under LocalLow (Unity and other engines keep saves there under any name: the owner's choice of
/// 2026-12-13, docs/lookalike-names.md), or the save marks of `data_marks`.
pub(crate) fn likely_data(env: &Env, path: &Path) -> bool {
    place(env, path).is_some_and(|(root, ..)| root == RootKind::LocalLow) || data_marks(path)
}

/// The look-alike-only data check (D7): a bounded walk (`LOOKALIKE_WALK_MAX` entries) for a save folder name or the Steam Cloud file. A read that fails counts as data.
pub(crate) fn data_marks(dir: &Path) -> bool {
    let (mut stack, mut seen) = (vec![dir.to_path_buf()], 0u64);
    while let Some(d) = stack.pop() {
        let Ok(list) = disk::list_dir(&d) else { return true };
        for e in list {
            seen += 1;
            let low = e.name.to_lowercase();
            if (e.is_dir() && SAVE_DIRS.contains(&low.as_str())) || low == SAVE_FILE {
                return true;
            }
            if e.is_dir() && !e.is_link() {
                stack.push(d.join(&e.name));
            }
            if seen > LOOKALIKE_WALK_MAX {
                return false; // the row is `TooLarge` anyway
            }
        }
    }
    false
}

/// Whether `Data\Manifests` of the folder holds an `*.item` (Epic's records of installed games). `Err` when a read fails, a link stands at `Data` or
/// `Manifests`, or a list is too long: the row is `Unverifiable`.
// shortcut: one launcher's record folder; upgrade: read each .item's InstallLocation and block only while one exists; add other launchers' record folders as labels show them.
fn keeps_records(path: &Path, kids: &[disk::Entry], max: usize) -> Result<bool, String> {
    let list = |p: &Path| read_dir_max(p, max);
    let Some(data) = kids.iter().find(|k| k.name.eq_ignore_ascii_case("data")) else { return Ok(false) };
    if data.is_link() {
        return Err("a link stands at Data".into());
    }
    if !data.is_dir() {
        return Ok(false);
    }
    let dp = path.join(&data.name);
    let dk = list(&dp)?;
    let Some(m) = dk.iter().find(|k| k.name.eq_ignore_ascii_case("manifests")) else { return Ok(false) };
    if m.is_link() {
        return Err("a link stands at Manifests".into());
    }
    if !m.is_dir() {
        return Ok(false);
    }
    Ok(list(&dp.join(&m.name))?.iter().any(|e| !e.is_dir() && e.name.to_lowercase().ends_with(".item")))
}

/// The entries of a folder; an error names the folder: a failed read or more than `max` entries (the row is `Unverifiable`).
fn read_dir_max(p: &Path, max: usize) -> Result<Vec<disk::Entry>, String> {
    let l = disk::list_dir(p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    if l.len() > max { Err(format!("{} holds more than {max} entries", p.display())) } else { Ok(l) }
}

/// Where a look-alike folder lies: its root, its parent's name (depth 2) and its own name.
fn place(env: &Env, path: &Path) -> Option<(RootKind, Option<String>, String)> {
    let leaf = path.file_name()?.to_str()?.to_string();
    let parent = path.parent()?;
    for (key, root) in ROOTS {
        let Some(dir) = env.folders.named.get(key) else { continue };
        if norm(parent) == norm(dir) {
            return Some((root, None, leaf));
        }
        if parent.parent().is_some_and(|g| norm(g) == norm(dir)) {
            return Some((root, Some(parent.file_name()?.to_str()?.to_string()), leaf));
        }
    }
    None
}

/// The blocks of a `Group::Lookalike` row (D7), run at scan and at apply with live others: blocks only add to what `path_blocks` found. An unreadable
/// place, a list over the limit or a link where a folder is expected fails closed (`Unverifiable`).
pub(crate) fn problem(ctx: &crate::scan::Ctx, path: &Path) -> Vec<Block> {
    let (env, app) = (ctx.env, ctx.app);
    let one = |code, d: &str| vec![Block { code, detail: d.to_string(), path: None }];
    if !offering(env) {
        return one(BlockCode::Unsupported, "offering folders named like the program is not enabled yet");
    }
    match paths::look_link(path) {
        paths::Look::Dir => {}
        paths::Look::Unknown => return one(BlockCode::Unverifiable, "cannot look at the folder"),
        _ => return one(BlockCode::OutsideAllowedZone, "not a folder"),
    }
    match paths::is_reparse(path) {
        Ok(false) => {}
        Ok(true) => return one(BlockCode::OutsideAllowedZone, "a link, not a folder"),
        Err(e) => return one(BlockCode::Unverifiable, &format!("cannot read the folder: {e}")),
    }
    if !eligible(app, app.id.starts_with(crate::force::ID_PREFIX)) {
        return one(BlockCode::OutsideAllowedZone, "not a look-alike target");
    }
    let Some((root, parent, leaf)) = place(env, path) else { return one(BlockCode::OutsideAllowedZone, "not a look-alike place") };
    if root == RootKind::ProgramData && !app.sources.iter().any(|s| s.hive == Hive::Hklm) {
        return one(BlockCode::OutsideAllowedZone, "a folder shared by every user of a program installed for one user");
    }
    // shortcut: a forged row is judged as `otherVendor` or `squashed` with empty remainders (the publisher-name rests are not known here), so a row of another rule or of a program
    // whose rule needed a remainder is refused; upgrade: carry the rule's inputs in the row if `noPublisher` or `suffix` ever become removable.
    let subject = Subject::new(app, &[]);
    let entry = Entry { path: path.to_path_buf(), name: leaf.clone(), parent: parent.clone(), root };
    if !matches!(matches(&entry, &subject, &[]), Some(LookalikeRule::Squashed | LookalikeRule::OtherVendor)) {
        return one(BlockCode::OutsideAllowedZone, "no longer named like the program");
    }
    let kids = match read_dir_max(path, LIST_MAX) {
        Ok(k) => k,
        Err(e) => return one(BlockCode::Unverifiable, &e),
    };
    let mut out = Vec::new();
    let comps: Vec<&str> = parent.iter().map(String::as_str).chain([leaf.as_str()]).collect();
    let kid_names: Vec<&str> = kids.iter().map(|k| k.name.as_str()).collect();
    let matched: Vec<Vec<String>> = subject.names.iter().filter(|n| same_squash(&leaf, n)).map(|n| rules::tokens(n)).collect();
    if let Some(why) = claimed_by(&comps, &kid_names, &matched, &ctx.anchors.names) {
        out.push(Block { code: BlockCode::SharedWithOtherApp, detail: why, path: None });
    }
    let a = ctx.anchors;
    if let Some(d) = a.dirs.iter().chain(&a.derived_dirs).chain(&a.data_dirs).find(|d| same_or_inside(path, d)) {
        out.push(Block { code: BlockCode::SharedWithOtherApp, detail: format!("inside another app's folder {}", d.display()), path: None });
    }
    if let Some(d) = ctx.install_dir.filter(|d| same_or_inside(path, d) || same_or_inside(d, path)) {
        out.push(Block { code: BlockCode::OutsideAllowedZone, detail: format!("the program's install folder {} is, holds or lies in it", d.display()), path: None });
    }
    match keeps_records(path, &kids, LIST_MAX) {
        Ok(false) => {}
        Ok(true) => out.push(Block { code: BlockCode::SharedWithOtherApp, detail: "holds the install records of other games".into(), path: None }),
        Err(e) => out.push(Block { code: BlockCode::Unverifiable, detail: e, path: None }),
    }
    out
}

/// With the offer on, takes the removable rows (`otherVendor`, `squashed`) out of the report rows: not those inside another removable row (the outer one's walk
/// covers them; they stay reported) and at most `OFFER_ROWS` (the rest stay reported). `rows` are sorted by path. Off: nothing is taken.
pub(crate) fn take_offered(env: &Env, rows: &mut Vec<Lookalike>) -> Vec<Lookalike> {
    if !offering(env) {
        return vec![];
    }
    let removable = |r: &Lookalike| matches!(r.rule, LookalikeRule::Squashed | LookalikeRule::OtherVendor);
    let all: Vec<PathBuf> = rows.iter().filter(|r| removable(r)).map(|r| r.path.clone()).collect();
    let mut taken: Vec<Lookalike> = rows.iter().filter(|r| removable(r) && !all.iter().any(|o| is_inside(&r.path, o))).cloned().collect();
    taken.truncate(OFFER_ROWS);
    rows.retain(|r| !taken.iter().any(|t| norm(&t.path) == norm(&r.path)));
    taken
}

/// One row of the measuring report: the program and one of its look-alike folders, reported or offered.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub app_id: String,
    pub name: String,
    pub publisher: String,
    pub lookalike: Lookalike,
    /// What the removal side makes of the row: `report`, `weak`, `blocked:<code>:<detail>`, `over-limit` or `nested` (docs/lookalike-names.md).
    pub offer: String,
    /// The offered row carries `UserDataLikely` (the data marks of `data_marks`, or the deep walk's).
    pub user_data_likely: bool,
    /// Entries the walk counted (offered rows only).
    pub entries: Option<u64>,
}

/// The rows of one program's plan: the report rows and the offered candidates (`Group::Lookalike`) as one list, sorted by path.
pub fn rows(app: &InstalledApp, plan: &crate::model::Plan) -> Vec<Row> {
    let base = |lookalike: Lookalike, offer: String, user_data_likely: bool, entries: Option<u64>| Row {
        app_id: app.id.clone(),
        name: app.display_name.clone(),
        publisher: app.publisher.clone().unwrap_or_default(),
        lookalike,
        offer,
        user_data_likely,
        entries,
    };
    let offered: Vec<&Candidate> = plan.candidates.iter().filter(|c| c.group == Group::Lookalike).collect();
    let mut out: Vec<Row> = plan
        .lookalikes
        .iter()
        .map(|l| {
            let removable = matches!(l.rule, LookalikeRule::Squashed | LookalikeRule::OtherVendor);
            // a removable rule still in the report while rows are offered was dropped: inside an offered row, or beyond the plan's limit
            let nested = offered.iter().any(|c| matches!(&c.target, Target::Path { path, .. } if is_inside(&l.path, path)));
            let offer = if !removable || offered.is_empty() { "report" } else if nested { "nested" } else { "over-limit" };
            base(l.clone(), offer.into(), l.user_data, None)
        })
        .collect();
    for c in offered {
        let Target::Path { path, .. } = &c.target else { continue };
        let rule = c.evidence.iter().find(|e| e.code == crate::model::EvidenceCode::Lookalike).and_then(|e| serde_json::from_value(serde_json::Value::String(e.detail.clone())).ok()).unwrap_or(LookalikeRule::Unknown);
        let likely = c.evidence.iter().any(|e| e.code == crate::model::EvidenceCode::UserDataLikely);
        let offer = c.blocks.first().map_or_else(|| "weak".to_string(), |b| format!("blocked:{}:{}", serde_json::to_value(b.code).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(), b.detail));
        let entries = match &c.ident {
            crate::model::Ident::Dir { print, .. } => Some(print.files),
            _ => None,
        };
        out.push(base(Lookalike { path: path.clone(), rule, user_data: likely }, offer, likely, entries));
    }
    out.sort_by_key(|r| norm(&r.lookalike.path));
    out
}

const CSV_COLS: [&str; 11] = ["app", "name", "publisher", "path", "rule", "userData", "label", "note", "offer", "userDataLikely", "entries"];

/// The rows as the measuring protocol's CSV (docs/lookalike-names.md): `label` (`true`, `false`, `data`, `unsure`) and `note` are the owner's, empty here; the
/// columns after `note` are new (`offer`, `userDataLikely`, `entries`) and the older ones are unchanged.
/// Every cell goes through `orphans::csv_cell` (control and bidi characters removed, a leading `= + - @` quoted).
pub fn csv(rows: &[Row]) -> String {
    let line = |cells: &[&str]| cells.iter().map(|c| crate::orphans::csv_cell(c)).collect::<Vec<_>>().join(",") + "\n";
    let mut out = line(&CSV_COLS);
    for r in rows {
        let rule = serde_json::to_value(r.lookalike.rule).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let entries = r.entries.map(|n| n.to_string()).unwrap_or_default();
        out += &line(&[
            r.app_id.as_str(),
            r.name.as_str(),
            r.publisher.as_str(),
            &r.lookalike.path.to_string_lossy(),
            &rule,
            if r.lookalike.user_data { "1" } else { "" },
            "",
            "",
            &r.offer,
            if r.user_data_likely { "1" } else { "" },
            &entries,
        ]);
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

    /// The rows measured on the owner's machine (docs/lookalike-names.md): the program, its publisher, where the folder lies and the rule that names it.
    fn measured() -> Vec<Found<'static>> {
        use LookalikeRule::*;
        use RootKind::*;
        vec![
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
        ]
    }

    #[test]
    fn rules_find_the_measured_folders() {
        let table = measured();
        for (name, publisher, root, parent, leaf, want) in &table {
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

    // ---- the removal side (docs/lookalike-names.md "Removal") ----

    fn claimed(others: &[&str], comps: &[&str], kids: &[&str], matched: &[&str]) -> bool {
        let others: Vec<Other> = others.iter().map(|n| Other::of(&app(n, None))).collect();
        let matched: Vec<Vec<String>> = if matched.is_empty() { vec![] } else { matched.iter().map(|n| rules::tokens(n)).collect() };
        claimed_by(comps, kids, &matched, &others).is_some()
    }

    /// The anchor side is a superset of the candidate side: every row a rule names for a program is claimed when that program is the other one, and the
    /// decoys refused only by an exclusion of the candidate side (the exclusions never apply here) are claimed too. Decoys of the new rules b and c.
    #[test]
    fn anchor_side_is_strictly_wider() {
        for (name, publisher, _, parent, leaf, rule) in measured() {
            let o = Other::of(&app(name, publisher));
            let comps: Vec<&str> = parent.into_iter().chain([leaf]).collect();
            assert!(claimed_by(&comps, &[], &[], std::slice::from_ref(&o)).is_some(), "{name} -> {parent:?}\\{leaf} ({rule:?}) is not claimed");
        }
        type Excl<'a> = (&'a str, Option<&'a str>, &'a [&'a str]);
        let excluded: &[Excl] = &[
            ("Py Thon", None, &["Programs", "Python"]),
            ("Edge Web", None, &["Microsoft", "EdgeWeb"]),
            ("Py Thon", None, &["uv", "python"]),
            ("Minecraft", None, &[".minecraft"]),
            ("Notepad++", None, &["Notepad"]),
            ("Notepad++", None, &["Notepad++"]),
            ("AMD Software", Some("AMD"), &["Software"]),
            ("Riot Client", Some("Riot Games, Inc."), &["Riot Games", "Client"]),
            ("Python Launcher", Some("Python Software Foundation"), &["Launcher"]),
            ("Opera Stable", Some("Opera Software"), &["Opera Software", "Stable"]),
            ("Яндекс Диск", Some("Яндекс"), &["Яндекс", "Диск"]),
            ("Mozilla Firefox", Some("Mozilla"), &["Mozilla", "Firefox"]),
            ("Adobe Acrobat", Some("Adobe"), &["Adobe", "Acrobat"]),
            ("Ab1", None, &["AB 1"]),
        ];
        for (name, publisher, comps) in excluded {
            let o = Other::of(&app(name, *publisher));
            assert!(claimed_by(comps, &[], &[], std::slice::from_ref(&o)).is_some(), "{name} -> {comps:?} is refused by an exclusion of the candidate side only");
        }
        // an unrelated program, a different spelling and a short name claim nothing
        assert!(!claimed(&["Another Vendor"], &["Acme", "Ledger Pad"], &[], &[]));
        assert!(!claimed(&["Claude"], &["Claude-3p"], &[], &[]));
        assert!(!claimed(&["Lab"], &["Labrador", "Thing"], &[], &[]), "rule b needs 4 letters");
        // b: a tool's own parent (`r2modmanPlus-local\LethalCompany` while r2modman is listed)
        assert!(claimed(&["r2modman"], &["r2modmanPlus-local", "LethalCompany"], &[], &[]));
        // c: "Foo Bar Beta" is a sibling of "Foo Bar"; "Foo" is not
        assert!(claimed(&["Foo Bar Beta"], &["FooBar"], &[], &["Foo Bar"]));
        assert!(claimed(&["Foo Bar Dedicated Server"], &["Studio", "Foo Bar"], &[], &["Foo Bar"]));
        assert!(!claimed(&["Foo"], &["FooBar"], &[], &["Foo Bar"]));
        // e: the folder holds a folder named like the other program
        assert!(claimed(&["Foo Bar"], &["Wrapper"], &["foo-bar"], &[]));
        assert!(!claimed(&["Foo Bar"], &["Wrapper"], &["cache"], &[]));
        // an empty key never matches
        assert!(!claimed(&["--"], &["++"], &["--"], &[]));
    }

    fn sandbox_env(t: &Path, tag: &str) -> Env {
        Env::sandbox(&crate::paths::canonical(t).unwrap(), tag)
    }

    fn ctx_of<'a>(env: &'a Env, app: &'a InstalledApp, anchors: &'a Anchors, install: Option<&'a Path>) -> crate::scan::Ctx<'a> {
        crate::scan::Ctx { env, app, launch: None, install_dir: install, ref_dir: None, anchors, data_volume: Ok(0), msi: None, theirs: Default::default() }
    }

    fn mk(p: &Path) -> PathBuf {
        std::fs::create_dir_all(p).unwrap();
        p.to_path_buf()
    }

    fn codes(b: &[Block]) -> Vec<(BlockCode, String)> {
        b.iter().map(|b| (b.code, b.detail.clone())).collect()
    }

    fn has(b: &[Block], code: BlockCode, text: &str) -> bool {
        b.iter().any(|b| b.code == code && b.detail.contains(text))
    }

    #[test]
    fn problem_refuses_other_places() {
        let t = tempfile::tempdir().unwrap();
        let env = sandbox_env(t.path(), "lk_prob");
        let (ro, lo, pd) = (env.folders.named["RoamingAppData"].clone(), env.folders.named["LocalAppData"].clone(), env.folders.named["ProgramData"].clone());
        let a = app("Acme Ledger Pad", Some("Acme Software, Inc."));
        let no = Anchors::default();
        let run = |app: &InstalledApp, env: &Env, p: &Path| problem(&ctx_of(env, app, &no, None), p);
        // the control: a squashed folder in Local, an otherVendor folder in Roaming
        let ok = mk(&lo.join("AcmeLedgerPad"));
        assert!(run(&a, &env, &ok).is_empty());
        assert!(run(&a, &env, &mk(&ro.join("Other Vendor").join("Acme Ledger Pad"))).is_empty());
        // depth 3, outside the roots, a file, a folder that no longer matches
        assert!(has(&run(&a, &env, &mk(&lo.join("A").join("B").join("AcmeLedgerPad"))), BlockCode::OutsideAllowedZone, "not a look-alike place"));
        assert!(has(&run(&a, &env, &mk(&t.path().join("AcmeLedgerPad"))), BlockCode::OutsideAllowedZone, "not a look-alike place"));
        std::fs::write(lo.join("AcmeLedgerPad2"), b"x").unwrap();
        assert!(has(&run(&a, &env, &lo.join("AcmeLedgerPad2")), BlockCode::OutsideAllowedZone, "not a folder"));
        assert!(has(&run(&a, &env, &mk(&lo.join("AcmeLedgerPadX"))), BlockCode::OutsideAllowedZone, "no longer named like"));
        assert!(has(&run(&a, &env, &lo.join("gone")), BlockCode::OutsideAllowedZone, "not a folder"));
        // a forced removal and a Microsoft program are no targets
        let mut forced = a.clone();
        forced.id = format!("{}x", crate::force::ID_PREFIX);
        assert!(has(&run(&forced, &env, &ok), BlockCode::OutsideAllowedZone, "not a look-alike target"));
        let ms = app("Acme Ledger Pad", Some("Microsoft Corporation"));
        assert!(has(&run(&ms, &env, &ok), BlockCode::OutsideAllowedZone, "not a look-alike target"));
        // a link at the place
        let elsewhere = mk(&t.path().join("elsewhere"));
        let named = app("Acme Ledger Pad Link", None);
        let link = lo.join("AcmeLedgerPadLink");
        crate::paths::make_junction(&link, &elsewhere).unwrap();
        assert!(has(&run(&named, &env, &link), BlockCode::OutsideAllowedZone, "a link"));
        // ProgramData only for a program with an HKLM source
        let shared = mk(&pd.join("Other Vendor").join("Acme Ledger Pad"));
        assert!(has(&run(&a, &env, &shared), BlockCode::OutsideAllowedZone, "shared by every user"));
        let mut machine = a.clone();
        machine.sources = vec![crate::model::RegPath::new(Hive::Hklm, crate::model::View::V64, r"SOFTWARE\Acme")];
        assert!(run(&machine, &env, &shared).is_empty());
        // with the switch off the offer is off outside the sandbox, the lab guest and a measuring run
        let mut real = env.clone();
        real.sandbox = false;
        assert!(!ON.load(Ordering::SeqCst), "no test in this process switches the offer on");
        if OFFER {
            assert!(run(&a, &real, &ok).is_empty(), "the switch is on: the real system is judged like the sandbox");
        } else {
            assert_eq!(codes(&run(&a, &real, &ok)), [(BlockCode::Unsupported, "offering folders named like the program is not enabled yet".to_string())]);
        }
        // the install folder is, holds or lies in it
        let ctx = ctx_of(&env, &a, &no, Some(ok.as_path()));
        assert!(has(&problem(&ctx, &ok), BlockCode::OutsideAllowedZone, "install folder"));
        let ctx = ctx_of(&env, &a, &no, Some(lo.as_path()));
        assert!(has(&problem(&ctx, &ok), BlockCode::OutsideAllowedZone, "install folder"));
    }

    #[test]
    fn problem_sees_the_other_programs() {
        let t = tempfile::tempdir().unwrap();
        let env = sandbox_env(t.path(), "lk_other");
        let (ro, lo) = (env.folders.named["RoamingAppData"].clone(), env.folders.named["LocalAppData"].clone());
        let a = app("Foo Bar", Some("Studio Foo"));
        let folder = mk(&lo.join("FooBar"));
        let inner = mk(&ro.join("Studio").join("Foo Bar"));
        let blocked = |others: &[InstalledApp], p: &Path| {
            let anchors = crate::scan::anchors_of(&env, others);
            problem(&ctx_of(&env, &a, &anchors, None), p)
        };
        assert!(blocked(&[app("Unrelated Tool", None)], &folder).is_empty());
        // a twin (one game listed twice), a sibling, and a program whose own folder is this one
        assert!(has(&blocked(&[app("Foo Bar", None)], &folder), BlockCode::SharedWithOtherApp, "Foo Bar"));
        assert!(has(&blocked(&[app("Foo Bar Beta", None)], &folder), BlockCode::SharedWithOtherApp, "sibling"));
        assert!(has(&blocked(&[app("Foo Bar Demo", None)], &inner), BlockCode::SharedWithOtherApp, "sibling"));
        // a folder that lies in another program's look-alike folder, a tool prefix parent, a folder holding another program's folder
        let in_other = mk(&lo.join("Foo-Bar-Beta").join("FooBar"));
        assert!(has(&blocked(&[app("FooBar Beta", None)], &in_other), BlockCode::SharedWithOtherApp, "named like"));
        let tool = mk(&lo.join("r2modmanPlus-local").join("FooBar"));
        assert!(has(&blocked(&[app("r2modman", None)], &tool), BlockCode::SharedWithOtherApp, "lies in the folder"));
        mk(&folder.join("Second Game"));
        assert!(has(&blocked(&[app("Second Game", None)], &folder), BlockCode::SharedWithOtherApp, "holds a folder"));
        // another program's install folder, and its settings folder, hold the row
        let mut host = app("Host Program", None);
        host.install_location = Some(folder.clone());
        assert!(has(&blocked(&[host], &folder), BlockCode::SharedWithOtherApp, "another app"));
    }

    #[test]
    fn problem_reads_fail_closed() {
        let t = tempfile::tempdir().unwrap();
        let root = mk(&t.path().join("r"));
        // a list that cannot be read, or is too long
        assert!(read_dir_max(&t.path().join("none"), 10).is_err());
        for i in 0..4 {
            std::fs::write(root.join(format!("f{i}")), b"x").unwrap();
        }
        assert!(read_dir_max(&root, 3).unwrap_err().contains("more than 3"));
        assert_eq!(read_dir_max(&root, 4).unwrap().len(), 4);
        // Data and Manifests: absent, a file, a link, a list that is too long
        let kids = |d: &Path| disk::list_dir(d).unwrap();
        assert_eq!(keeps_records(&root, &kids(&root), 100), Ok(false));
        let elsewhere = mk(&t.path().join("elsewhere"));
        let epic = mk(&t.path().join("epic"));
        crate::paths::make_junction(&epic.join("Data"), &elsewhere).unwrap();
        assert!(keeps_records(&epic, &kids(&epic), 100).unwrap_err().contains("link"));
        let epic = mk(&t.path().join("epic2"));
        let data = mk(&epic.join("Data"));
        assert_eq!(keeps_records(&epic, &kids(&epic), 100), Ok(false), "no Manifests");
        crate::paths::make_junction(&data.join("Manifests"), &elsewhere).unwrap();
        assert!(keeps_records(&epic, &kids(&epic), 100).unwrap_err().contains("link"));
        let epic = mk(&t.path().join("epic3"));
        let man = mk(&epic.join("Data").join("Manifests"));
        assert_eq!(keeps_records(&epic, &kids(&epic), 100), Ok(false), "no .item");
        for i in 0..3 {
            std::fs::write(man.join(format!("x{i}.txt")), b"x").unwrap();
        }
        assert!(keeps_records(&epic, &kids(&epic), 2).is_err(), "too long a list is not read as empty");
        std::fs::write(man.join("G1.ITEM"), b"{}").unwrap();
        assert_eq!(keeps_records(&epic, &kids(&epic), 100), Ok(true));
    }

    #[test]
    fn epic_records_block() {
        let t = tempfile::tempdir().unwrap();
        let env = sandbox_env(t.path(), "lk_epic");
        let pd = env.folders.named["ProgramData"].clone();
        let mut a = app("Epic Games Launcher", Some("Epic Games, Inc."));
        a.sources = vec![crate::model::RegPath::new(Hive::Hklm, crate::model::View::V64, r"SOFTWARE\Epic")];
        let folder = mk(&pd.join("Epic").join("EpicGamesLauncher"));
        let no = Anchors::default();
        let run = || problem(&ctx_of(&env, &a, &no, None), &folder);
        assert!(run().is_empty(), "no records: offered");
        let man = mk(&folder.join("Data").join("Manifests"));
        assert!(run().is_empty(), "empty Manifests: offered");
        std::fs::write(man.join("0123.item"), b"{}").unwrap();
        assert!(has(&run(), BlockCode::SharedWithOtherApp, "install records of other games"));
    }

    #[test]
    fn data_marks_find_unreal_and_steam_saves() {
        let t = tempfile::tempdir().unwrap();
        let unreal = mk(&t.path().join("SouthOfMidnight").join("Saved").join("SaveSystem").join("id").join("SaveSlots"));
        std::fs::write(unreal.join("slot.dat"), b"x").unwrap();
        assert!(data_marks(&t.path().join("SouthOfMidnight")));
        let steam = mk(&t.path().join("Game").join("a").join("b"));
        std::fs::write(steam.join("steam_autocloud.vdf"), b"x").unwrap();
        assert!(data_marks(&t.path().join("Game")));
        let logs = mk(&t.path().join("Plain").join("logs"));
        std::fs::write(logs.join("a.log"), b"x").unwrap();
        assert!(!data_marks(&t.path().join("Plain")));
        assert!(data_marks(&t.path().join("missing")), "a read that fails counts as data");
    }

    #[test]
    fn every_locallow_row_warns_of_user_data() {
        let t = tempfile::tempdir().unwrap();
        let env = sandbox_env(t.path(), "lk_low");
        let low = mk(&env.folders.named["LocalAppDataLow"].join("Vendor").join("Game"));
        std::fs::write(low.join("prefs.bin"), b"x").unwrap();
        assert!(!data_marks(&low) && likely_data(&env, &low), "no save mark, still warned under LocalLow");
        let roaming = mk(&env.folders.named["RoamingAppData"].join("Vendor").join("Game"));
        std::fs::write(roaming.join("prefs.bin"), b"x").unwrap();
        assert!(!likely_data(&env, &roaming), "Roaming warns only on save marks");
    }

    fn row(p: &Path, rule: LookalikeRule) -> Lookalike {
        Lookalike { path: p.to_path_buf(), rule, user_data: false }
    }

    #[test]
    fn nested_rows_keep_the_outer_and_the_plan_keeps_twenty() {
        let t = tempfile::tempdir().unwrap();
        let env = sandbox_env(t.path(), "lk_take");
        let lo = env.folders.named["LocalAppData"].clone();
        let outer = lo.join("FooBar");
        let mut rows = vec![row(&outer, LookalikeRule::Squashed), row(&outer.join("Foo Bar"), LookalikeRule::OtherVendor), row(&lo.join("foo-bar-desktop"), LookalikeRule::Suffix), row(&lo.join("Foo Bar Co"), LookalikeRule::NoPublisher)];
        let taken = take_offered(&env, &mut rows);
        assert_eq!(taken.iter().map(|r| &r.path).collect::<Vec<_>>(), [&outer]);
        assert_eq!(rows.len(), 3, "the inner row and the two report-only rules stay reported");
        assert!(rows.iter().all(|r| r.path != outer));
        // twenty rows at most, in order; the rest stay reported
        let mut many: Vec<Lookalike> = (0..25).map(|i| row(&lo.join(format!("Row{i:02}")), LookalikeRule::Squashed)).collect();
        many.sort_by_key(|r| norm(&r.path));
        let taken = take_offered(&env, &mut many);
        assert_eq!(taken.len(), OFFER_ROWS);
        assert_eq!(many.len(), 5);
        assert!(taken.iter().all(|t| many.iter().all(|m| norm(&m.path) > norm(&t.path))));
        // off (the switch off and outside the sandbox): nothing is taken and every row stays
        let mut off = env.clone();
        off.sandbox = false;
        let mut all = vec![row(&outer, LookalikeRule::Squashed)];
        assert_eq!(take_offered(&off, &mut all).is_empty(), !OFFER);
        assert_eq!(all.len(), usize::from(!OFFER));
    }

    /// Only the read-only measuring commands switch the offer on for a process; the GUI and the acting CLI flows never call it.
    #[test]
    fn measure_only_is_not_called_by_acting_code() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let mut files = vec![root.join("crates").join("cli").join("src").join("flow.rs")];
        files.extend(std::fs::read_dir(root.join("src-tauri").join("src")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rs")));
        assert!(files.len() >= 2);
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            assert!(!text.contains("measure_only") && !text.contains("lookalike::allow_in_guest"), "{} switches the look-alike offer on", f.display());
        }
    }

    #[test]
    fn csv_cells_are_sanitised() {
        let rows = [Row {
            app_id: "=1+1".into(),
            name: "a\u{202E}b\"c".into(),
            publisher: "@x".into(),
            lookalike: Lookalike { path: PathBuf::from("C:\\R\\\u{7}x"), rule: LookalikeRule::OtherVendor, user_data: true },
            offer: "blocked:sharedWithOtherApp:=x".into(),
            user_data_likely: true,
            entries: Some(7),
        }];
        let out = csv(&rows);
        let row = out.lines().nth(1).unwrap();
        assert_eq!(row, r#""'=1+1","ab""c","'@x","C:\R\x","otherVendor","1","","","blocked:sharedWithOtherApp:=x","1","7""#);
        assert!(out.starts_with("\"app\",\"name\""));
    }
}
