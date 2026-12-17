//! Shared eligibility rules. Only live, unabridged registry data may decide a row.
//! A prediction is never a grant to write, even for an installed-program preview.
use super::{Ctx, Hit, Input, MAX_DATA, key_name_text};
use crate::env::{Env, RootKind};
use crate::model::*;
use crate::paths::{self, Look};
use crate::safety::{Anchors, RESERVED_SOFTWARE};
use crate::{references, registry, scan};
use std::path::Path;
use winreg::enums::KEY_READ;

pub(super) mod environment;

type Check<T> = Result<T, &'static str>;

#[derive(Debug, PartialEq)]
enum Place {
    Vendor(String),
    Icon,
    TypeLib,
    Application,
    Verb,
    Environment,
    Gpu,
    JumpList,
    ErrorModule,
    Consent,
    Tray,
    Shortcut,
}

pub(super) struct Unit {
    place: Place,
    key: RegPath,
    name: Option<String>,
}

fn clean_changed(path: &str, value: Option<&str>) -> bool {
    super::clean_path(path) != path || value.is_some_and(|v| references::clean(v) != v)
}

fn class_place(c: &[&str]) -> Option<(Place, usize)> {
    match c {
        [id, "defaulticon"]
            if !id.starts_with('.')
                && !matches!(
                    *id,
                    "*" | "clsid"
                        | "interface"
                        | "typelib"
                        | "applications"
                        | "installer"
                        | "directory"
                        | "folder"
                        | "drive"
                        | "allfilesystemobjects"
                        | "systemfileassociations"
                ) =>
        {
            Some((Place::Icon, 2))
        }
        ["typelib", guid, ..] if crate::inventory::is_guid(guid) => Some((Place::TypeLib, 2)),
        ["applications", exe, ..] if exe.ends_with(".exe") && exe.len() > 4 => Some((Place::Application, 2)),
        ["*" | "directory" | "folder" | "drive" | "allfilesystemobjects" | "desktopbackground", "shell", _, ..] => Some((Place::Verb, 3)),
        ["directory", "background", "shell", _, ..] | ["systemfileassociations", _, "shell", _, ..] => Some((Place::Verb, 4)),
        _ => None,
    }
}

/// In a seeded sandbox the two simulated machine views are ordinary distinct HKCU
/// subtrees. Never translate a literal WOW6432Node in the user's own Software branch.
// shortcut: machine stand-ins cover vendor values only. Add more shapes with their own
// view and ownership tests when the lab measures those records.
fn fixture_vendor(env: &Env, key: &RegPath) -> Option<(View, String)> {
    if !env.sandbox || key.hive != Hive::Hkcu {
        return None;
    }
    let root = env.mention_roots.iter().find(|r| r.kind == RootKind::MachineSoftware)?;
    let c = key.below(&root.key)?;
    let (view, vendor) = if c[0] == "wow6432node" { (View::V32, c.get(1)?) } else { (View::V64, &c[0]) };
    (!RESERVED_SOFTWARE.contains(&vendor.as_str())).then(|| (view, vendor.clone()))
}

