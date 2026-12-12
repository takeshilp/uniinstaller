//! The packages Windows installs for every new user ("provisioned", docs/provisioned.md). The read side lists them from the registry
//! (`AppxAllUserStore`, readable without rights), checks every name and path as untrusted text and reads display facts from a manifest; the write side
//! asks Windows (`DeprovisionPackageForAllUsersAsync`, `ProvisionPackageForAllUsersAsync`) or, in a sandbox, does the same to the registry stand-in.
//! Nothing here runs against the real system from an agent.
use super::*;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

const MAX_MANIFEST: u64 = 2 * 1024 * 1024;

/// One entry of `AppxAllUserStore\Applications`: a main package or a bundle, as the registry names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Provisioned {
    /// The key name: the bundle's full name for a bundle (`_neutral_~_`).
    pub full_name: String,
    pub family: String,
    pub bundle: bool,
    /// `AppxManifest.xml`, or `AppxMetadata\AppxBundleManifest.xml` for a bundle.
    pub manifest: PathBuf,
    /// The full names below the entry (frameworks it depends on).
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ProvisionedRead {
    pub entries: Vec<Provisioned>,
    /// Families (as `InboxApplications` names them) of the packages that ship in the Windows image.
    pub inbox: Vec<String>,
    /// Families in `Deprovisioned`: Windows (or something else) already stopped installing them for new users.
    pub deprovisioned: Vec<String>,
    /// Entries with an unusable name or path, never listed.
    pub dropped: u32,
    /// Families with two provisioned versions (blocked `PROV_AMBIGUOUS`).
    pub ambiguous: Vec<String>,
}

impl ProvisionedRead {
    pub fn of_family(&self, family: &str) -> Vec<&Provisioned> {
        self.entries.iter().filter(|e| e.family.eq_ignore_ascii_case(family)).collect()
    }
    pub fn is_inbox(&self, family: &str) -> bool {
        self.inbox.iter().any(|f| f.eq_ignore_ascii_case(family))
    }
    pub fn is_deprovisioned(&self, family: &str) -> bool {
        self.deprovisioned.iter().any(|f| f.eq_ignore_ascii_case(family))
    }
    pub fn is_ambiguous(&self, family: &str) -> bool {
        self.ambiguous.iter().any(|f| f.eq_ignore_ascii_case(family))
    }
}

pub const PROV_AMBIGUOUS: &str = "PROV_AMBIGUOUS";

fn file_name_is(p: &Path, n: &str) -> bool {
    p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n))
}

/// `AppxManifest.xml` in a folder named like the full name, or `AppxMetadata\AppxBundleManifest.xml` below such a folder; the path is local and absolute.
fn manifest_ok(path: &Path, full: &str) -> bool {
    let named = |d: Option<&Path>| d.and_then(Path::file_name).is_some_and(|f| f.eq_ignore_ascii_case(full));
    if file_name_is(path, "AppxManifest.xml") {
        named(path.parent())
    } else if file_name_is(path, "AppxBundleManifest.xml") {
        path.parent().is_some_and(|m| file_name_is(m, "AppxMetadata")) && named(path.parent().and_then(Path::parent))
    } else {
        false
    }
}

