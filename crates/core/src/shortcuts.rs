//! `.lnk` enumeration and COM-based resolution. Resolution never calls `Resolve()`, which can modify a link.
use crate::paths::{REPARSE_ATTR, is_local_abs};
use crate::{Error, Result};
use std::ffi::OsString;
use std::fs;
use crate::wide;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToString};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SHGetNameFromIDList, SIGDN_DESKTOPABSOLUTEPARSING, ShellLink};
use windows::core::{GUID, Interface, PCWSTR};

/// `System.AppUserModel.ID`: the explicit application ID of a shortcut or a window.
pub const PKEY_APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

/// Calls `CoUninitialize` on drop only if this guard's `CoInitializeEx` succeeded (RPC_E_CHANGED_MODE is fine).
pub struct ComGuard(bool);

impl ComGuard {
    pub fn new() -> ComGuard {
        // SAFETY: plain COM initialisation for the current thread.
        ComGuard(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok())
    }
}
impl Default for ComGuard {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

/// Recursive `.lnk` search; reparse entries are never descended. Depth 4 for the Start Menu, 1 for desktops.
pub fn list_links(roots: &[PathBuf], max_depth: usize) -> Vec<PathBuf> {
    fn rec(dir: &Path, depth: usize, max: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(md) = fs::symlink_metadata(e.path()) else { continue };
            if md.file_attributes() & REPARSE_ATTR != 0 {
                continue;
            }
            if md.is_dir() {
                if depth < max {
                    rec(&e.path(), depth + 1, max, out);
                }
            } else if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    for r in roots {
        rec(r, 1, max_depth, &mut out);
    }
    out
}

/// The link's target path (fully expanded long path). None for advertised MSI shortcuts or unreadable links.
pub fn resolve(lnk: &Path) -> Option<PathBuf> {
    let _com = ComGuard::new();
    let w = wide(lnk);
    // SAFETY: COM calls on interfaces created here; buffers outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf = link.cast::<IPersistFile>().ok()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM(0)).ok()?; // STGM_READ
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if n == 0 {
            return None;
        }
        let p = PathBuf::from(OsString::from_wide(&buf[..n]));
        is_local_abs(&p).then_some(p)
    }
}

/// The link's program and arguments as one command line (`"<path>" <args>`, or the arguments alone for a link without a file path), read only:
/// never `Resolve()`. None when the link cannot be loaded.
pub fn link_command(lnk: &Path) -> Option<String> {
    let _com = ComGuard::new();
    let w = wide(lnk);
    // SAFETY: as in `resolve`; the buffers outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf = link.cast::<IPersistFile>().ok()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM(0)).ok()?; // STGM_READ
        let cut = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
        let mut path = [0u16; 1024];
        let path = if link.GetPath(&mut path, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0).is_ok() { cut(&path) } else { String::new() };
        let mut args = vec![0u16; 32768];
        let args = if link.GetArguments(&mut args).is_ok() { cut(&args) } else { String::new() };
        Some(match (path.is_empty(), args.is_empty()) {
            (true, _) => args,
            (false, true) => format!("\"{path}\""),
            (false, false) => format!("\"{path}\" {args}"),
        })
    }
}

/// What a link names, read only (never `Resolve()`): its command line as `link_command` gives it, its working folder and its icon file (the index
/// after the comma is dropped). Any of the three may be empty. None when the link cannot be loaded. The orphans report indexes all three.
pub fn link_texts(lnk: &Path) -> Option<[String; 3]> {
    let command = link_command(lnk)?;
    let _com = ComGuard::new();
    let w = wide(lnk);
    // SAFETY: as in `resolve`; the buffers outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf = link.cast::<IPersistFile>().ok()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM(0)).ok()?; // STGM_READ
        let cut = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
        let mut dir = vec![0u16; 32768];
        let dir = if link.GetWorkingDirectory(&mut dir).is_ok() { cut(&dir) } else { String::new() };
        let (mut icon, mut index) = (vec![0u16; 32768], 0i32);
        let icon = if link.GetIconLocation(&mut icon, &mut index).is_ok() { cut(&icon) } else { String::new() };
        Some([command, dir, icon])
    }
}