fn place_of(env: &Env, key: &RegPath, value: Option<&str>) -> Option<Unit> {
    if key.hive == Hive::Hku
        || key.path.split('\\').any(|p| p.is_empty() || p.contains(['\0', '\u{fffd}']))
        || value.is_some_and(|v| v.contains(['\0', '\u{fffd}']))
    {
        return None;
    }
    let val = |place| Some(Unit { place, key: key.clone(), name: Some(value?.to_owned()) });
    let tree = |place, key| Some(Unit { place, key, name: None });
    if env.orphans.env_vars.iter().any(|r| r.same(key)) {
        return val(Place::Environment);
    }
    for root in &env.classes {
        if let Some(c) = key.below(root) {
            let (place, count) = class_place(&c.iter().map(String::as_str).collect::<Vec<_>>())?;
            if place == Place::Icon && value != Some("") {
                return None;
            }
            let mut k = key.clone();
            for _ in count..c.len() {
                k.path.truncate(k.path.rfind('\\')?);
            }
            return tree(place, k);
        }
    }
    let user = env.mention_roots.iter().find(|r| r.kind == RootKind::User)?;
    if key.below(&user.key.child(r"Control Panel\NotifyIconSettings")).is_some_and(|c| c.len() == 1 && c[0].bytes().all(|b| b.is_ascii_digit()))
        && value.is_some_and(|v| v.eq_ignore_ascii_case("ExecutablePath"))
    {
        return tree(Place::Tray, key.clone());
    }
    if let Some((_, vendor)) = fixture_vendor(env, key) {
        return val(Place::Vendor(vendor));
    }
    let c = env.software_roots.iter().find_map(|r| key.below(r))?;
    let rel = c.join("\\");
    match rel.as_str() {
        r"microsoft\directx\usergpupreferences" => val(Place::Gpu),
        r"microsoft\windows\currentversion\search\jumplistdata" => val(Place::JumpList),
        r"microsoft\windows\windows error reporting\runtimeexceptionhelpermodules" => val(Place::ErrorModule),
        r"microsoft\windows\currentversion\ufh\shc" => val(Place::Shortcut),
        _ if rel.starts_with(r"microsoft\windows\currentversion\capabilityaccessmanager\consentstore\")
            && c.len() == 8
            && c[6] == "nonpackaged"
            && value.is_none() =>
        {
            tree(Place::Consent, key.clone())
        }
        _ if !RESERVED_SOFTWARE.contains(&c[0].as_str()) => val(Place::Vendor(c[0].clone())),
        _ => None,
    }
}

/// The exact object read by the eligibility checks, also used for identity and backup.
pub(crate) struct Checked {
    pub target: Target,
    pub group: Group,
    pub tied: bool,
    pub eval: scan::Eval,
}

impl Unit {
    pub(super) fn from_hit(env: &Env, hit: &Hit) -> Check<Self> {
        let key = hit.fixture_key.as_ref().unwrap_or(&hit.key);
        let u = place_of(env, key, hit.value.as_deref()).ok_or("outside table")?;
        if hit.binary || clean_changed(&key.path, hit.value.as_deref()) {
            return Err("binary or abbreviated identity");
        }
        Ok(u)
    }

    /// The walk may start at a descendant, but a stored target must name the exact unit.
    pub(super) fn from_target(env: &Env, t: &Target) -> Option<Self> {
        let (key, name) = match t {
            Target::RegKey { key } => (key, None),
            Target::RegValue { key, name } | Target::RegRevert { key, name, .. } => (key, Some(name.as_str())),
            _ => return None,
        };
        if clean_changed(&key.path, name) {
            return None;
        }
        let u = match name {
            Some(_) => place_of(env, key, name),
            // These whole keys are discovered through a specific value.
            None => place_of(env, key, None)
                .or_else(|| place_of(env, key, Some("")).filter(|u| u.place == Place::Icon))
                .or_else(|| place_of(env, key, Some("ExecutablePath")).filter(|u| u.place == Place::Tray)),
        }?;
        let valid = match t {
            Target::RegKey { .. } => u.name.is_none(),
            Target::RegValue { .. } => u.name.is_some() || (u.place == Place::Icon && name == Some("")),
            Target::RegRevert { .. } => u.place == Place::Environment,
            _ => false,
        };
        (u.key == *key && valid).then_some(u)
    }

    fn group(&self) -> Group {
        match self.place {
            Place::Gpu | Place::JumpList | Place::ErrorModule | Place::Consent | Place::Tray | Place::Shortcut => Group::Traces,
            _ => Group::Registry,
        }
    }

    pub(super) fn key(&self) -> &RegPath {
        &self.key
    }

    pub(super) fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

pub(super) struct Rules<'a> {
    ctx: scan::Ctx<'a>,
    search: &'a Ctx,
    installed: bool,
}

impl<'a> Rules<'a> {
    pub(super) fn new(env: &'a Env, input: &Input<'a>, dir: &'a Path, anchors: &'a Anchors, search: &'a Ctx) -> Self {
        let ctx = scan::Ctx {
            env,
            app: input.app,
            launch: input.launch,
            install_dir: Some(dir),
            ref_dir: None,
            anchors,
            data_volume: scan::data_volume(env),
            msi: None,
            theirs: Default::default(),
        };
        // --app measures the registration as if the program entry had gone. File checks still run.
        let installed = !input.op_id.is_empty() && installed(&ctx, input.forced.is_some());
        Self { ctx, search, installed }
    }

    pub(super) fn review(ctx: &'a scan::Ctx<'a>, search: &'a Ctx, forced: bool) -> Self {
        let fresh = scan::Ctx { data_volume: ctx.data_volume.clone(), theirs: Default::default(), ..*ctx };
        Self { ctx: fresh, search, installed: installed(ctx, forced) }
    }

    pub(super) fn inspect(&self, u: &Unit) -> Check<Checked> {
        let mut judge = Judge { rules: self, waiting: vec![], probes: 0 };
        let (target, ident, tied) = judge.check(u)?;
        let eval = scan::Eval { blocks: judge.waiting, ident, size: 0, user_data: false };
        Ok(Checked { target, group: u.group(), tied, eval })
    }

    pub(super) fn predict(&self, hit: &Hit) -> (String, bool) {
        match Unit::from_hit(self.ctx.env, hit).and_then(|u| self.inspect(&u)) {
            Err(why) => (format!("no: {why}"), false),
            Ok(c) if !c.eval.blocks.is_empty() => ("waits".into(), false),
            Ok(c) => ("yes".into(), c.tied),
        }
    }
}

// shortcut: an MSI entry orphaned with exit 1605 still counts as installed here. Revisit after measuring such entries.
fn installed(ctx: &scan::Ctx, forced: bool) -> bool {
    !forced && ctx.launch.is_none_or(|launch| {
        !matches!(crate::launcher::game_state(launch), None | Some(crate::launcher::GameState::Gone))
            || crate::inventory::entry_state(ctx.app, launch, None, &ctx.env.folders.windows_dir) == EntryState::Present
    })
}

struct Judge<'a> {
    rules: &'a Rules<'a>,
    waiting: Vec<Block>,
    probes: usize,
}