fn subkey_names(rk: &winreg::RegKey, name: &str) -> Result<Vec<String>> {
    match rk.open_subkey_with_flags(name, KEY_READ) {
        Ok(k) => Ok(k.enum_keys().flatten().collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(Error(format!("cannot read the provisioned list: {e}"))),
    }
}

// shortcut: `Staged`, `DeferredRemoval` and `Config` of `AppxAllUserStore` are not read, and a family in `Deprovisioned` is reported but never offered for re-provisioning; upgrade: when the lab shows they matter.
/// The provisioned list: no rights needed. A missing root is an empty list; an unreadable one is an error, never "nothing provisioned".
pub fn read(env: &Env) -> Result<ProvisionedRead> {
    let mut out = ProvisionedRead::default();
    let rk = match registry::open(&env.provisioned, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(Error(format!("cannot read the provisioned list: {e}"))),
    };
    if let Ok(apps) = rk.open_subkey_with_flags("Applications", KEY_READ) {
        let mut names: Vec<String> = apps.enum_keys().flatten().collect();
        names.sort_by_key(|n| n.to_lowercase());
        for name in names {
            let Ok(k) = apps.open_subkey_with_flags(&name, KEY_READ) else {
                out.dropped += 1;
                continue;
            };
            let manifest = read_string(&k, "Path", false).and_then(|p| clean_path(&p)).filter(|p| manifest_ok(p, &name));
            let (Some(family), Some(manifest)) = (family_of(&name), manifest) else {
                out.dropped += 1;
                continue;
            };
            let bundle = file_name_is(&manifest, "AppxBundleManifest.xml");
            let depends_on = k.enum_keys().flatten().filter(|d| valid_full_name(d)).collect();
            out.entries.push(Provisioned { full_name: name, family, bundle, manifest, depends_on });
        }
    }
    out.inbox = subkey_names(&rk, "InboxApplications")?.iter().filter_map(|n| family_of(n)).collect();
    out.deprovisioned = subkey_names(&rk, "Deprovisioned")?.into_iter().filter(|f| valid_family(f)).collect();
    let mut seen: Vec<String> = Vec::new();
    for e in &out.entries {
        let low = e.family.to_lowercase();
        if seen.contains(&low) {
            if !out.ambiguous.iter().any(|a| a.eq_ignore_ascii_case(&e.family)) {
                out.ambiguous.push(e.family.clone());
            }
        } else {
            seen.push(low);
        }
    }
    Ok(out)
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Display facts from a manifest: a bounded text scan, not an XML parser. Everything read is untrusted text.
// ----------------------------------------------------------------------------------------------------------------------------------------

fn read_manifest(path: &Path) -> Option<String> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::new();
    f.take(MAX_MANIFEST).read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    Some(text.trim_start_matches('\u{feff}').to_string())
}

/// The attribute text of every start tag whose local name (after any `prefix:`) is `name`.
fn tags<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let head = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if !head.starts_with(['/', '?', '!']) && head.rsplit(':').next() == Some(name) {
            out.push(&tag[head.len()..]);
        }
        rest = &rest[end.min(rest.len())..];
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at == 0 || tag[..at].ends_with(char::is_whitespace);
        let after = tag[from..].trim_start();
        if before_ok && let Some(v) = after.strip_prefix('=') {
            let v = v.trim_start();
            let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let body = &v[1..];
            return body.find(q).map(|e| unescape(&body[..e]));
        }
    }
    None
}

/// The text of the first `<name>...</name>` (any prefix), without markup.
fn element(xml: &str, name: &str) -> Option<String> {
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>')?;
        let tag = &rest[..end];
        let head = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        rest = &rest[end + 1..];
        if !tag.ends_with('/') && !head.starts_with(['/', '?', '!']) && head.rsplit(':').next() == Some(name) {
            let t = &rest[..rest.find('<')?];
            return Some(unescape(t.trim()));
        }
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The architectures a bundle's main package may have on this OS, best first.
fn os_archs() -> &'static [&'static str] {
    match std::env::consts::ARCH {
        "aarch64" => &["arm64", "x86", "neutral"],
        "x86" => &["x86", "neutral"],
        _ => &["x64", "x86", "neutral"],
    }
}

/// What the manifest says about a provisioned package, read for the rows that need it (a provisioned-only family, a card, the dialog).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ManifestFacts {
    /// The main package (for a bundle, picked by the OS architecture) and its folder.
    pub main_full_name: Option<String>,
    pub main_dir: Option<PathBuf>,
    pub display_name: Option<String>,
    pub publisher_display: Option<String>,
    pub logo: Option<PathBuf>,
    pub framework: bool,
}

/// `SHLoadIndirectString("@{<full name>?<ms-resource>}")`: the name an `ms-resource:` value stands for. Never in a sandbox (the names there are made up).
fn resolve_resource(full: &str, resource: &str) -> Option<String> {
    use windows::Win32::UI::Shell::SHLoadIndirectString;
    use windows::core::PCWSTR;
    if !resource.starts_with("ms-resource:") || resource.contains(['}', '\0']) {
        return None;
    }
    let src: Vec<u16> = format!("@{{{full}?{resource}}}").encode_utf16().chain(std::iter::once(0)).collect();
    let mut out = vec![0u16; 512];
    // SAFETY: `src` is NUL-terminated and outlives the call; `out` is the writable buffer whose length the call receives.
    unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut out, None).ok()? };
    let n = out.iter().position(|c| *c == 0).unwrap_or(out.len());
    let s = clean(&String::from_utf16_lossy(&out[..n]), 200);
    (!s.is_empty()).then_some(s)
}

