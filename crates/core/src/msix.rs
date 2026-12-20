//! Store and MSIX packages as a second program source (docs/store-apps.md). Named `msix` because `store.rs` is the protected store.
//! The read side lives here: identity validation, the list of the current user's packages, the stand-in the sandbox uses instead of the
//! package manager, and the checks that need only reading (running, servicing, registered). Nothing here removes, stages, registers or
//! provisions a package; every WinRT call runs on a worker thread of the multithreaded apartment (`on_mta`).
use crate::env::Env;
use crate::model::*;
use crate::paths::{canonical, is_inside, is_local_abs};
use crate::registry::{self, read_dword, read_string};
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use winreg::enums::*;

pub mod provisioned;

/// `msix:<family>` for operations. Side-by-side frameworks have read-only `msix:<full name>` list rows.
pub const ID_PREFIX: &str = "msix:";

// ----------------------------------------------------------------------------------------------------------------------------------------
// Identity validation. Everything Windows (or the sandbox stand-in) tells us about a package becomes a path, a URI or an API argument
// somewhere, so a name is checked again wherever it is used.
// ----------------------------------------------------------------------------------------------------------------------------------------

const MAX_ID: usize = 200;
const ARCHS: [&str; 5] = ["x86", "x64", "arm", "arm64", "neutral"];

fn name_ok(n: &str) -> bool {
    (3..=50).contains(&n.len()) && !n.contains("..") && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn publisher_id_ok(p: &str) -> bool {
    p.len() == 13 && p.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'h' | b'j' | b'k' | b'm' | b'n' | b'p'..=b't' | b'v'..=b'z'))
}

/// `^[A-Za-z0-9.-]{3,50}_[0-9a-hjkmnp-tv-z]{13}$`, no `..`.
pub fn valid_family(f: &str) -> bool {
    f.len() <= MAX_ID && f.split_once('_').is_some_and(|(n, p)| name_ok(n) && publisher_id_ok(p))
}

/// The parts of a valid full name: name, version, architecture, resource id, publisher id.
pub struct FullName<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub arch: &'a str,
    pub resource: &'a str,
    pub publisher_id: &'a str,
}

impl FullName<'_> {
    pub fn family(&self) -> String {
        format!("{}_{}", self.name, self.publisher_id)
    }
}

/// Five `_`-separated parts: name, `\d+(\.\d+){3}`, a known architecture, a resource id `[A-Za-z0-9.-~]*`, the publisher id.
pub fn parse_full_name(full: &str) -> Option<FullName<'_>> {
    if full.len() > MAX_ID {
        return None;
    }
    let p: Vec<&str> = full.split('_').collect();
    let [name, version, arch, resource, publisher_id] = p[..] else { return None };
    let v: Vec<&str> = version.split('.').collect();
    let version_ok = v.len() == 4 && v.iter().all(|x| !x.is_empty() && x.len() <= 5 && x.bytes().all(|b| b.is_ascii_digit()));
    let ok = name_ok(name)
        && version_ok
        && ARCHS.contains(&arch)
        && resource.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'~'))
        && !resource.contains("..")
        && publisher_id_ok(publisher_id);
    ok.then_some(FullName { name, version, arch, resource, publisher_id })
}

pub fn valid_full_name(full: &str) -> bool {
    parse_full_name(full).is_some()
}

/// The family of a valid full name.
pub fn family_of(full: &str) -> Option<String> {
    parse_full_name(full).map(|f| f.family())
}

/// `msix:<family>` with a valid family: the kind of an operation or app id, derived from the id alone (an operation re-saved by an older
/// build has lost `app.package` and `launch.package_full_name`, the id stays).
pub fn family_of_id(id: &str) -> Option<&str> {
    id.strip_prefix(ID_PREFIX).filter(|f| valid_family(f))
}