fn owner(key: &RegPath) -> Check<()> {
    if key.hive == Hive::Hklm {
        let sid = registry::open(key, KEY_READ).and_then(|k| registry::key_owner(&k));
        if let Some(b) = references::owner_block(sid) {
            return Err(if b.code == BlockCode::ProtectedRegistry { "Windows owner" } else { "unknown owner" });
        }
    }
    Ok(())
}

fn text(v: &RegVal) -> Check<String> {
    if v.data.len() > MAX_DATA || !v.data.len().is_multiple_of(2) || !matches!(v.kind, 1 | 2 | 7) {
        return Err("unsupported value");
    }
    let units: Vec<_> = v.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    let raw = String::from_utf16(&units).map_err(|_| "invalid UTF-16")?;
    let raw = raw.trim_end_matches('\0');
    if v.kind != 7 && raw.contains('\0') {
        return Err("embedded NUL");
    }
    Ok(raw.replace('\0', "\n"))
}

// Semicolons separate GPU settings, not paths. Accept only the observed numeric fields.
fn gpu_settings(raw: &str) -> bool {
    let settings = raw.trim().strip_suffix(';').unwrap_or(raw.trim());
    settings.split(';').all(|field| field.trim().split_once('=').is_some_and(|(k, v)| matches!(k, "GpuPreference" | "AppStatus") && v.parse::<u32>().is_ok()))
}

fn starts(path: &str, root: &str) -> bool {
    path.strip_prefix(root.trim_end_matches('\\')).is_some_and(|r| r.is_empty() || r.starts_with(['\\', '"', ';', ',', '\n']))
}

fn inside(path: &str, forms: &[String]) -> bool {
    forms.iter().any(|f| starts(path, f))
}

/// A launcher's folder contains games even after their uninstall entries disappear.
/// Check the relative path so a game's own folder remains eligible.
// shortcut: the known nested libraries are Steam and RecompLauncher; extend after measuring another launcher.
fn library_child(path: &str, forms: &[String]) -> bool {
    let path = path.to_lowercase();
    forms.iter().any(|root| {
        path.strip_prefix(root.trim_end_matches('\\'))
            .and_then(|p| p.strip_prefix('\\'))
            .is_some_and(|rel| rel.split('\\').any(|p| matches!(p, "steamapps" | "recomplibrary")))
    })
}

fn local(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1..3] == *b":\\" && !path[2..].contains(':') && !path.split('\\').any(|c| c == ".." || c == ".")
}