// shortcut: display facts come from a bounded text scan of the manifest (2 MB) and `SHLoadIndirectString`, then the package name; upgrade: a real XML read if a manifest defeats the scan.
// shortcut: the main package of a bundle is picked by the OS architecture, then x86, then neutral; upgrade: read what Windows staged for this machine.
pub fn manifest_facts(env: &Env, p: &Provisioned) -> ManifestFacts {
    let mut f = ManifestFacts::default();
    let Some(xml) = read_manifest(&p.manifest) else { return f };
    let main_xml;
    if p.bundle {
        let (Some(ident), Some(fnm)) = (tags(&xml, "Identity").first().copied(), parse_full_name(&p.full_name)) else { return f };
        let Some(name) = attr(ident, "Name").filter(|n| n.eq_ignore_ascii_case(fnm.name)) else { return f };
        let apps: Vec<(String, String)> = tags(&xml, "Package")
            .into_iter()
            .filter(|t| attr(t, "Type").is_none_or(|ty| ty.eq_ignore_ascii_case("application")))
            .filter_map(|t| Some((attr(t, "Version")?, attr(t, "Architecture")?.to_lowercase())))
            .collect();
        let Some((ver, arch)) = os_archs().iter().find_map(|a| apps.iter().find(|(_, x)| x == a)).cloned() else { return f };
        let full = format!("{}_{ver}_{arch}__{}", fnm.name, fnm.publisher_id);
        // the main package sits beside the bundle's folder: ...\WindowsApps\<bundle>\AppxMetadata\AppxBundleManifest.xml
        let dir = p.manifest.parent().and_then(Path::parent).and_then(Path::parent).map(|w| w.join(&full));
        if family_of(&full).as_deref() != Some(p.family.as_str()) || dir.is_none() || name.is_empty() {
            return f;
        }
        let dir = dir.filter(|d| clean_path(&d.to_string_lossy()).is_some());
        main_xml = dir.as_ref().and_then(|d| read_manifest(&d.join("AppxManifest.xml")));
        (f.main_full_name, f.main_dir) = (Some(full), dir);
    } else {
        f.main_full_name = Some(p.full_name.clone());
        f.main_dir = p.manifest.parent().map(Path::to_path_buf);
        main_xml = Some(xml);
    }
    let Some(m) = main_xml else { return f };
    f.framework = element(&m, "Framework").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    f.publisher_display = element(&m, "PublisherDisplayName").map(|s| clean(&s, 200)).filter(|s| !s.is_empty() && !s.starts_with("ms-resource:"));
    f.display_name = element(&m, "DisplayName").map(|s| clean(&s, 200)).filter(|s| !s.is_empty()).and_then(|s| {
        if s.starts_with("ms-resource:") { if env.sandbox { None } else { f.main_full_name.as_deref().and_then(|n| resolve_resource(n, &s)) } } else { Some(s) }
    });
    f.logo = f.main_dir.as_ref().zip(element(&m, "Logo")).and_then(|(d, l)| {
        let rel = l.replace('/', "\\");
        (!rel.is_empty() && !rel.starts_with(['\\', '.']) && !rel.contains("..") && !rel.contains(':')).then(|| d.join(rel))
    });
    f
}

/// A provisioned-only family as a program-list row (hidden kind `provisionedOnly`): the manifest's facts, `signature: Unknown` without rights, the main
/// package's folder as the installed path so the logo, the size and the icon work.
pub(crate) fn to_app(env: &Env, p: &Provisioned, block: Option<String>, warn: Option<String>) -> Option<InstalledApp> {
    let f = manifest_facts(env, p);
    let full = f.main_full_name.clone().unwrap_or_else(|| p.full_name.clone());
    let fnm = parse_full_name(&full)?;
    let family = p.family.clone();
    Some(InstalledApp {
        shared_component: false,
        manager: None,
        id: app_id(&family),
        key_name: family.clone(),
        sources: vec![],
        display_name: f.display_name.clone().unwrap_or_else(|| fnm.name.to_string()),
        display_version: Some(fnm.version.to_string()),
        publisher: f.publisher_display.clone(),
        install_location: None,
        display_icon: None,
        uninstall_string: None,
        quiet_uninstall_string: None,
        modify_path: None,
        install_date: None,
        estimated_size_kb: None,
        windows_installer: false,
        product_code: None,
        per_user: true,
        hidden: Some(HiddenReason::ProvisionedOnly),
        package: Some(PackageInfo {
            full_name: full.clone(),
            family_name: family,
            name: fnm.name.to_string(),
            publisher: String::new(),
            version: fnm.version.to_string(),
            arch: fnm.arch.to_string(),
            signature: PackageSignature::Unknown,
            framework: f.framework,
            optional: false,
            stub: false,
            dev_mode: false,
            installed_path: f.main_dir.clone(),
            mutable_path: None,
            external_path: None,
            logo: f.logo.clone(),
            app_ids: vec![],
            depends_on: vec![],
            status: None,
            other_users: None,
            installer_uri: None,
            provisioned: Some(ProvisionedInfo { full_name: p.full_name.clone(), manifest: Some(p.manifest.clone()), block, warn }),
        }),
    })
}