pub fn app_id(family: &str) -> String {
    format!("{ID_PREFIX}{family}")
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The multithreaded apartment. `ComGuard` (shortcuts.rs) and the scan thread are STA; a blocking wait on an async WinRT operation must not
// run there, so every call site runs its work on a worker thread of its own that initialises the MTA and leaves it.
// ----------------------------------------------------------------------------------------------------------------------------------------

/// `f` inside `RoInitialize(RO_INIT_MULTITHREADED)` on the current thread (a worker thread that has no COM state of its own).
fn in_mta<T>(f: impl FnOnce() -> T) -> T {
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    // SAFETY: balanced with RoUninitialize below when it succeeded (S_FALSE also needs the balance).
    let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let out = f();
    if init.is_ok() {
        // SAFETY: the matching call of the successful RoInitialize above, on the same thread.
        unsafe { RoUninitialize() };
    }
    out
}

/// Runs `f` on a new thread inside the multithreaded apartment. A panic of `f` becomes an error.
pub fn on_mta<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T> {
    on_mta_while(f, || ()).1
}

// Run independent work on the caller while WinRT uses its normal MTA thread. No COM object crosses the join.
fn on_mta_while<T: Send, U>(f: impl FnOnce() -> T + Send, caller: impl FnOnce() -> U) -> (U, Result<T>) {
    std::thread::scope(|s| {
        let job = std::thread::Builder::new().spawn_scoped(s, || in_mta(f));
        let other = caller();
        let package = job.map_err(Error::from).and_then(|j| j.join().map_err(|_| Error("the package read thread panicked".into())));
        (other, package)
    })
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// What one package looks like before it is validated: the live reader and the stand-in both produce it, so one validator serves both.
// ----------------------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) struct Raw {
    pub full_name: String,
    pub family: String,
    pub name: String,
    pub publisher: String,
    pub publisher_name: String,
    pub display_name: String,
    pub version: String,
    pub arch: String,
    pub signature: Option<PackageSignature>,
    pub framework: bool,
    pub resource: bool,
    pub bundle: bool,
    pub optional: bool,
    pub stub: bool,
    pub dev_mode: bool,
    pub installed_path: String,
    pub mutable_path: String,
    pub external_path: String,
    pub logo: String,
    pub app_ids: Vec<String>,
    pub depends_on: Vec<String>,
    /// Names of the failing status flags (`modified`, `tampered`, `servicing`...); empty = Windows says the package is fine.
    pub status: Vec<String>,
    /// `YYYYMMDD`, local.
    pub install_date: String,
    pub other_users: Option<u32>,
    pub installer_uri: String,
    /// Whether the app-list read worked: `false` means "unknown", never "no entry".
    pub entries_known: bool,
}

/// Text from Windows or the stand-in as it may be shown: no control characters, at most `n` characters.
fn clean(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(n).collect::<String>().trim().to_string()
}

fn clean_path(s: &str) -> Option<PathBuf> {
    let t = s.trim();
    if t.is_empty() || t.len() > 520 || t.chars().any(char::is_control) {
        return None;
    }
    let p = PathBuf::from(t);
    // `..` components are never part of what Windows reports; a path that has one is not used.
    (is_local_abs(&p) && !t.split(['\\', '/']).any(|c| c == "..")).then_some(p)
}

fn cn_of(subject: &str) -> Option<String> {
    subject.split(',').map(str::trim).find_map(|p| p.strip_prefix("CN=")).map(|c| clean(c.trim_matches('"'), 200)).filter(|c| !c.is_empty())
}

pub const MAX_INSTALLER_URI: usize = 2048;

/// Validates one raw package into the program-list form, or None (the caller counts it as dropped) when the identity is unusable. Resource
/// packages and bundle records are not packages of the list: they give None too, and `Skipped::Quiet` says they are not counted.
pub(crate) fn to_app(r: &Raw) -> std::result::Result<InstalledApp, Skipped> {
    if r.resource || r.bundle {
        return Err(Skipped::Quiet);
    }
    let fnm = parse_full_name(&r.full_name).ok_or(Skipped::Invalid)?;
    let family = fnm.family();
    if !valid_family(&family) || r.family != family || r.name != fnm.name || r.version != fnm.version || r.arch != fnm.arch {
        return Err(Skipped::Invalid);
    }
    let signature = r.signature.unwrap_or(PackageSignature::Unknown);
    let installed_path = clean_path(&r.installed_path);
    let external_path = clean_path(&r.external_path);
    let publisher = clean(&r.publisher, 400);
    let shown = clean(&r.display_name, 200);
    let display_name = if shown.is_empty() || shown.starts_with("ms-resource:") { fnm.name.to_string() } else { shown };
    let publisher_name = clean(&r.publisher_name, 200);
    let app_ids: Vec<String> = r.app_ids.iter().map(|a| clean(a, 64)).filter(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))).collect();
    let hidden = if signature == PackageSignature::System {
        Some(HiddenReason::SystemPackage)
    } else if r.framework {
        Some(HiddenReason::Framework)
    } else if external_path.is_some() {
        Some(HiddenReason::Sparse)
    } else if r.optional {
        Some(HiddenReason::Optional)
    } else if r.stub {
        Some(HiddenReason::Stub)
    } else if r.entries_known && app_ids.is_empty() {
        Some(HiddenReason::NoAppEntry)
    } else {
        None
    };
    let depends_on: Vec<String> = r.depends_on.iter().filter(|d| valid_full_name(d)).cloned().collect();
    let status = (!r.status.is_empty()).then(|| r.status.iter().map(|s| clean(s, 32)).collect::<Vec<_>>().join(","));
    let installer_uri = (!r.installer_uri.is_empty() && r.installer_uri.chars().count() <= MAX_INSTALLER_URI && !r.installer_uri.chars().any(char::is_control)).then(|| r.installer_uri.clone());
    let date_ok = r.install_date.len() == 8 && r.install_date.bytes().all(|b| b.is_ascii_digit());
    Ok(InstalledApp {
        shared_component: false,
        manager: None,
        id: app_id(&family),
        key_name: family.clone(),
        sources: vec![],
        publisher: Some(if publisher_name.is_empty() { cn_of(&publisher).unwrap_or_default() } else { publisher_name }).filter(|p| !p.is_empty()),
        display_name,
        display_version: Some(fnm.version.to_string()),
        install_location: None,
        display_icon: None,
        uninstall_string: None,
        quiet_uninstall_string: None,
        modify_path: None,
        install_date: date_ok.then(|| r.install_date.clone()),
        estimated_size_kb: None,
        windows_installer: false,
        product_code: None,
        per_user: true,
        hidden,
        package: Some(PackageInfo {
            full_name: r.full_name.clone(),
            family_name: family,
            name: fnm.name.to_string(),
            publisher,
            version: fnm.version.to_string(),
            arch: fnm.arch.to_string(),
            signature,
            framework: r.framework,
            optional: r.optional,
            stub: r.stub,
            dev_mode: r.dev_mode,
            installed_path,
            mutable_path: clean_path(&r.mutable_path),
            external_path,
            logo: clean_path(&r.logo),
            app_ids,
            depends_on,
            status,
            other_users: r.other_users,
            installer_uri,
            provisioned: None,
        }),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Skipped {
    /// A resource package or a bundle record: not a package of the list, not counted.
    Quiet,
    /// The identity is unusable: dropped and counted.
    Invalid,
}

/// The result of one read of the package list.
#[derive(Debug, Clone, Default)]
pub struct PackageRead {
    pub apps: Vec<InstalledApp>,
    /// Packages whose identity was unusable (never listed, counted for the real-system check).
    pub dropped: u32,
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The stand-in: `Env.packages` holds one key per full name. A sandbox has it, the real system does not; either mismatch is an error.
// ----------------------------------------------------------------------------------------------------------------------------------------

fn stand_in(env: &Env) -> Result<Option<&crate::model::RegPath>> {
    match (env.sandbox, env.packages.as_ref()) {
        (true, Some(p)) => Ok(Some(p)),
        (false, None) => Ok(None),
        (true, None) => Err(Error("the sandbox has no package stand-in".into())),
        (false, Some(_)) => Err(Error("a package stand-in is allowed only in a sandbox".into())),
    }
}

fn multi(k: &winreg::RegKey, name: &str) -> Vec<String> {
    k.get_value::<Vec<String>, _>(name).unwrap_or_default()
}

fn flag(k: &winreg::RegKey, name: &str) -> bool {
    read_dword(k, name) == Some(1)
}

fn sig_of(s: &str) -> PackageSignature {
    match s.to_ascii_lowercase().as_str() {
        "store" => PackageSignature::Store,
        "developer" => PackageSignature::Developer,
        "enterprise" => PackageSignature::Enterprise,
        "none" => PackageSignature::None,
        "system" => PackageSignature::System,
        _ => PackageSignature::Unknown,
    }
}

fn raw_from_key(full: &str, k: &winreg::RegKey) -> Raw {
    let s = |n: &str| read_string(k, n, false).unwrap_or_default();
    let kinds = multi(k, "Kinds");
    let kind = |x: &str| kinds.iter().any(|v| v.eq_ignore_ascii_case(x));
    let status = s("Status");
    let mut st: Vec<String> = status.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    if flag(k, "Servicing") && !st.iter().any(|x| x == "servicing") {
        st.push("servicing".into());
    }
    Raw {
        full_name: full.to_string(),
        family: s("Family"),
        name: s("Name"),
        publisher: s("Publisher"),
        publisher_name: s("PublisherName"),
        display_name: s("DisplayName"),
        version: s("Version"),
        arch: s("Arch"),
        signature: Some(sig_of(&s("Signature"))),
        framework: kind("framework"),
        resource: kind("resource"),
        bundle: kind("bundle"),
        optional: kind("optional"),
        stub: kind("stub"),
        dev_mode: kind("dev"),
        installed_path: s("InstalledPath"),
        mutable_path: s("MutablePath"),
        external_path: s("ExternalPath"),
        logo: s("Logo"),
        app_ids: multi(k, "AppIds"),
        depends_on: multi(k, "DependsOn"),
        status: st,
        install_date: s("InstalledDate"),
        other_users: read_dword(k, "OtherUsers"),
        installer_uri: s("InstallerUri"),
        entries_known: true,
    }
}

fn read_stand_in(root: &crate::model::RegPath) -> Result<Vec<Raw>> {
    let Ok(rk) = registry::open(root, KEY_READ) else { return Ok(vec![]) };
    stand_in_entries(&rk)
}

fn stand_in_entries(rk: &winreg::RegKey) -> Result<Vec<Raw>> {
    let mut out = Vec::new();
    let mut names = rk.enum_keys().collect::<std::io::Result<Vec<_>>>()?;
    names.sort_by_key(|n| n.to_lowercase());
    for name in names {
        // An unreadable key is an error, not an empty list: a scan that cannot read the packages must say so (`ops::others`).
        let k = rk.open_subkey_with_flags(&name, KEY_READ).map_err(|e| Error(format!("cannot read the package stand-in: {e}")))?;
        out.push(raw_from_key(&name, &k));
    }
    Ok(out)
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The live reader.
// ----------------------------------------------------------------------------------------------------------------------------------------

/// Ownership needs the same packages, identities, locations and publishers as the list.
/// Its result stays inside `ops::others`. It must never supply a row of the user-visible list:
/// with no app entries read, `NoAppEntry` is unknown (the Framework test is unchanged).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fields {
    Ownership,
    List,
    Snapshot,
    Card,
}

fn omit_display_fields(r: &mut Raw) {
    r.entries_known = false;
    r.app_ids.clear();
    r.logo.clear();
    r.install_date.clear();
}

mod live {
    use super::*;
    use windows::ApplicationModel::{Package, PackageSignatureKind};
    use windows::Management::Deployment::{PackageManager, PackageTypes};
    use windows::core::HSTRING;

    const THREADS: usize = 8;

    pub fn manager() -> Result<PackageManager> {
        Ok(PackageManager::new()?)
    }

    fn text(r: windows::core::Result<HSTRING>) -> String {
        r.map(|h| h.to_string()).unwrap_or_default()
    }

    /// `file:///C:/x/y.png` to `C:\x\y.png`; anything else gives an empty string.
    fn file_uri_path(uri: &str) -> String {
        let Some(rest) = uri.strip_prefix("file:///") else { return String::new() };
        let mut out = Vec::new();
        let b = rest.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(&rest[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).replace('/', "\\")
    }

    /// `InstalledDate` (100 ns ticks since 1601, UTC) as local `YYYYMMDD`.
    fn local_date(ticks: i64) -> String {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let t = ticks.max(0) as u64;
        let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: plain value arguments and two out structs of the right type.
        let ok = unsafe { FileTimeToSystemTime(&ft, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok() };
        if ok { format!("{:04}{:02}{:02}", local.wYear, local.wMonth, local.wDay) } else { String::new() }
    }

    fn status_names(p: &Package) -> Vec<String> {
        let Ok(s) = p.Status() else { return vec![] };
        if s.VerifyIsOK().unwrap_or(false) {
            return vec![];
        }
        let mut out = Vec::new();
        let mut add = |on: windows::core::Result<bool>, n: &str| {
            if on.unwrap_or(false) {
                out.push(n.to_string());
            }
        };
        add(s.NotAvailable(), "notAvailable");
        add(s.PackageOffline(), "packageOffline");
        add(s.DataOffline(), "dataOffline");
        add(s.Disabled(), "disabled");
        add(s.NeedsRemediation(), "needsRemediation");
        add(s.LicenseIssue(), "licenseIssue");
        add(s.Modified(), "modified");
        add(s.Tampered(), "tampered");
        add(s.DependencyIssue(), "dependencyIssue");
        add(s.Servicing(), "servicing");
        add(s.DeploymentInProgress(), "deploymentInProgress");
        add(s.IsPartiallyStaged(), "partiallyStaged");
        if out.is_empty() {
            out.push("unknown".into());
        }
        out
    }

    /// One package as Windows reports it. A failing property is empty (None); a failing identity makes the full name empty, and the validator
    /// drops the package.
    fn raw_of(p: &Package, fields: Fields) -> Raw {
        let detail = fields == Fields::Card;
        let display = fields != Fields::Ownership;
        let id = p.Id().ok();
        let idt = |f: fn(&windows::ApplicationModel::PackageId) -> windows::core::Result<HSTRING>| id.as_ref().map(|i| text(f(i))).unwrap_or_default();
        let version = id
            .as_ref()
            .and_then(|i| i.Version().ok())
            .map(|v| format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision))
            .unwrap_or_default();
        // The architecture is the full name's third part (`PackageId::Architecture` needs the `System` feature for one word).
        let full = idt(|i| i.FullName());
        let arch = parse_full_name(&full).map(|f| f.arch.to_string()).unwrap_or_default();
        let sig = p.SignatureKind().ok().map(|s| {
            if s == PackageSignatureKind::Store {
                PackageSignature::Store
            } else if s == PackageSignatureKind::Developer {
                PackageSignature::Developer
            } else if s == PackageSignatureKind::Enterprise {
                PackageSignature::Enterprise
            } else if s == PackageSignatureKind::System {
                PackageSignature::System
            } else if s == PackageSignatureKind::None {
                PackageSignature::None
            } else {
                PackageSignature::Unknown
            }
        });
        let framework = p.IsFramework().unwrap_or(false);
        let optional = p.IsOptional().unwrap_or(false);
        let stub = p.IsStub().unwrap_or(false);
        let external_path = text(p.EffectiveExternalPath());
        // The app list is read only where its answer matters: a package that is hidden for another reason needs no `noAppEntry` test, and
        // its entries are read when its own card is opened (`detail`). Measured: the entries of every package cost about 450 ms of 1.7 s.
        let other_reason = framework || optional || stub || !external_path.is_empty() || sig == Some(PackageSignature::System);
        let (entries_known, app_ids) = match (detail || (display && !other_reason)).then(|| p.GetAppListEntries()) {
            Some(Ok(v)) => {
                let expected = (fields == Fields::Snapshot).then(|| v.Size().ok());
                let ids: Vec<_> = v.into_iter().filter_map(|e| e.AppUserModelId().ok()).map(|a| a.to_string())
                    .filter_map(|a| a.split_once('!').map(|x| x.1.to_string())).collect();
                // Invalid raw records are counted by finish(). A failed visibility read or a truncated
                // iterator must not turn a visible package into an apparently absent one in a snapshot.
                if expected.is_some_and(|n| n != Some(ids.len() as u32)) { return Raw::default(); }
                (true, ids)
            }
            Some(Err(_)) if fields == Fields::Snapshot => return Raw::default(),
            _ => (false, vec![]),
        };
        if fields == Fields::Snapshot {
            if sig.is_none() { return Raw::default(); }
            return Raw {
                full_name: full, family: idt(|i| i.FamilyName()), name: idt(|i| i.Name()),
                display_name: text(p.DisplayName()), version, arch, signature: sig, framework, optional, stub,
                installed_path: text(p.InstalledPath()), external_path, app_ids, entries_known,
                resource: p.IsResourcePackage().unwrap_or(false), bundle: p.IsBundle().unwrap_or(false),
                ..Raw::default()
            };
        }
        // shortcut: dependencies and the App Installer source are read for one package (its card, `find_app`), not for the whole list (about 620 ms of 1.7 s); dependents are computed when a removal is confirmed.
        let depends_on = if detail {
            p.Dependencies().map(|d| d.into_iter().filter_map(|x| x.Id().ok()).map(|i| text(i.FullName())).collect()).unwrap_or_default()
        } else {
            vec![]
        };
        let installer_uri = if detail {
            p.GetAppInstallerInfo().ok().and_then(|i| i.Uri().ok()).and_then(|u| u.AbsoluteUri().ok()).map(|h| h.to_string()).unwrap_or_default()
        } else {
            String::new()
        };
        Raw {
            full_name: full,
            family: idt(|i| i.FamilyName()),
            name: idt(|i| i.Name()),
            publisher: idt(|i| i.Publisher()),
            publisher_name: text(p.PublisherDisplayName()),
            display_name: text(p.DisplayName()),
            version,
            arch,
            signature: sig,
            framework,
            resource: p.IsResourcePackage().unwrap_or(false),
            bundle: p.IsBundle().unwrap_or(false),
            optional,
            stub,
            dev_mode: p.IsDevelopmentMode().unwrap_or(false),
            installed_path: text(p.InstalledPath()),
            mutable_path: text(p.MutablePath()),
            external_path,
            logo: if display {
                p.Logo().ok().and_then(|u| u.AbsoluteUri().ok()).map(|h| file_uri_path(&h.to_string())).unwrap_or_default()
            } else {
                String::new()
            },
            app_ids,
            depends_on,
            status: status_names(p),
            install_date: if display { p.InstalledDate().ok().map(|d| local_date(d.UniversalTime)).unwrap_or_default() } else { String::new() },
            other_users: None,
            installer_uri,
            entries_known,
        }
    }

    /// Each worker takes the next input and its unique output slot together. The iterator
    /// lock is released before any property read. Keep enumeration order even for equal names.
    fn read_ordered<P: Sync>(list: &[P], read: impl Fn(&P) -> Raw + Sync) -> Result<Vec<Raw>> {
        let mut out = vec![Raw::default(); list.len()];
        let work = std::sync::Mutex::new(list.iter().zip(out.iter_mut()));
        let failed = std::thread::scope(|s| {
            let workers: Vec<_> = (0..THREADS.min(list.len())).map(|_| s.spawn(|| in_mta(|| loop {
                let job = work.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next();
                let Some((package, slot)) = job else { break };
                *slot = read(package);
            }))).collect();
            // Join every worker, including after a panic. A partial list cannot protect shared targets.
            workers.into_iter().map(|w| w.join()).filter(|r| r.is_err()).count()
        });
        if failed != 0 {
            return Err(Error("a package read thread failed".into()));
        }
        Ok(out)
    }

    pub(super) fn all(fields: Fields) -> Result<Vec<Raw>> {
        let m = manager()?;
        let packages = m.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::new(), PackageTypes::Main | PackageTypes::Framework | PackageTypes::Optional)?;
        let list: Vec<Package> = if fields == Fields::Snapshot {
            // Keep iteration errors distinct from end-of-list. Losing the tail would invent removals.
            let iter = packages.First()?;
            let mut rows = Vec::new();
            while iter.HasCurrent()? {
                rows.push(iter.Current()?);
                iter.MoveNext()?;
            }
            rows
        } else {
            packages.into_iter().collect()
        };
        // shortcut: the property reads of one package are independent calls to the deployment service, so the list is read by up to `THREADS` worker threads (each in the MTA); upgrade: none needed unless the measurement in docs/store-apps.md regresses.
        read_ordered(&list, |p| raw_of(p, fields))
    }

    #[test]
    fn workers_return_each_row_in_input_order_or_fail_the_read() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for n in [0, 1, THREADS - 1, THREADS, THREADS * 5 + 3] {
            let ids: Vec<_> = (0..n).collect();
            let counts: Vec<_> = ids.iter().map(|_| AtomicUsize::new(0)).collect();
            let rows = read_ordered(&ids, |&i| {
                counts[i].fetch_add(1, Ordering::SeqCst);
                Raw { name: i.to_string(), display_name: "identical".into(), ..Raw::default() }
            }).unwrap();
            assert_eq!(rows.len(), n);
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(row.name, i.to_string());
                assert_eq!(counts[i].load(Ordering::SeqCst), 1);
            }
        }
        assert!(read_ordered(&[0, 1, 2], |&i| {
            assert_ne!(i, 1);
            Raw::default()
        }).is_err());
    }

    /// Compare complete records of the same Windows enumeration, alternating which schedule runs first.
    #[test]
    #[ignore = "reads the real package manager"]
    fn real_package_schedules() {
        compare_properties(false);
    }

    #[test]
    #[ignore = "reads the real package manager"]
    fn real_ownership_fields() {
        compare_properties(true);
    }

    #[cfg(test)]
    fn compare_properties(ownership: bool) {
        on_mta(move || {
            let list: Vec<Package> = manager().unwrap().FindPackagesByUserSecurityIdWithPackageTypes(
                &HSTRING::new(), PackageTypes::Main | PackageTypes::Framework | PackageTypes::Optional,
            ).unwrap().into_iter().collect();
            assert!(!list.is_empty());
            let fixed = || std::thread::scope(|s| {
                let handles: Vec<_> = list.chunks(list.len().div_ceil(THREADS)).map(|c| {
                    s.spawn(move || in_mta(|| c.iter().map(|p| raw_of(p, Fields::List)).collect::<Vec<_>>()))
                }).collect();
                handles.into_iter().flat_map(|h| h.join().unwrap()).collect::<Vec<_>>()
            });
            let queued = || read_ordered(&list, |p| raw_of(p, Fields::List)).unwrap();
            let owners = || read_ordered(&list, |p| raw_of(p, Fields::Ownership)).unwrap();
            type Read<'a> = &'a dyn Fn() -> Vec<Raw>;
            let (left, right): (Read, Read) = if ownership { (&queued, &owners) } else { (&fixed, &queued) };
            let timed = |f: Read| {
                let t = std::time::Instant::now();
                let rows = f();
                (rows, t.elapsed().as_micros())
            };
            for i in 0..11 {
                let ((mut a, before), (b, after)) = if i % 2 == 0 { (timed(left), timed(right)) } else {
                    let b = timed(right);
                    (timed(left), b)
                };
                assert_eq!(a.len(), list.len());
                if ownership {
                    a.iter_mut().for_each(omit_display_fields);
                    println!("round {i}, {} packages, list {before} us, ownership {after} us", a.len());
                } else {
                    println!("round {i}, {} packages, fixed {before} us, queued {after} us", a.len());
                }
                assert!(a == b, "a package field or order differed");
            }
        }).unwrap();
    }

    pub fn family(f: &str) -> Result<Vec<Raw>> {
        let m = manager()?;
        let list = m.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(f))?;
        Ok(list.into_iter().map(|p| raw_of(&p, Fields::Card)).collect())
    }

    pub fn registered(f: &str) -> Result<Vec<String>> {
        let m = manager()?;
        let list = m.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(f))?;
        Ok(list.into_iter().filter_map(|p| p.Id().ok()).map(|i| text(i.FullName())).filter(|n| !n.is_empty()).collect())
    }

    pub fn other_users(full: &str) -> Option<u32> {
        let m = manager().ok()?;
        let me = crate::elevation::user_sid().ok()?;
        let users = m.FindUsers(&HSTRING::from(full)).ok()?;
        Some(users.into_iter().filter(|u| u.UserSecurityId().map(|s| s.to_string()).is_ok_and(|s| !s.eq_ignore_ascii_case(&me))).count() as u32)
    }
}