/// The `shell:AppsFolder\<family>!<app id>` name a link opens, read only (never `Resolve()`): the parsing name of the link's ID list (what Windows
/// writes for a link made from the Start menu or "Create shortcut"), else the argument of a link that runs `explorer.exe shell:AppsFolder\...` (the
/// hand-made form, also what the sandbox stand-in creates). None for every other link. The text is untrusted: only matched, never opened.
pub fn aumid(lnk: &Path) -> Option<String> {
    let _com = ComGuard::new();
    let w = wide(lnk);
    // SAFETY: as in `resolve`; the ID list belongs to the link and is freed with CoTaskMemFree.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf = link.cast::<IPersistFile>().ok()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM(0)).ok()?;
        const PREFIX: &str = "shell:appsfolder\\";
        let is_aumid = |s: &str| s.to_lowercase().starts_with(PREFIX);
        if let Ok(pidl) = link.GetIDList()
            && !pidl.is_null()
        {
            let name = SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING).ok();
            CoTaskMemFree(Some(pidl as *const _));
            if let Some(n) = name {
                let s = n.to_string().unwrap_or_default();
                CoTaskMemFree(Some(n.0 as *const _));
                if is_aumid(&s) {
                    return Some(s);
                }
            }
        }
        let mut args = vec![0u16; 2048];
        link.GetArguments(&mut args).ok()?;
        let s = String::from_utf16_lossy(&args[..args.iter().position(|&c| c == 0).unwrap_or(args.len())]);
        let s = s.trim().trim_matches('"');
        is_aumid(s).then(|| s.to_string())
    }
}

/// What a link holds, read only (never `Resolve()`), from one load: its local absolute target (None for an advertised MSI or non-file link) and its
/// explicit `System.AppUserModel.ID` (None when empty, over 128 characters or with a control character). The outer None is a link that cannot be loaded.
/// Both texts are untrusted: only matched.
pub fn link_facts(lnk: &Path) -> Option<(Option<PathBuf>, Option<String>)> {
    let _com = ComGuard::new();
    let w = wide(lnk);
    // SAFETY: as in `resolve`; the buffers outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf = link.cast::<IPersistFile>().ok()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM(0)).ok()?;
        let mut buf = [0u16; 1024];
        let target = link
            .GetPath(&mut buf, std::ptr::null_mut::<WIN32_FIND_DATAW>(), 0)
            .ok()
            .map(|_| PathBuf::from(OsString::from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])))
            .filter(|p| is_local_abs(p));
        let id = link.cast::<IPropertyStore>().ok().and_then(|s| {
            let pv = s.GetValue(&PKEY_APP_ID).ok()?;
            let mut b = [0u16; 256];
            PropVariantToString(&pv, &mut b).ok()?;
            let t = String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
            let t = t.trim();
            (!t.is_empty() && t.chars().count() <= 128 && !t.chars().any(char::is_control)).then(|| t.to_string())
        });
        Some((target, id))
    }
}

/// The explicit `System.AppUserModel.ID` of a link (`link_facts`).
pub fn explicit_aumid(lnk: &Path) -> Option<String> {
    link_facts(lnk)?.1
}

/// Sets the explicit ID of an existing link as VT_LPWSTR, the type Windows writes (`PROPVARIANT::from(&str)` makes a VT_BSTR). Sandbox, tests and lab only.
pub fn set_aumid(lnk: &Path, id: &str) -> Result<()> {
    let _com = ComGuard::new();
    let w = wide(lnk);
    let mut text: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    // SAFETY: as in `resolve`; the string is copied to CoTaskMem memory that the PROPVARIANT owns and frees on drop.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| Error(e.to_string()))?;
        let pf = link.cast::<IPersistFile>()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM(2))?; // STGM_READWRITE
        let store = link.cast::<IPropertyStore>()?;
        let mem = CoTaskMemAlloc(text.len() * 2) as *mut u16;
        if mem.is_null() {
            return Err(Error("out of memory".into()));
        }
        std::ptr::copy_nonoverlapping(text.as_mut_ptr(), mem, text.len());
        let mut pv = PROPVARIANT::default();
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = windows::core::PWSTR(mem);
        store.SetValue(&PKEY_APP_ID, &pv)?;
        store.Commit()?;
        pf.Save(PCWSTR(w.as_ptr()), true)?;
    }
    Ok(())
}