/// What the read side alone can say about a provisioned family (no rights): the block code and the warning code.
pub fn read_codes(r: &ProvisionedRead, p: &Provisioned) -> (Option<String>, Option<String>) {
    let block = if r.is_ambiguous(&p.family) {
        Some(PROV_AMBIGUOUS.to_string())
    } else if r.is_inbox(&p.family) {
        Some(PKG_SYSTEM.to_string())
    } else {
        crate::safety::provision_read_block(&p.family).map(str::to_string)
    };
    (block, crate::safety::provision_warn(&p.family).map(str::to_string))
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The stand-in's own state and the facts every flow reads live.
// ----------------------------------------------------------------------------------------------------------------------------------------

/// The stand-in's copies of entries a deprovision left staged: a sibling key of `Applications`.
fn staged_prov(root: &RegPath) -> RegPath {
    root.child("StandInStaged")
}

fn stand_root(env: &Env) -> Result<&RegPath> {
    if env.sandbox { Ok(&env.provisioned) } else { Err(Error("a provisioned stand-in is allowed only in a sandbox".into())) }
}

/// The live registry state of a family: is it provisioned, is it in `Deprovisioned`.
pub fn live(env: &Env, family: &str) -> Result<(bool, bool)> {
    let r = read(env)?;
    Ok((!r.of_family(family).is_empty(), r.is_deprovisioned(family)))
}

/// Some package of the family is staged, as far as this process can tell: its provisioned manifest, a stand-in's staged copy, or the current user's
/// registered package. `None` = cannot tell (not "no"): only the all-users read of the helper says `Some(false)`.
pub fn staged_by_family(env: &Env, family: &str) -> Option<bool> {
    let readable = |m: &Path| match crate::paths::look(m) {
        crate::paths::Look::File => Some(true),
        crate::paths::Look::Absent => Some(false),
        _ => None,
    };
    let r = read(env).ok()?;
    if let Some(e) = r.of_family(family).first() {
        return readable(&e.manifest);
    }
    if env.sandbox
        && let Ok(rk) = registry::open(&staged_prov(&env.provisioned), KEY_READ)
    {
        for n in rk.enum_keys().flatten() {
            if family_of(&n).is_some_and(|f| f.eq_ignore_ascii_case(family))
                && let Ok(k) = rk.open_subkey_with_flags(&n, KEY_READ)
                && let Some(m) = read_string(&k, "Path", false).and_then(|p| clean_path(&p))
            {
                return readable(&m);
            }
        }
    }
    let installed = family_of_registered(env, family)?;
    readable(&installed.join("AppxManifest.xml")).filter(|s| *s)
}

fn family_of_registered(env: &Env, family: &str) -> Option<PathBuf> {
    super::family(env, family).ok().flatten()?.package?.installed_path
}

/// Who has the package: the helper's read (all users). `users` are display names, transient; `unknown` says the answer could not be read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Holders {
    pub users: Vec<String>,
    pub unknown: bool,
    /// Some package of the family is staged for any user (None: could not be read).
    pub staged: Option<bool>,
}