fn finish(raws: Vec<Raw>) -> PackageRead {
    let mut read = PackageRead::default();
    let mut families = std::collections::HashMap::new();
    for r in &raws {
        match to_app(r) {
            Ok(a) => {
                *families.entry(r.family.as_str()).or_insert(0usize) += 1;
                read.apps.push(a);
            }
            Err(Skipped::Invalid) => read.dropped += 1,
            Err(Skipped::Quiet) => {}
        }
    }
    // A framework can have several architectures and versions for one user. Only these blocked
    // rows use an exact selector. `family_of_id` deliberately rejects it at every operation boundary.
    // shortcut: other packages keep family ids; add read-only selectors if ordinary registrations ever share one user's family.
    for a in &mut read.apps {
        if let Some(p) = a.package.as_ref().filter(|p| p.framework && families[p.family_name.as_str()] > 1) {
            a.id = format!("{ID_PREFIX}{}", p.full_name);
        }
    }
    read.apps.sort_by_key(|a| a.display_name.to_lowercase());
    read
}

// shortcut: only the current user's packages are listed; a package installed only for other users is not (it cannot be removed by this user anyway). Upgrade: with other users' packages (roadmap item 11, profiles B).
/// Every package of the current user the program list knows, validated, sorted by name, hidden kinds included (the caller filters).
pub fn read(env: &Env) -> Result<PackageRead> {
    read_alongside(env, || ()).1
}