impl Judge<'_> {
    fn check(&mut self, u: &Unit) -> Check<(Target, Ident, bool)> {
        let ctx = &self.rules.ctx;
        if self.rules.installed || !self.rules.search.folder {
            return Err("no removed program folder");
        }
        let key = &u.key;
        if ctx.anchors.key_inside(key).is_some() {
            return Err("another program's key");
        }
        owner(key)?;
        if let Some(name) = &u.name {
            let mut tied = true;
            let v = registry::read_value(key, name).map_err(|_| "value unavailable")?;
            if u.place == Place::Environment {
                let t = match self.environment(key, &v)? {
                    Some(previous) => Target::RegRevert { key: key.clone(), name: name.clone(), previous },
                    None => Target::RegValue { key: key.clone(), name: name.clone() },
                };
                return Ok((t, Ident::Value { val: v }, true));
            }
            if scan::value_refers(ctx, &v).is_some() {
                return Err("another program's folder");
            }
            match &u.place {
                Place::Vendor(vendor) => {
                    tied = self.rules.search.own_names.contains(vendor);
                    if !tied && ctx.anchors.vendors.contains_key(vendor) {
                        return Err("another vendor");
                    }
                    if !self.value(key, &v)? {
                        return Err("no owned path");
                    }
                    let hosts = ctx.env.software_roots.iter().any(|root| key.below(&root.child(r"Mozilla\NativeMessagingHosts")).is_some());
                    tied |= vendor == "khronos" || hosts || self.owned(name);
                }
                Place::Gpu | Place::JumpList | Place::ErrorModule => {
                    self.named_path(name)?;
                    match u.place {
                        Place::ErrorModule if v.kind == 4 && v.data.len() == 4 => (),
                        Place::JumpList if v.kind == 11 && v.data.len() == 8 => (),
                        Place::Gpu if v.kind == 1 && gpu_settings(&text(&v)?) => (),
                        _ => return Err("unsupported trace data"),
                    }
                }
                Place::Shortcut => self.shortcut(&v)?,
                _ => return Err("unexpected value"),
            }
            Ok((Target::RegValue { key: key.clone(), name: name.clone() }, Ident::Value { val: v }, tied))
        } else {
            let node = registry::capture(key).map_err(|_| "tree unavailable")?;
            if u.place == Place::Icon {
                let v = default(&node).ok_or("missing icon")?;
                if !node.keys.is_empty() || node.values.len() != 1 {
                    // Only the default value, not any siblings.
                    if scan::value_refers(ctx, v).is_some() || !self.value(key, v)? {
                        return Err("shared icon");
                    }
                    return Ok((Target::RegValue { key: key.clone(), name: String::new() }, Ident::Value { val: v.clone() }, true));
                }
            }
            if ctx.anchors.key_holding(key).is_some() || scan::tree_refers(ctx, &node).is_some() {
                return Err("shared tree");
            }
            match u.place {
                Place::Consent => self.named_path(&key_name_text(&node.name))?,
                Place::Tray => {
                    let v = node.values.iter().find(|v| v.name.eq_ignore_ascii_case("ExecutablePath")).ok_or("missing executable")?;
                    self.named_path(&text(v)?)?;
                }
                Place::Verb => {
                    let cmd = node.keys.iter().find(|k| k.name.eq_ignore_ascii_case("command")).and_then(default).ok_or("missing command")?;
                    if !self.value(key, cmd)? {
                        return Err("foreign command");
                    }
                }
                _ => (),
            }
            if !self.tree(key, &node, &u.place)? && !matches!(u.place, Place::Consent | Place::Tray) {
                return Err("no owned path");
            }
            Ok((Target::RegKey { key: key.clone() }, Ident::Key { node }, true))
        }
    }

    fn owned(&self, path: &str) -> bool {
        let path = path.replace('/', "\\").to_lowercase();
        self.rules.search.origs.iter().any(|f| super::is_under(&path, f.trim_end_matches('\\')))
    }

    fn named_path(&mut self, path: &str) -> Check<()> {
        let path = path.replace('/', "\\");
        let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
        if !local(path) || !self.owned(path) || path.contains(['"', ';', '\n']) {
            return Err("foreign path name");
        }
        self.gone(path)
    }

    fn gone(&mut self, path: &str) -> Check<()> {
        self.probes += 1;
        // shortcut: at most 256 path probes per hit on fixed drives only; revisit if long command lines hit this limit.
        if self.probes > 256 || !local(path) || crate::startup::drive_fixed(Path::new(path)) != Some(true) {
            return Err("unverifiable path");
        }
        if library_child(path, &self.rules.search.origs) {
            return Err("nested game library");
        }
        let p = Path::new(path);
        if self.rules.ctx.anchors.covering(p, self.rules.ctx.install_dir).is_some() {
            return Err("shared path");
        }
        match paths::look_link(p) {
            Look::Unknown => return Err("unreadable path"),
            Look::File | Look::Dir => {
                if !self.waiting.iter().any(|b| b.path.as_deref() == Some(p)) {
                    self.waiting.push(Block { code: BlockCode::AppStillInstalled, detail: format!("the referenced path still exists: {}", p.display()), path: Some(p.into()) });
                }
            }
            Look::Absent => (),
        }
        Ok(())
    }

    fn shortcut(&mut self, v: &RegVal) -> Check<()> {
        if v.kind != 7 {
            return Err("unexpected shortcut type");
        }
        let s = text(v)?;
        let mut parts = s.split('\n');
        let link = parts.next().unwrap_or_default();
        let exe = parts.next().unwrap_or_default();
        if !link.to_lowercase().ends_with(".lnk") || !exe.to_lowercase().ends_with(".exe") || parts.any(|p| p.contains(':') || p.contains(r"\\")) {
            return Err("unexpected shortcut data");
        }
        self.named_path(exe)?;
        self.gone(link)
    }

    fn tree(&mut self, key: &RegPath, n: &RegNode, place: &Place) -> Check<bool> {
        let mut found = false;
        if *place == Place::TypeLib
            && matches!(n.name.to_ascii_lowercase().as_str(), "win16" | "win32" | "win64")
            && !self.value(key, default(n).ok_or("missing library path")?)?
        {
            return Err("shared library");
        }
        for v in &n.values {
            if *place == Place::Tray && v.kind == 3 && v.name.eq_ignore_ascii_case("IconSnapshot") {
                // A cached tray icon is metadata, never evidence of ownership.
                continue;
            }
            if matches!(v.kind, 1 | 2 | 7) {
                found |= self.value(key, v)?;
            } else if !matches!(v.kind, 4 | 11) {
                return Err("opaque tree value");
            }
        }
        for child in &n.keys {
            let sub = key.child(&child.name);
            owner(&sub)?;
            found |= self.tree(&sub, child, place)?;
        }
        Ok(found)
    }

    fn value(&mut self, key: &RegPath, v: &RegVal) -> Check<bool> {
        let raw = text(v)?;
        if raw.contains([';', '\n']) || v.kind == 7 {
            return Err("list outside Environment");
        }
        let (hive, view) = fixture_vendor(self.rules.ctx.env, key).map_or((key.hive, key.view), |(v, _)| (Hive::Hklm, v));
        if references::user_dependent_block(hive, &raw).is_some() {
            return Err("user-dependent expansion");
        }
        let data = if view == View::V32 { references::wow32(&raw, &self.rules.ctx.env.folders.windows_dir) } else { registry::expand_env(&raw) };
        let mut own = false;
        let mut windows = false;
        for s in [&v.name, &data] {
            let s = s.replace('/', "\\").to_lowercase();
            if s.contains(r"\\") {
                return Err("network or escaped path");
            }
            for (i, _) in s.match_indices(":\\") {
                if i == 0 || !s.as_bytes()[i - 1].is_ascii_alphabetic() || (i > 1 && s.as_bytes()[i - 2].is_ascii_alphanumeric()) {
                    return Err("ambiguous path");
                }
                let tail = &s[i - 1..];
                if !inside(tail, &self.rules.search.origs) {
                    if starts(tail, &paths::norm(&self.rules.ctx.env.folders.windows_dir)) {
                        windows = true;
                        continue;
                    }
                    return Err("foreign path");
                }
                let mut probed = false;
                for end in tail.match_indices([' ', ',', '"', ';', '\n']).map(|(i, _)| i).chain([tail.len()]) {
                    let p = &tail[..end];
                    if inside(p, &self.rules.search.origs) {
                        if p[2..].contains(':') {
                            break;
                        }
                        self.gone(p)?;
                        probed = true;
                    }
                    if tail.as_bytes().get(end).is_some_and(|b| matches!(b, b'"' | b';' | b'\n')) {
                        break;
                    }
                }
                if !probed {
                    return Err("ambiguous path");
                }
                own = true;
            }
        }
        if windows && !own {
            return Err("Windows-only path");
        }
        Ok(own)
    }
}