/// Needs administrator rights (or the stand-in). An error, an empty answer for a family that is provisioned, or a failed call is `unknown`.
// shortcut: who has the package is `FindPackagesByPackageFamilyName` (all users) plus `FindUsers` per returned full name; an empty or failed answer counts as unknown, never as nobody; upgrade: when the lab or the owner's script (docs/measure/provisioned.ps1) shows the names Windows returns for a bundle.
pub fn holders(env: &Env, family: &str) -> Result<Holders> {
    if !valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    match stand_root(env) {
        Ok(root) => {
            let mut out = Holders::default();
            let mut found = false;
            for base in [root.child("Applications"), staged_prov(root)] {
                let Ok(rk) = registry::open(&base, KEY_READ) else { continue };
                for n in rk.enum_keys().flatten() {
                    if family_of(&n).is_some_and(|f| f.eq_ignore_ascii_case(family))
                        && let Ok(k) = rk.open_subkey_with_flags(&n, KEY_READ)
                    {
                        found = true;
                        out.users.extend(multi(&k, "Users"));
                        out.unknown |= flag(&k, "UsersUnknown");
                    }
                }
            }
            // a family a current user has registered counts too
            if let Some(full) = registered(env, family)? {
                found = true;
                out.users.push(crate::elevation::user_name().unwrap_or_else(|| "you".into()));
                if let Ok(k) = registry::open(&env.packages.as_ref().map(|p| p.child(&full)).ok_or_else(|| Error("no package stand-in".into()))?, KEY_READ) {
                    out.users.extend(multi(&k, "Users"));
                }
            }
            out.users.sort();
            out.users.dedup();
            out.staged = Some(found);
            Ok(out)
        }
        Err(_) => on_mta(|| live_read::holders(family))?,
    }
}

// shortcut: below Windows build 19041 (`IPackageManager9` missing) deprovisioning is refused with this code; upgrade: a DISM route if old builds matter.
/// Every `FindProvisionedPackages` family, to cross-check the registry list (helper only). `Err(Unsupported)` when Windows is too old.
pub const PROV_UNSUPPORTED: &str = "PROV_UNSUPPORTED";