/// Manual snapshot only. A missing sandbox provider must never fall back to the real machine.
pub(crate) fn snapshot_read(env: &Env) -> Result<PackageRead> {
    let raws = match stand_in(env)? {
        Some(root) => stand_in_entries(&registry::open(root, KEY_READ)?)?,
        None => on_mta(|| live::all(Fields::Snapshot))??,
    };
    Ok(finish(raws))
}

/// Read the registry list on the caller, even when the package source cannot be opened.
pub(crate) fn read_alongside<T>(env: &Env, caller: impl FnOnce() -> T) -> (T, Result<PackageRead>) {
    read_for(env, Fields::List, caller)
}

fn read_for<T>(env: &Env, fields: Fields, caller: impl FnOnce() -> T) -> (T, Result<PackageRead>) {
    let (other, rows) = match stand_in(env) {
        Err(e) => return (caller(), Err(e)),
        Ok(Some(root)) => (caller(), read_stand_in(root).map(|mut rows| {
            if fields == Fields::Ownership {
                rows.iter_mut().for_each(omit_display_fields);
            }
            rows
        })),
        Ok(None) => {
            let (other, read) = on_mta_while(move || live::all(fields), caller);
            (other, read.flatten())
        }
    };
    (other, rows.map(finish))
}

/// A fresh, ownership-only read. All validation and sorting still go through `finish`.
pub(crate) fn for_ownership(env: &Env) -> Result<Vec<InstalledApp>> {
    Ok(read_for(env, Fields::Ownership, || ()).1?.apps)
}

pub fn packages(env: &Env) -> Result<Vec<InstalledApp>> {
    Ok(read(env)?.apps)
}

fn family_members(env: &Env, family: &str) -> Result<Vec<InstalledApp>> {
    if !valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    let raws = match stand_in(env)? {
        Some(root) => read_stand_in(root)?.into_iter().filter(|r| r.family == family).collect(),
        None => on_mta(|| live::family(family))??,
    };
    Ok(finish(raws).apps)
}

/// A family-only lookup must never pick the first of several registered versions.
pub fn family(env: &Env, family: &str) -> Result<Option<InstalledApp>> {
    let mut members = family_members(env, family)?;
    if members.len() > 1 {
        return Err(Error("more than one registered version of a package family".into()));
    }
    Ok(members.pop())
}

/// A read-only list selector, never a fallback to the family, a provisioned row or an ordinary application.
pub(crate) fn framework(env: &Env, full: &str) -> Result<Option<InstalledApp>> {
    let family = family_of(full).ok_or_else(|| Error("invalid package full name".into()))?;
    let mut members = family_members(env, &family)?.into_iter().filter(|a| {
        a.package.as_ref().is_some_and(|p| p.framework && p.full_name == full)
    });
    let Some(mut app) = members.next() else { return Ok(None) };
    if members.next().is_some() {
        return Err(Error("more than one registered version of a package family".into()));
    }
    app.id = format!("{ID_PREFIX}{full}");
    Ok(Some(app))
}

/// The registered full name of a family for the current user, live (`None` = not registered).
pub fn registered(env: &Env, family: &str) -> Result<Option<String>> {
    if !valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    let names: Vec<String> = match stand_in(env)? {
        Some(root) => read_stand_in(root)?.into_iter().filter(|r| r.family == family).map(|r| r.full_name).collect(),
        None => on_mta(|| live::registered(family))??,
    };
    // A family-wide change requires one unambiguous registration. In particular, never guess a framework version.
    match names.len() {
        0 => Ok(None),
        1 => Ok(names.into_iter().next().filter(|n| family_of(n).as_deref() == Some(family))),
        _ => Err(Error("more than one registered version of a package family".into())),
    }
}

/// Whether Windows is deploying something for the family right now (its `Status` says servicing).
pub fn servicing(env: &Env, family: &str) -> Result<bool> {
    Ok(family_status(env, family)?.is_some_and(|s| s.split(',').any(|f| f == "servicing" || f == "deploymentInProgress")))
}

fn family_status(env: &Env, family: &str) -> Result<Option<String>> {
    Ok(self::family(env, family)?.and_then(|a| a.package).and_then(|p| p.status))
}