/// `(family, app id)` of a `shell:AppsFolder\<family>!<app id>` name; None for any other text, an invalid family or an unusual app id.
pub fn aumid_parts(name: &str) -> Option<(String, String)> {
    const PREFIX: &str = "shell:appsfolder\\";
    let rest = name.get(PREFIX.len()..).filter(|_| name[..PREFIX.len()].eq_ignore_ascii_case(PREFIX))?;
    split_aumid(rest)
}

/// `(family, app id)` of a bare `<family>!<app id>` (the `System.AppUserModel.ID` of a window, the `Appid:` of a taskbar button); None for any
/// other text, an invalid family or an unusual app id. A desktop program's AUMID has no valid family, so it gives None.
pub fn split_aumid(aumid: &str) -> Option<(String, String)> {
    let (fam, app) = aumid.split_once('!')?;
    let app_ok = !app.is_empty() && app.len() <= 64 && app.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    (crate::msix::valid_family(fam) && app_ok).then(|| (fam.to_string(), app.to_string()))
}

/// Creates a link (sandbox and tests only).
pub fn create(lnk: &Path, target: &Path) -> Result<()> {
    create_args(lnk, target, "")
}

/// `create` with arguments (the sandbox stand-ins of `who`).
pub fn create_args(lnk: &Path, target: &Path, args: &str) -> Result<()> {
    let _com = ComGuard::new();
    let (l, t, a) = (wide(lnk), wide(target), wide(Path::new(args)));
    let dir = wide(target.parent().unwrap_or(Path::new("")));
    // SAFETY: as in `resolve`.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| Error(e.to_string()))?;
        link.SetPath(PCWSTR(t.as_ptr()))?;
        if !args.is_empty() {
            link.SetArguments(PCWSTR(a.as_ptr()))?;
        }
        link.SetWorkingDirectory(PCWSTR(dir.as_ptr()))?;
        link.cast::<IPersistFile>()?.Save(PCWSTR(l.as_ptr()), true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_resolve_and_list() {
        let t = tempfile::tempdir().unwrap();
        let root = crate::paths::canonical(t.path()).unwrap();
        let target = root.join("app.exe");
        fs::write(&target, b"x").unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        let lnk = root.join("sub").join("App.lnk");
        create(&lnk, &target).unwrap();
        assert_eq!(resolve(&lnk).unwrap(), target);
        let _outer = ComGuard::new(); // as `scan::links_into` holds it: the inner guard only counts up and down
        assert_eq!(resolve(&lnk).unwrap(), target);
        assert_eq!(list_links(std::slice::from_ref(&root), 4), vec![lnk.clone()]);
        assert!(list_links(std::slice::from_ref(&root), 1).is_empty());
    }

    #[test]
    fn aumid_names_are_read_and_checked() {
        let fam = "Vendor.App_8wekyb3d8bbwe";
        assert_eq!(aumid_parts(&format!(r"shell:AppsFolder\{fam}!App")), Some((fam.to_string(), "App".to_string())));
        assert_eq!(aumid_parts(&format!(r"SHELL:APPSFOLDER\{fam}!Sub.App-1")).map(|x| x.1), Some("Sub.App-1".to_string()));
        for bad in [format!(r"shell:AppsFolder\{fam}"), r"shell:AppsFolder\..\x_8wekyb3d8bbwe!App".to_string(), format!(r"shell:AppsFolder\{fam}!"), format!(r"shell:AppsFolder\{fam}!A B"), "shell:AppsFolder\\".into(), "ö".into(), format!(r"C:\{fam}!App")] {
            assert_eq!(aumid_parts(&bad), None, "{bad}");
        }
        let t = tempfile::tempdir().unwrap();
        let root = crate::paths::canonical(t.path()).unwrap();
        let hand_made = root.join("Store.lnk");
        create_args(&hand_made, &root.join("explorer.exe"), &format!(r"shell:AppsFolder\{fam}!App")).unwrap();
        assert_eq!(aumid(&hand_made).as_deref(), Some(format!(r"shell:AppsFolder\{fam}!App").as_str()));
        let plain = root.join("Plain.lnk");
        create_args(&plain, &root.join("p.exe"), "/x").unwrap();
        assert_eq!(aumid(&plain), None);
        assert_eq!(aumid(&root.join("missing.lnk")), None);
    }

    #[test]
    fn explicit_id_round_trips_as_a_string() {
        let t = tempfile::tempdir().unwrap();
        let root = crate::paths::canonical(t.path()).unwrap();
        let (target, lnk) = (root.join("app.exe"), root.join("A.lnk"));
        create(&lnk, &target).unwrap();
        assert_eq!(link_facts(&lnk), Some((Some(target.clone()), None)), "no ID yet");
        for id in ["zoom.us.Zoom Video Meetings", "Vendor.App", "électron.app.x"] {
            set_aumid(&lnk, id).unwrap();
            assert_eq!(link_facts(&lnk), Some((Some(target.clone()), Some(id.to_string()))), "{id}: the target survives the write");
            assert_eq!(explicit_aumid(&lnk).as_deref(), Some(id));
        }
        set_aumid(&lnk, &"x".repeat(129)).unwrap();
        assert_eq!(explicit_aumid(&lnk), None, "over 128 characters");
        set_aumid(&lnk, "a\u{1}b").unwrap();
        assert_eq!(explicit_aumid(&lnk), None, "a control character");
        set_aumid(&lnk, "  ").unwrap();
        assert_eq!(explicit_aumid(&lnk), None, "blank");
        assert_eq!(link_facts(&root.join("missing.lnk")), None);
    }

    #[test]
    fn split_aumid_table() {
        let fam = "Vendor.App_8wekyb3d8bbwe";
        let ok = |t: &str| split_aumid(t);
        assert_eq!(ok(&format!("{fam}!App")), Some((fam.to_string(), "App".to_string())), "bare");
        assert_eq!(ok(&format!("{fam}!Sub.App-1_x")).map(|x| x.1), Some("Sub.App-1_x".to_string()));
        assert_eq!(aumid_parts(&format!(r"shell:AppsFolder\{fam}!App")), ok(&format!("{fam}!App")), "the prefixed form gives the same pair");
        let long = "a".repeat(65);
        for bad in [fam.to_string(), "Vendor.App!App".to_string(), "x!App".to_string(), format!("{fam}!"), format!("{fam}!{long}"), format!("{fam}!A B"), format!(r"shell:AppsFolder\{fam}!App"), "Microsoft.Windows.Explorer".to_string(), String::new()] {
            assert_eq!(ok(&bad), None, "{bad}");
        }
        assert_eq!(ok(&format!("{fam}!{}", "a".repeat(64))).map(|x| x.1.len()), Some(64));
    }

    #[test]
    fn link_command_reads_program_and_arguments() {
        let t = tempfile::tempdir().unwrap();
        let root = crate::paths::canonical(t.path()).unwrap();
        let (with, without) = (root.join("a.lnk"), root.join("b.lnk"));
        create_args(&with, &root.join("p q.exe"), r#"/c "x y" /z"#).unwrap();
        create(&without, &root.join("p.exe")).unwrap();
        assert_eq!(link_command(&with).unwrap(), format!(r#""{}" /c "x y" /z"#, root.join("p q.exe").display()));
        assert_eq!(link_command(&without).unwrap(), format!(r#""{}""#, root.join("p.exe").display()));
        assert_eq!(link_command(&root.join("missing.lnk")), None);
    }
}