fn default(n: &RegNode) -> Option<&RegVal> {
    n.values.iter().find(|v| v.name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_not_the_launcher() {
        let path = r"D:\Steam\SteamApps\common\Racer\game.exe";
        assert!(library_child(path, &[r"d:\steam".into()]));
        assert!(library_child(r"D:\Launcher\RecompLibrary\game\game.exe", &[r"d:\launcher".into()]));
        assert!(!library_child(path, &[r"d:\steam\steamapps\common\racer".into()]));
        assert!(!library_child(r"D:\Steam\steamapps-helper.exe", &[r"d:\steam".into()]));
    }

    #[test]
    fn path_boundaries_and_short_forms() {
        let forms = [r"c:\program files\mine".into(), r"c:\progra~1\mine".into()];
        assert!(inside(r"c:\progra~1\mine\file.dll", &forms));
        assert!(inside(r#"c:\program files\mine",1"#, &forms));
        assert!(!inside(r"c:\program files\mine other", &forms));
        assert!(!inside(r"c:\program files\mine2", &forms));
        assert!(!local(r"c:\program files\mine\..\outside"));
        assert!(!local(r"\\server\share\x"));
        assert!(gpu_settings("GpuPreference=2; "));
        assert!(!gpu_settings(r"GpuPreference=2;D:\Other"));
    }
}