/// The image names of the running processes of a family (Toolhelp snapshot, `GetPackageFamilyName` per process). Processes that cannot be
/// opened are skipped and counted in the second value.
pub fn running(env: &Env, family: &str) -> Result<(Vec<String>, u32)> {
    if !valid_family(family) {
        return Err(Error("invalid package family name".into()));
    }
    if let Some(root) = stand_in(env)? {
        let Ok(rk) = registry::open(root, KEY_READ) else { return Ok((vec![], 0)) };
        let mut out = Vec::new();
        for name in rk.enum_keys().flatten() {
            if let Ok(k) = rk.open_subkey_with_flags(&name, KEY_READ)
                && read_string(&k, "Family", false).as_deref() == Some(family)
            {
                out.extend(multi(&k, "Running"));
            }
        }
        out.sort();
        out.dedup();
        return Ok((out, 0));
    }
    Ok(running_live(family))
}

fn running_live(family: &str) -> (Vec<String>, u32) {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER};
    use windows::Win32::Storage::Packaging::Appx::GetPackageFamilyName;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::core::PWSTR;
    let mut names = Vec::new();
    let mut skipped = 0u32;
    // SAFETY: a snapshot handle closed below; PROCESSENTRY32W is filled by the API; the process handle is closed after each use.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return (names, 1) };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e).is_ok();
        while more {
            let pid = e.th32ProcessID;
            if pid != 0 {
                match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    Ok(h) => {
                        let mut len = 0u32;
                        let rc = GetPackageFamilyName(h, &mut len, None);
                        if rc == ERROR_INSUFFICIENT_BUFFER && len > 0 && len < 1024 {
                            let mut buf = vec![0u16; len as usize];
                            let rc2 = GetPackageFamilyName(h, &mut len, Some(PWSTR(buf.as_mut_ptr())));
                            if rc2.0 == 0 {
                                let got = String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]);
                                if got.eq_ignore_ascii_case(family) {
                                    let n = e.szExeFile.iter().take_while(|c| **c != 0).copied().collect::<Vec<u16>>();
                                    names.push(String::from_utf16_lossy(&n));
                                }
                            }
                        }
                        let _ = CloseHandle(h);
                    }
                    Err(_) => skipped += 1,
                }
            }
            more = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    names.sort();
    names.dedup();
    (names, skipped)
}

/// How many other users of the machine have the package; only when it can be read (an elevated process, or the stand-in).
pub fn other_users(env: &Env, full_name: &str) -> Option<u32> {
    if !valid_full_name(full_name) {
        return None;
    }
    match stand_in(env).ok()? {
        Some(root) => {
            let k = registry::open(&root.child(full_name), KEY_READ).ok()?;
            read_dword(&k, "OtherUsers")
        }
        None => on_mta(|| live::other_users(full_name)).ok().flatten(),
    }
}

/// The package whose installed folder or data folder holds `path`, for the force and who views (a path under WindowsApps or a data folder).
pub fn owner_of(env: &Env, path: &Path) -> Result<Option<InstalledApp>> {
    let p = canonical(path).unwrap_or_else(|_| path.to_path_buf());
    let data_family = env.folders.packages_data.as_deref().filter(|d| is_inside(&p, d)).and_then(|d| p.strip_prefix(d).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().to_string()));
    let apps = packages(env)?;
    Ok(apps.into_iter().find(|a| {
        let Some(pi) = &a.package else { return false };
        pi.installed_path.as_deref().is_some_and(|i| crate::paths::same_or_inside(&p, i))
            || data_family.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(&pi.family_name))
    }))
}

/// `%LOCALAPPDATA%\Packages\<family>` for a valid family, only when the data folder tree is inside the profile (D9).
pub fn data_folder(env: &Env, family: &str) -> Option<PathBuf> {
    valid_family(family).then_some(())?;
    env.folders.packages_data.as_ref().map(|d| d.join(family))
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Logo and size, for the list and the card (read only).
// ----------------------------------------------------------------------------------------------------------------------------------------

const MAX_LOGO_BYTES: u64 = 512 * 1024;
const MAX_LOGO_SIDE: u32 = 1024;
const MAX_SIZE_ENTRIES: u64 = 200_000;
/// The scale and target-size qualifiers a package file may carry (`Logo.png` is stored as `Logo.scale-200.png`).
const QUALIFIERS: [&str; 8] = ["scale-100", "scale-125", "scale-150", "scale-200", "scale-400", "targetsize-48", "targetsize-64", "targetsize-256"];

fn qualified(logo: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem), Some(ext)) = (logo.parent(), logo.file_stem().and_then(|s| s.to_str()), logo.extension().and_then(|s| s.to_str())) else { return vec![] };
    QUALIFIERS.iter().map(|q| dir.join(format!("{stem}.{q}.{ext}"))).collect()
}

/// The package's logo as PNG bytes: the `Logo` file, or the first of its scale-qualified variants in the same folder. Only a regular file inside the
/// package's installed folder, at most 512 KB, that a PNG decoder reads completely within 1024 x 1024 pixels; the original bytes are returned and
/// are only ever shown as an image, never run.
// shortcut: PNG logos inside the package only (the plain or the first scale-qualified file); a package whose logo is another format or is not on disk keeps the letter tile. Upgrade: render other formats.
pub fn logo_png(app: &InstalledApp) -> Option<Vec<u8>> {
    let p = app.package.as_ref()?;
    let (logo, root) = (p.logo.as_deref()?, p.installed_path.as_deref()?);
    let root = canonical(root).ok()?;
    let candidates = std::iter::once(logo.to_path_buf()).chain(qualified(logo));
    for c in candidates {
        let Ok(f) = canonical(&c) else { continue };
        if !is_inside(&f, &root) || !f.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
            continue;
        }
        let Ok(md) = std::fs::metadata(&f) else { continue };
        if !md.is_file() || md.len() > MAX_LOGO_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&f) else { continue };
        let mut dec = png::Decoder::new_with_limits(std::io::Cursor::new(&bytes), png::Limits { bytes: 16 * 1024 * 1024 });
        dec.set_transformations(png::Transformations::EXPAND);
        let Ok(mut r) = dec.read_info() else { continue };
        let (w, h) = (r.info().width, r.info().height);
        if w == 0 || h == 0 || w > MAX_LOGO_SIDE || h > MAX_LOGO_SIDE {
            continue;
        }
        let mut buf = vec![0u8; r.output_buffer_size().unwrap_or(0)];
        if !buf.is_empty() && r.next_frame(&mut buf).is_ok() {
            return Some(bytes);
        }
    }
    None
}

/// The size in bytes of a folder (files only), or None when it cannot be read or holds over 200,000 entries.
pub fn folder_size(dir: &Path) -> Option<u64> {
    crate::paths::walk(dir, MAX_SIZE_ENTRIES).ok().filter(|w| !w.truncated).map(|w| w.file_bytes)
}

/// The installed size of each package (id, bytes) for the ones that can be read; run lazily after the list is shown.
pub fn sizes(apps: &[InstalledApp]) -> Vec<(String, u64)> {
    sizes_while_current(apps, &std::sync::atomic::AtomicBool::new(false)).expect("a local size read cannot be cancelled")
}

pub fn sizes_while_current(apps: &[InstalledApp], stop: &std::sync::atomic::AtomicBool) -> Result<Vec<(String, u64)>> {
    sizes_with(apps, stop, folder_size)
}

// Each folder walk is bounded. Only identical full names and installed paths in this request share a read.
fn sizes_with(apps: &[InstalledApp], stop: &std::sync::atomic::AtomicBool, mut measure: impl FnMut(&Path) -> Option<u64>) -> Result<Vec<(String, u64)>> {
    let mut measured = std::collections::HashMap::new();
    let mut rows = Vec::new();
    for app in apps {
        crate::read_checkpoint(stop)?;
        let Some(pkg) = &app.package else { continue };
        let Some(dir) = &pkg.installed_path else { continue };
        if let Some(size) = *measured.entry((&pkg.full_name, dir.as_os_str())).or_insert_with(|| measure(dir)) {
            rows.push((app.id.clone(), size));
        }
    }
    crate::read_checkpoint(stop)?;
    Ok(rows)
}