/// `Some(families)` from Windows itself; the stand-in answers from its registry (and `Unsupported` makes it fail like an old Windows).
pub fn windows_families(env: &Env) -> Result<Vec<String>> {
    match stand_root(env) {
        Ok(root) => {
            if registry::open(root, KEY_READ).ok().is_some_and(|k| flag(&k, "Unsupported")) {
                return Err(Error(PROV_UNSUPPORTED.into()));
            }
            Ok(read(env)?.entries.into_iter().map(|e| e.family).collect())
        }
        Err(_) => on_mta(live_read::families)?,
    }
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The write side.
// ----------------------------------------------------------------------------------------------------------------------------------------

fn entry_values(rk: &winreg::RegKey) -> (Option<u32>, Option<u32>, bool, bool) {
    (read_dword(rk, "FailWith"), read_dword(rk, "Slow"), flag(rk, "RemovesFiles"), flag(rk, "ProvisionFails"))
}

fn sleep_slowly(ms: Option<u32>, pct: &AtomicU32) {
    let mut left = ms.unwrap_or(0);
    pct.store(10, std::sync::atomic::Ordering::Relaxed);
    while left > 0 {
        let step = left.min(25);
        std::thread::sleep(std::time::Duration::from_millis(step as u64));
        left -= step;
    }
}

fn deprovision_stand_in(env: &Env, root: &RegPath, family: &str, pct: &AtomicU32) -> PackageOutcome {
    use std::sync::atomic::Ordering::Relaxed;
    let fail = |code: u32, text: &str| PackageOutcome { hresult: code, error_text: Some(text.into()), ..Default::default() };
    let apps = root.child("Applications");
    let Ok(rk) = registry::open(&apps, KEY_READ) else { return fail(E_NOT_FOUND, "no provisioned packages") };
    let names: Vec<String> = rk.enum_keys().flatten().filter(|n| family_of(n).is_some_and(|f| f.eq_ignore_ascii_case(family))).collect();
    let mut vals = (None, None, false, false);
    for n in &names {
        if let Ok(k) = rk.open_subkey_with_flags(n, KEY_READ) {
            let v = entry_values(&k);
            vals = (vals.0.or(v.0), vals.1.or(v.1), vals.2 || v.2, vals.3 || v.3);
        }
    }
    drop(rk);
    sleep_slowly(vals.1, pct);
    pct.store(50, Relaxed);
    if let Some(code) = vals.0.filter(|c| *c != 0) {
        return fail(code, "the stand-in package manager failed the deprovision");
    }
    for n in &names {
        let key = apps.child(n);
        let folder = registry::open(&key, KEY_READ).ok().and_then(|k| read_string(&k, "Path", false)).and_then(|p| clean_path(&p)).and_then(|m| {
            // the package folder: the manifest's, or the bundle's folder above `AppxMetadata`
            if file_name_is(&m, "AppxBundleManifest.xml") { m.parent().and_then(Path::parent).map(Path::to_path_buf) } else { m.parent().map(Path::to_path_buf) }
        });
        if vals.2 {
            // Windows deleted the staged files at once: only inside the sandbox folder
            if let Some(d) = folder.filter(|d| crate::force::in_sandbox(env, d)) {
                let _ = std::fs::remove_dir_all(d);
            }
        } else if let Ok(node) = registry::capture(&key) {
            let _ = registry::restore_node(&staged_prov(root).child(n), &node);
        }
        if registry::delete_key(&key).is_err() {
            return fail(0x8000_4005, "the stand-in entry could not be removed");
        }
    }
    if registry::create(&root.child("Deprovisioned").child(family), KEY_ALL_ACCESS).is_err() {
        return fail(0x8000_4005, "the stand-in Deprovisioned key could not be written");
    }
    pct.store(100, Relaxed);
    PackageOutcome::default()
}

fn provision_stand_in(env: &Env, root: &RegPath, family: &str, pct: &AtomicU32) -> PackageOutcome {
    use std::sync::atomic::Ordering::Relaxed;
    let fail = |code: u32, text: &str| PackageOutcome { hresult: code, error_text: Some(text.into()), ..Default::default() };
    pct.store(10, Relaxed);
    // the newest copy Windows has: the package the current user has registered, else the copy a deprovision left staged
    let registered = registered(env, family).ok().flatten();
    let (full, node, staged_key) = match registered.as_deref().and_then(|f| {
        let dir = super::family(env, family).ok().flatten()?.package?.installed_path?;
        Some((f.to_string(), dir.join("AppxManifest.xml")))
    }) {
        Some((full, manifest)) => (full, None, Some(manifest)),
        None => {
            let Ok(rk) = registry::open(&staged_prov(root), KEY_READ) else { return fail(E_NOT_FOUND, "no package of the family is staged") };
            let Some(n) = rk.enum_keys().flatten().find(|n| family_of(n).is_some_and(|f| f.eq_ignore_ascii_case(family))) else { return fail(E_NOT_FOUND, "no package of the family is staged") };
            let Ok(node) = registry::capture(&staged_prov(root).child(&n)) else { return fail(E_NOT_FOUND, "no package of the family is staged") };
            (n, Some(node), None)
        }
    };
    if let Some(node) = &node
        && node.values.iter().any(|v| v.name == "ProvisionFails" && v.data.first() == Some(&1))
    {
        return fail(0x8007_0070, "the stand-in package manager failed the provisioning (not enough space on the system volume)");
    }
    let key = root.child("Applications").child(&full);
    let made = match (node, staged_key) {
        (Some(node), _) => registry::restore_node(&key, &node).is_ok(),
        (None, Some(manifest)) => registry::create(&key, KEY_ALL_ACCESS).ok().is_some_and(|k| registry::set_string(&k, "Path", &manifest.to_string_lossy(), false).is_ok() && registry::set_string(&k, "Regions", "all", false).is_ok()),
        _ => false,
    };
    if !made {
        return fail(0x8000_4005, "the stand-in entry could not be written");
    }
    let _ = registry::delete_key(&staged_prov(root).child(&full));
    let _ = registry::delete_key(&root.child("Deprovisioned").child(family));
    pct.store(100, Relaxed);
    PackageOutcome::default()
}

/// Windows stops installing the family for new users (`DeprovisionPackageForAllUsersAsync`); existing users keep it. Waits like `msix::remove`.
pub fn deprovision(env: &Env, family: &str, opts: &crate::native::RunOptions) -> Result<PackageOutcome> {
    debug_guard(env)?;
    if !valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    let (stand, env2, fam) = (stand_root(env).ok().cloned(), env.clone(), family.to_string());
    flight(family, opts, move |pct| match &stand {
        Some(root) => deprovision_stand_in(&env2, root, &fam, pct),
        None => in_mta(|| live_write::deprovision(&fam, pct)),
    })
}

/// Windows installs the family for new users again (`ProvisionPackageForAllUsersAsync`); the package must be staged. Never called for a family that is
/// provisioned already (that would be a clean reprovision).
pub fn provision(env: &Env, family: &str, opts: &crate::native::RunOptions) -> Result<PackageOutcome> {
    debug_guard(env)?;
    if !valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    let (stand, env2, fam) = (stand_root(env).ok().cloned(), env.clone(), family.to_string());
    flight(family, opts, move |pct| match &stand {
        Some(root) => provision_stand_in(&env2, root, &fam, pct),
        None => in_mta(|| live_write::provision(&fam, pct)),
    })
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Windows: the live reads and the two calls.
// ----------------------------------------------------------------------------------------------------------------------------------------

mod live_read {
    use super::*;
    use windows::Management::Deployment::{PackageInstallState, PackageManager};
    use windows::core::HSTRING;

    /// `FindProvisionedPackages` families. An old Windows (no `IPackageManager9`) is `PROV_UNSUPPORTED`.
    pub fn families() -> Result<Vec<String>> {
        let m = PackageManager::new()?;
        match m.FindProvisionedPackages() {
            Ok(list) => Ok(list.into_iter().filter_map(|p| p.Id().ok()).filter_map(|i| i.FamilyName().ok()).map(|f| f.to_string()).collect()),
            Err(e) if e.code().0 as u32 == 0x8000_4002 => Err(Error(PROV_UNSUPPORTED.into())),
            Err(e) => Err(Error(format!("cannot read the provisioned packages from Windows: {}", e.message()))),
        }
    }

    fn account(sid: &str) -> String {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
        use windows::Win32::Security::{LookupAccountSidW, PSID, SID_NAME_USE};
        use windows::core::{PCWSTR, PWSTR};
        let w: Vec<u16> = sid.encode_utf16().chain(std::iter::once(0)).collect();
        let mut psid = PSID::default();
        // SAFETY: `w` is NUL-terminated; the SID allocated by the call is freed below; the buffers are sized by the lengths passed.
        unsafe {
            if ConvertStringSidToSidW(PCWSTR(w.as_ptr()), &mut psid).is_err() {
                return sid.to_string();
            }
            let (mut nl, mut dl) = (256u32, 256u32);
            let (mut name, mut domain) = (vec![0u16; 256], vec![0u16; 256]);
            let mut kind = SID_NAME_USE::default();
            let ok = LookupAccountSidW(PCWSTR::null(), psid, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(domain.as_mut_ptr())), &mut dl, &mut kind).is_ok();
            let _ = LocalFree(Some(HLOCAL(psid.0)));
            if ok { String::from_utf16_lossy(&name[..nl as usize]) } else { sid.to_string() }
        }
    }

    pub fn holders(family: &str) -> Result<Holders> {
        let m = PackageManager::new()?;
        let mut out = Holders::default();
        let list = match m.FindPackagesByPackageFamilyName(&HSTRING::from(family)) {
            Ok(l) => l,
            Err(_) => {
                out.unknown = true;
                return Ok(out);
            }
        };
        let packages: Vec<_> = list.into_iter().collect();
        if packages.is_empty() {
            out.staged = Some(false);
            out.unknown = true;
            return Ok(out);
        }
        out.staged = Some(true);
        for p in packages {
            let Some(full) = p.Id().ok().and_then(|i| i.FullName().ok()) else {
                out.unknown = true;
                continue;
            };
            match m.FindUsers(&full) {
                Ok(users) => {
                    for u in users {
                        if u.InstallState().is_ok_and(|s| s == PackageInstallState::Installed)
                            && let Ok(sid) = u.UserSecurityId()
                        {
                            out.users.push(account(&sid.to_string()));
                        }
                    }
                }
                Err(_) => out.unknown = true,
            }
        }
        out.users.sort();
        out.users.dedup();
        Ok(out)
    }
}

mod live_write {
    use super::*;
    use windows::Management::Deployment::{DeploymentProgress, DeploymentResult, PackageManager};
    use windows::core::HSTRING;
    use windows_future::{AsyncOperationProgressHandler, IAsyncOperationWithProgress};

    fn judge(r: windows::core::Result<DeploymentResult>) -> PackageOutcome {
        match r {
            Ok(res) => {
                let code = res.ExtendedErrorCode().map(|h| h.0 as u32).unwrap_or(0);
                let text = res.ErrorText().map(|t| t.to_string()).ok().filter(|t| !t.is_empty());
                PackageOutcome { hresult: code, error_text: if code != 0 { text.or_else(|| Some("Windows reported an error without text".into())) } else { None }, activity_id: res.ActivityId().ok().map(|g| format!("{g:?}")), ..Default::default() }
            }
            Err(e) => PackageOutcome { hresult: e.code().0 as u32, error_text: Some(e.message()), ..Default::default() },
        }
    }

    fn run(call: impl FnOnce(&PackageManager) -> windows::core::Result<IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress>>, pct: &Arc<AtomicU32>) -> PackageOutcome {
        let started = (|| -> windows::core::Result<_> {
            let m = PackageManager::new()?;
            let op = call(&m)?;
            let p = pct.clone();
            op.SetProgress(&AsyncOperationProgressHandler::new(move |_, progress: windows::core::Ref<DeploymentProgress>| {
                if let Some(x) = progress.as_ref() {
                    p.store(x.percentage, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            }))?;
            Ok(op)
        })();
        match started {
            Err(e) if e.code().0 as u32 == 0x8000_4002 => PackageOutcome { hresult: 0x8000_4002, error_text: Some(PROV_UNSUPPORTED.into()), ..Default::default() },
            Err(e) => PackageOutcome { hresult: e.code().0 as u32, error_text: Some(e.message()), ..Default::default() },
            Ok(op) => judge(op.join()),
        }
    }

    pub fn deprovision(family: &str, pct: &Arc<AtomicU32>) -> PackageOutcome {
        let h = HSTRING::from(family);
        run(|m| m.DeprovisionPackageForAllUsersAsync(&h), pct)
    }

    pub fn provision(family: &str, pct: &Arc<AtomicU32>) -> PackageOutcome {
        let h = HSTRING::from(family);
        run(|m| m.ProvisionPackageForAllUsersAsync(&h), pct)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Bundle xmlns="http://schemas.microsoft.com/appx/2013/bundle" xmlns:b4="http://schemas.microsoft.com/appx/2018/bundle">
  <Identity Name="Sandbox.Bundle" Publisher="CN=X" Version="2026.1005.1447.0" />
  <Packages>
    <Package Type="resource" Version="19.0.0.0" Architecture="neutral" ResourceId="de"><Resources><Resource Language="de"/></Resources></Package>
    <Package Type="application" Version="19.1.0.0" Architecture="arm64" FileName="a.msix" />
    <Package Type="application" Version="19.2.0.0" Architecture="x64" FileName="b.msix" />
    <b4:Package Type="application" Version="19.3.0.0" Architecture="x86" FileName="c.msix" />
  </Packages>
</Bundle>"#;

    #[test]
    fn manifest_scan_reads_tags_attributes_and_text() {
        let t = tags(BUNDLE, "Package");
        assert_eq!(t.len(), 4, "a prefixed tag counts, the closing tag and Packages do not");
        assert_eq!(attr(t[2], "Architecture").as_deref(), Some("x64"));
        assert_eq!(attr(t[2], "Archi"), None, "a name is a whole word");
        assert_eq!(attr(tags(BUNDLE, "Identity")[0], "Name").as_deref(), Some("Sandbox.Bundle"));
        let m = "<Package><Properties><DisplayName>A &amp; B</DisplayName><Logo>Assets\\x.png</Logo><Framework>true</Framework></Properties></Package>";
        assert_eq!(element(m, "DisplayName").as_deref(), Some("A & B"));
        assert_eq!(element(m, "Framework").as_deref(), Some("true"));
        assert_eq!(element(m, "Missing"), None);
        assert_eq!(attr(" a = 'v' b=\"w\"", "b").as_deref(), Some("w"));
    }

    #[test]
    fn manifest_paths_must_name_their_package() {
        let full = "Sandbox.Bundle_2026.1005.1447.0_neutral_~_sbxtest3d8bbw";
        assert!(manifest_ok(Path::new(&format!(r"C:\WindowsApps\{full}\AppxMetadata\AppxBundleManifest.xml")), full));
        assert!(manifest_ok(Path::new(&format!(r"C:\WindowsApps\{full}\AppxManifest.xml")), full));
        assert!(!manifest_ok(Path::new(r"C:\WindowsApps\Other\AppxManifest.xml"), full), "another folder");
        assert!(!manifest_ok(Path::new(&format!(r"C:\WindowsApps\{full}\x.exe")), full), "another file");
        assert!(!manifest_ok(Path::new(&format!(r"C:\WindowsApps\{full}\Meta\AppxBundleManifest.xml")), full), "a bundle manifest needs AppxMetadata");
    }

    #[test]
    fn bundle_main_package_by_arch() {
        // the first of the OS's architectures that the bundle has
        let apps = [("19.1.0.0", "arm64"), ("19.2.0.0", "x64"), ("19.3.0.0", "x86")];
        let pick = |archs: &[&str]| archs.iter().find_map(|a| apps.iter().find(|(_, x)| x == a)).copied();
        assert_eq!(pick(&["x64", "x86", "neutral"]), Some(("19.2.0.0", "x64")));
        assert_eq!(pick(&["arm64", "x86", "neutral"]), Some(("19.1.0.0", "arm64")));
        assert_eq!(pick(&["neutral"]), None);
        assert!(!os_archs().is_empty());
    }
}