/// The size of the package's data folder, when it exists.
pub fn data_size(env: &Env, family: &str) -> Option<u64> {
    folder_size(&data_folder(env, family).filter(|d| crate::paths::look(d) == crate::paths::Look::Dir)?)
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// Blocks: why a package cannot be uninstalled (a `launch_error` code from `describe`, enforced again in `begin`).
// ----------------------------------------------------------------------------------------------------------------------------------------

pub const PKG_SYSTEM: &str = "PKG_SYSTEM";
pub const PKG_FRAMEWORK: &str = "PKG_FRAMEWORK";
pub const PKG_OWNED: &str = "PKG_OWNED";
pub const PKG_SERVICING: &str = "PKG_SERVICING";

/// The blocking code of a package (`PKG_OWNED:<name or folder>` carries its argument after the colon), or None when it may be uninstalled
/// (a hidden one only after the hidden confirmation, which `begin` checks itself).
pub fn block_code(env: &Env, app: &InstalledApp) -> Result<Option<String>> {
    let Some(p) = &app.package else { return Ok(None) };
    if p.signature == PackageSignature::System {
        return Ok(Some(PKG_SYSTEM.into()));
    }
    if p.framework {
        return Ok(Some(PKG_FRAMEWORK.into()));
    }
    // cannot look: counts as there, so its owner is looked for
    if let Some(ext) = p.external_path.as_deref()
        && crate::paths::present(ext)
    {
        let ext = canonical(ext).unwrap_or_else(|_| ext.to_path_buf());
        let owner = crate::inventory::list_programs(env, true)?
            .into_iter()
            .find(|a| a.install_location.as_deref().is_some_and(|l| crate::paths::same_or_inside(&ext, l) || crate::paths::same_or_inside(l, &ext)))
            .map(|a| a.display_name);
        return Ok(Some(format!("{PKG_OWNED}:{}", owner.unwrap_or_else(|| ext.display().to_string()))));
    }
    if p.status.as_deref().is_some_and(|s| s.split(',').any(|f| f == "servicing" || f == "deploymentInProgress")) {
        return Ok(Some(PKG_SERVICING.into()));
    }
    Ok(None)
}

/// Store-signed Microsoft families Windows marks `NonRemovable` on build 26300 (docs/store-apps.md); the publisher id is required.
// shortcut: NonRemovable is not in WinRT: System-signed packages are blocked by their signature; these two Store-signed families (measured on build 26300) get a warning only, so a build or a policy (`Set-NonRemovableAppsPolicy`) that differs shows a needless warning or none; upgrade: add or drop a family when the measurer (`real_system_packages`, lab rule 41) prints it.
pub const NON_REMOVABLE: &[&str] = &["Microsoft.SecHealthUI", "Microsoft.DesktopAppInstaller"];

/// Windows most likely refuses to remove this package (a warning before the click, never a block; the attempt stays allowed and Windows' own text shows after a failure).
pub fn likely_non_removable(p: &PackageInfo) -> bool {
    p.family_name.rsplit_once('_').is_some_and(|(name, publisher)| {
        publisher.eq_ignore_ascii_case(crate::safety::MS_PUBLISHER) && NON_REMOVABLE.iter().any(|n| n.eq_ignore_ascii_case(name))
    })
}

// ----------------------------------------------------------------------------------------------------------------------------------------
// The write side (docs/store-apps.md, section 8): removal and registration. Never called without `ops::guard` and the operation lock; each
// function refuses a real system in a debug build by itself. The stand-in does the same things to registry keys and sandbox folders.
// ----------------------------------------------------------------------------------------------------------------------------------------

/// How a package removal ended, as the process that waited for it saw it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PackageOutcome {
    /// The HRESULT of the deployment, 0 when it succeeded.
    pub hresult: u32,
    pub error_text: Option<String>,
    pub activity_id: Option<String>,
    /// Windows says the removal waits for a restart.
    pub pending: bool,
    /// The caller stopped waiting (nothing is cancelled: the deployment goes on in Windows).
    pub stopped: bool,
    pub timed_out: bool,
    /// The deployment may still be running: its outcome is not known yet.
    pub in_flight: bool,
}

/// Families whose removal this process started and whose deployment has not completed yet, even after the caller stopped waiting.
static IN_FLIGHT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn in_flight_set() -> std::sync::MutexGuard<'static, Vec<String>> {
    IN_FLIGHT.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a removal started by this process is still running for the family.
pub fn in_flight(family: &str) -> bool {
    in_flight_set().iter().any(|f| f.eq_ignore_ascii_case(family))
}

struct FlightGuard(String);
impl Drop for FlightGuard {
    fn drop(&mut self) {
        in_flight_set().retain(|f| f != &self.0);
    }
}

fn debug_guard(env: &Env) -> Result<()> {
    if cfg!(debug_assertions) && !env.sandbox {
        return Err(Error("debug build: package changes run only in sandbox mode".into()));
    }
    Ok(())
}

/// The stand-in's copies of packages that a removal left staged (`Staged` = 1): a sibling key of the registered ones.
fn staged_root(root: &crate::model::RegPath) -> crate::model::RegPath {
    crate::model::RegPath::new(root.hive, root.view, format!("{}Staged", root.path))
}

/// Whether Windows still stores the package after a removal: its manifest is readable in the installed folder (docs/store-apps.md, lab rule 26e).
pub fn staged(installed_path: &Path) -> bool {
    is_local_abs(installed_path) && std::fs::metadata(installed_path.join("AppxManifest.xml")).is_ok_and(|m| m.is_file())
}

const E_NOT_FOUND: u32 = 0x8007_0490;

fn remove_stand_in(env: &Env, root: &crate::model::RegPath, full: &str, family: &str, pct: &std::sync::atomic::AtomicU32) -> PackageOutcome {
    use std::sync::atomic::Ordering::Relaxed;
    let key = root.child(full);
    let Ok(k) = registry::open(&key, KEY_READ) else { return PackageOutcome { hresult: E_NOT_FOUND, error_text: Some("the package is not installed".into()), ..Default::default() } };
    let (fail, slow, keeps, pending, stage) = (read_dword(&k, "FailWith"), read_dword(&k, "Slow"), read_dword(&k, "KeepsData") == Some(1), read_dword(&k, "Pending") == Some(1), read_dword(&k, "Staged") == Some(1));
    let installed = read_string(&k, "InstalledPath", false).and_then(|p| clean_path(&p));
    drop(k);
    pct.store(10, Relaxed);
    let mut left = slow.unwrap_or(0);
    while left > 0 {
        let step = left.min(25);
        std::thread::sleep(std::time::Duration::from_millis(step as u64));
        left -= step;
    }
    pct.store(50, Relaxed);
    if let Some(code) = fail.filter(|c| *c != 0) {
        return PackageOutcome { hresult: code, error_text: Some("the stand-in package manager failed the removal".into()), ..Default::default() };
    }
    if stage && let Ok(node) = registry::capture(&key) {
        let _ = registry::restore_node(&staged_root(root).child(full), &node);
    }
    if registry::delete_key(&key).is_err() {
        return PackageOutcome { hresult: 0x8000_4005, error_text: Some("the stand-in package could not be removed".into()), ..Default::default() };
    }
    // Only inside the sandbox folder: a hostile stand-in value cannot aim this at a real folder.
    let wipe = |p: &Path| {
        if crate::force::in_sandbox(env, p) {
            let _ = std::fs::remove_dir_all(p);
        }
    };
    if !keeps && let Some(d) = data_folder(env, family) {
        wipe(&d);
    }
    if !stage && let Some(i) = installed {
        wipe(&i);
    }
    pct.store(100, Relaxed);
    PackageOutcome { pending, ..Default::default() }
}

mod live_write {
    use super::*;
    use windows_future::AsyncOperationProgressHandler;
    use windows::Management::Deployment::{DeploymentOptions, DeploymentProgress, DeploymentResult, PackageManager, RemovalOptions};
    use windows::core::HSTRING;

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

    pub fn remove(full: &str, pct: &std::sync::Arc<std::sync::atomic::AtomicU32>) -> PackageOutcome {
        let h = HSTRING::from(full);
        let started = (|| -> windows::core::Result<_> {
            let m = PackageManager::new()?;
            let op = m.RemovePackageWithOptionsAsync(&h, RemovalOptions::None)?;
            let p = pct.clone();
            op.SetProgress(&AsyncOperationProgressHandler::new(move |_, progress: windows::core::Ref<DeploymentProgress>| {
                if let Some(x) = progress.as_ref() {
                    p.store(x.percentage, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            }))?;
            Ok((m, op))
        })();
        match started {
            Err(e) => PackageOutcome { hresult: e.code().0 as u32, error_text: Some(e.message()), ..Default::default() },
            Ok((m, op)) => {
                let mut out = judge(op.join());
                if out.hresult == 0 {
                    out.pending = m.IsPackageRemovalPending(&h).unwrap_or(false);
                }
                out
            }
        }
    }

    pub fn register(full: &str) -> Result<()> {
        let m = PackageManager::new()?;
        let none: Option<&windows_collections::IIterable<HSTRING>> = None;
        let r = m.RegisterPackageByFullNameAsync(&HSTRING::from(full), none, DeploymentOptions::None)?.join();
        let out = judge(r);
        if out.hresult == 0 { Ok(()) } else { Err(Error(out.error_text.unwrap_or_else(|| format!("registration failed (0x{:08X})", out.hresult)))) }
    }

}

/// The Microsoft Store page of a Store-signed package (`ms-windows-store://pdp/?PFN=<family>`), for "open in the Store"; none for any other source.
/// The family name was validated when the package was read, and is checked again here because it goes into a URI.
pub fn store_uri(p: &crate::model::PackageInfo) -> Option<String> {
    (p.signature == crate::model::PackageSignature::Store && valid_family(&p.family_name)).then(|| format!("ms-windows-store://pdp/?PFN={}", p.family_name))
}

/// Runs `job` on a thread of its own, inside the family's in-flight mark, and waits for it as every package call does: polling `opts.poll`, honouring
/// `opts.stop` and `opts.timeout` (nothing is cancelled: the call goes on in Windows and the family stays in `in_flight` until it completes), forwarding
/// the percent through `opts.on_progress`. A family that already has a call in flight is refused.
fn flight(family: &str, opts: &crate::native::RunOptions, job: impl FnOnce(&std::sync::Arc<std::sync::atomic::AtomicU32>) -> PackageOutcome + Send + 'static) -> Result<PackageOutcome> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    {
        let mut set = in_flight_set();
        if set.iter().any(|f| f.eq_ignore_ascii_case(family)) {
            return Err(Error("a removal of this package is already running".into()));
        }
        set.push(family.to_string());
    }
    let pct = Arc::new(AtomicU32::new(0));
    let (tx, rx) = std::sync::mpsc::channel::<PackageOutcome>();
    {
        let (pct, guard) = (pct.clone(), FlightGuard(family.to_string()));
        std::thread::spawn(move || {
            let out = job(&pct);
            // the family leaves the in-flight set before the waiter hears of the outcome: its next check never sees a finished call
            drop(guard);
            let _ = tx.send(out);
        });
    }
    let started = std::time::Instant::now();
    let mut shown = u32::MAX;
    loop {
        match rx.recv_timeout(opts.poll) {
            Ok(out) => {
                if let Some(cb) = &opts.on_progress {
                    cb(pct.load(Relaxed));
                }
                return Ok(out);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let p = pct.load(Relaxed);
                if p != shown {
                    shown = p;
                    if let Some(cb) = &opts.on_progress {
                        cb(p);
                    }
                }
                let stopped = opts.stop.load(Relaxed);
                if stopped || started.elapsed() >= opts.timeout {
                    return Ok(PackageOutcome { stopped, timed_out: !stopped, in_flight: true, ..Default::default() });
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Ok(PackageOutcome { hresult: 0x8000_4005, error_text: Some("the removal thread failed".into()), in_flight: true, ..Default::default() });
            }
        }
    }
}

/// Removes the package for the current user (`RemovePackageWithOptionsAsync`, no options: never all users, never `PreserveApplicationData`).
/// Waits on this thread (`flight`). The deployment runs on a worker thread of the multithreaded apartment. A package that is already being removed by this
/// process is refused.
// shortcut: bundles are removed by the main package's full name; not lab-proven. Upgrade: a bundle lab package.
pub fn remove(env: &Env, full_name: &str, opts: &crate::native::RunOptions) -> Result<PackageOutcome> {
    debug_guard(env)?;
    let family = family_of(full_name).ok_or_else(|| Error("invalid package full name".into()))?;
    let stand = stand_in(env)?.cloned();
    let (env, full, fam) = (env.clone(), full_name.to_string(), family.clone());
    flight(&family, opts, move |pct| match &stand {
        Some(root) => remove_stand_in(&env, root, &full, &fam, pct),
        None => in_mta(|| live_write::remove(&full, pct)),
    })
}

/// Registers a package Windows still stores (`RegisterPackageByFullNameAsync`), for the current user. The stand-in needs the copy a staged
/// removal left behind.
pub fn register(env: &Env, full_name: &str) -> Result<()> {
    debug_guard(env)?;
    let family = family_of(full_name).ok_or_else(|| Error("invalid package full name".into()))?;
    if registered(env, &family)?.is_some() {
        return Err(Error("the package is already installed".into()));
    }
    match stand_in(env)? {
        Some(root) => {
            let staged_key = staged_root(root).child(full_name);
            let node = registry::capture(&staged_key).map_err(|_| Error("Windows no longer stores this package".into()))?;
            registry::restore_node(&root.child(full_name), &node)?;
            let _ = registry::delete_key(&staged_key);
            Ok(())
        }
        None => on_mta(|| live_write::register(full_name))?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAM: &str = "Microsoft.WindowsCalculator_8wekyb3d8bbwe";
    const FULL: &str = "Microsoft.WindowsCalculator_11.2502.2.0_x64__8wekyb3d8bbwe";

    #[test]
    fn size_reads_share_only_identical_inputs_and_drop_partial_answers_on_cancel() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut a = to_app(&Raw { full_name: FULL.into(), family: FAM.into(), name: "Microsoft.WindowsCalculator".into(), version: "11.2502.2.0".into(), arch: "x64".into(), ..Default::default() }).unwrap();
        a.package.as_mut().unwrap().installed_path = Some(r"C:\Synthetic".into());
        let mut b = a.clone();
        b.id = "second".into();
        let mut moved = b.clone();
        moved.package.as_mut().unwrap().installed_path = Some(r"D:\Synthetic".into());
        let mut updated = b.clone();
        updated.package.as_mut().unwrap().full_name.push('2');
        let apps = [a, b, moved, updated];
        let stop = AtomicBool::new(false);
        for _ in 0..2 {
            let mut visits = 0;
            let rows = sizes_with(&apps, &stop, |_| { visits += 1; Some(visits) }).unwrap();
            assert_eq!(rows.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [1, 1, 2, 3]);
            assert_eq!(visits, 3);
        }
        let mut calls = 0;
        let r = sizes_with(&apps, &stop, |_| {
            calls += 1;
            stop.store(true, Ordering::Relaxed);
            Some(42)
        });
        assert_eq!(r.unwrap_err().0, "READ_CANCELLED");
        assert_eq!(calls, 1);
        assert!(sizes_with(&apps, &stop, |_| panic!("a cancelled walk started")).is_err());
    }

    #[test]
    fn mta_work_overlaps_the_caller_and_keeps_its_result_on_failure() {
        use std::sync::mpsc::channel;
        use std::thread::current;
        use std::time::Duration;

        let (ready, wait) = channel();
        let (resume, next) = channel();
        let timeout = Duration::from_secs(10);
        let (caller, worker) = on_mta_while(move || {
            ready.send(()).unwrap();
            next.recv_timeout(timeout).unwrap();
            current().id()
        }, || {
            wait.recv_timeout(timeout).unwrap();
            resume.send(()).unwrap();
            current().id()
        });
        assert_eq!(caller, current().id());
        assert_ne!(worker.unwrap(), caller);

        let (caller, worker) = on_mta_while(|| panic!("fixture"), || 3);
        assert_eq!(caller, 3);
        assert!(worker.unwrap_err().0.contains("panicked"));
    }

    #[test]
    fn identities_good_and_hostile() {
        assert!(valid_family(FAM));
        assert!(valid_full_name(FULL));
        assert_eq!(family_of(FULL).as_deref(), Some(FAM));
        assert!(valid_full_name("Contoso.App_1.0.0.0_neutral_~_8wekyb3d8bbwe"));
        assert!(valid_full_name("A.B_1.0.0.0_x86_en-us_8wekyb3d8bbwe"));
        for bad in [
            "Microsoft..X_8wekyb3d8bbwe",
            "..\\x_8wekyb3d8bbwe",
            "a/b_8wekyb3d8bbwe",
            "c:x_8wekyb3d8bbwe",
            "ab_8wekyb3d8bbwe",
            "Name\u{1}_8wekyb3d8bbwe",
            "Name_8WEKYB3D8BBWE",
            "Name_8wekyb3d8bbw",
            "Name_8wekyb3d8bbwi",
            "Name",
        ] {
            assert!(!valid_family(bad), "{bad}");
        }
        assert!(!valid_family(&format!("{}_8wekyb3d8bbwe", "a".repeat(51))));
        assert!(valid_family(&format!("{}_8wekyb3d8bbwe", "a".repeat(50))));
        for bad in [
            "Microsoft.X_1.0.0_x64__8wekyb3d8bbwe",
            "Microsoft.X_1.0.0.0_mips__8wekyb3d8bbwe",
            "Microsoft.X_1.0.0.0_x64_a\\b_8wekyb3d8bbwe",
            "Microsoft.X_1.0.0.0_x64__8wekyb3d8bbwe_extra",
            "Microsoft.X_1.0.0.0_x64_..__8wekyb3d8bbwe",
            "Microsoft.X_1.0.0.0_x64",
            "",
        ] {
            assert!(!valid_full_name(bad), "{bad}");
        }
        assert_eq!(family_of_id("msix:Microsoft.WindowsCalculator_8wekyb3d8bbwe"), Some(FAM));
        assert_eq!(family_of_id("msix:..\\x"), None);
        assert_eq!(family_of_id("HKLM64:x"), None);
    }

    #[test]
    fn likely_non_removable_needs_the_name_and_the_publisher_id() {
        let info = |name: &str, publisher: &str| {
            let family = format!("{name}_{publisher}");
            let raw = Raw {
                full_name: format!("{name}_1.0.0.0_x64__{publisher}"),
                family,
                name: name.into(),
                version: "1.0.0.0".into(),
                arch: "x64".into(),
                display_name: "X".into(),
                publisher: "CN=Microsoft Corporation".into(),
                signature: Some(PackageSignature::Store),
                installed_path: r"C:\Program Files\WindowsApps\x".into(),
                entries_known: true,
                app_ids: vec!["App".into()],
                ..Default::default()
            };
            to_app(&raw).unwrap().package.unwrap()
        };
        assert!(likely_non_removable(&info("Microsoft.SecHealthUI", "8wekyb3d8bbwe")));
        assert!(likely_non_removable(&info("microsoft.desktopappinstaller", "8wekyb3d8bbwe")));
        assert!(!likely_non_removable(&info("Microsoft.SecHealthUI", "sbxtest3d8bbw")), "another publisher id");
        assert!(!likely_non_removable(&info("Microsoft.WindowsCalculator", "8wekyb3d8bbwe")), "an ordinary package");
        assert!(!likely_non_removable(&info("Microsoft.SecHealthUIExtra", "8wekyb3d8bbwe")), "the whole name, not a prefix");
    }

    #[test]
    fn signature_unknown_value() {
        let s: PackageSignature = serde_json::from_str("\"somethingNew\"").unwrap();
        assert_eq!(s, PackageSignature::Unknown);
        assert_eq!(serde_json::to_string(&PackageSignature::Store).unwrap(), "\"store\"");
    }

    #[test]
    fn raw_validation_rules() {
        let good = Raw {
            full_name: FULL.into(),
            family: FAM.into(),
            name: "Microsoft.WindowsCalculator".into(),
            version: "11.2502.2.0".into(),
            arch: "x64".into(),
            display_name: "ms-resource:AppName".into(),
            publisher: "CN=Microsoft Corporation, O=Microsoft Corporation".into(),
            signature: Some(PackageSignature::Store),
            installed_path: r"C:\Program Files\WindowsApps\x".into(),
            entries_known: true,
            app_ids: vec!["App".into()],
            install_date: "20261204".into(),
            ..Default::default()
        };
        let a = to_app(&good).unwrap();
        assert_eq!(a.id, format!("msix:{FAM}"));
        assert_eq!(a.display_name, "Microsoft.WindowsCalculator", "an ms-resource name falls back to the identity name");
        assert_eq!(a.publisher.as_deref(), Some("Microsoft Corporation"), "the CN is the fallback publisher");
        assert!(a.hidden.is_none() && a.install_location.is_none() && a.install_date.as_deref() == Some("20261204"));
        // a family that is not the full name's, a changed version, a resource package
        assert_eq!(to_app(&Raw { family: "Other_8wekyb3d8bbwe".into(), ..good.clone() }).unwrap_err(), Skipped::Invalid);
        assert_eq!(to_app(&Raw { version: "1.0.0.0".into(), ..good.clone() }).unwrap_err(), Skipped::Invalid);
        assert_eq!(to_app(&Raw { resource: true, ..good.clone() }).unwrap_err(), Skipped::Quiet);
        assert_eq!(to_app(&Raw { bundle: true, ..good.clone() }).unwrap_err(), Skipped::Quiet);
        // hidden kinds, first match wins
        let kind = |f: &dyn Fn(&mut Raw)| {
            let mut r = good.clone();
            f(&mut r);
            to_app(&r).unwrap().hidden
        };
        assert_eq!(kind(&|r| r.signature = Some(PackageSignature::System)), Some(HiddenReason::SystemPackage));
        assert_eq!(kind(&|r| {
            r.framework = true;
            r.optional = true;
        }), Some(HiddenReason::Framework));
        assert_eq!(kind(&|r| r.external_path = r"C:\Program Files\X".into()), Some(HiddenReason::Sparse));
        assert_eq!(kind(&|r| r.optional = true), Some(HiddenReason::Optional));
        assert_eq!(kind(&|r| r.stub = true), Some(HiddenReason::Stub));
        assert_eq!(kind(&|r| r.app_ids.clear()), Some(HiddenReason::NoAppEntry));
        assert_eq!(kind(&|r| {
            r.app_ids.clear();
            r.entries_known = false;
        }), None, "an unknown app list is not 'no entry'");
        // hostile paths and text are dropped
        let a = to_app(&Raw { installed_path: r"C:\a\..\b".into(), logo: "relative.png".into(), display_name: "A\u{7}B".into(), ..good.clone() }).unwrap();
        let p = a.package.unwrap();
        assert!(p.installed_path.is_none() && p.logo.is_none());
        assert_eq!(a.display_name, "AB");
        let long = "x".repeat(MAX_INSTALLER_URI + 1);
        assert!(to_app(&Raw { installer_uri: long, ..good.clone() }).unwrap().package.unwrap().installer_uri.is_none());
    }

    #[test]
    fn skipping_display_fields_preserves_validation_frameworks_and_ownership() {
        let sample = Raw {
            full_name: FULL.into(), family: FAM.into(), name: "Microsoft.WindowsCalculator".into(), version: "11.2502.2.0".into(),
            arch: "x64".into(), display_name: "Example".into(), publisher: "CN=Vendor".into(),
            publisher_name: "Vendor Inc.".into(), signature: Some(PackageSignature::Store),
            installed_path: r"C:\Program Files\WindowsApps\example".into(), logo: r"C:\demo.png".into(),
            entries_known: true, app_ids: vec!["Demo".into()], install_date: "20261217".into(), ..Raw::default()
        };
        let inputs = vec![
            sample.clone(), Raw { framework: true, ..sample.clone() },
            Raw { framework: true, signature: Some(PackageSignature::System), ..sample.clone() },
            Raw { external_path: r"C:\Program Files\Example".into(), ..sample.clone() },
            Raw { app_ids: vec![], ..sample.clone() }, Raw { optional: true, ..sample.clone() }, Raw { stub: true, ..sample.clone() },
            Raw { resource: true, ..sample.clone() }, Raw { bundle: true, ..sample.clone() }, Raw { version: "wrong".into(), ..sample },
        ];
        let mut projected = inputs.clone();
        projected.iter_mut().for_each(omit_display_fields);
        let mut full = finish(inputs);
        let owners = finish(projected);
        assert_eq!((full.apps.len(), full.dropped), (7, 1));
        assert_eq!((owners.apps.len(), owners.dropped), (7, 1));
        // Compare the entire validated objects except the presentation fields themselves.
        for a in &mut full.apps {
            a.install_date = None;
            let info = a.package.as_mut().unwrap();
            info.app_ids.clear();
            info.logo = None;
            if a.hidden == Some(HiddenReason::NoAppEntry) {
                a.hidden = None;
            }
        }
        assert_eq!(serde_json::to_value(&full.apps).unwrap(), serde_json::to_value(&owners.apps).unwrap());
    }

    #[test]
    fn serialization_is_additive() {
        let a = to_app(&Raw { full_name: FULL.into(), family: FAM.into(), name: "Microsoft.WindowsCalculator".into(), version: "11.2502.2.0".into(), arch: "x64".into(), ..Default::default() }).unwrap();
        let j = serde_json::to_string(&a.package.unwrap()).unwrap();
        for absent in ["framework", "optional", "stub", "devMode", "installedPath", "appIds", "dependsOn", "status", "otherUsers", "installerUri", "provisioned"] {
            assert!(!j.contains(absent), "{absent} in {j}");
        }
    }
}
