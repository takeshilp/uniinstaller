//! UninstallString -> Launch. Longest-first prefix probing over absolute paths only; msiexec is rewritten to /X.
use crate::model::Launch;
use crate::paths::{Look, is_local_abs, look};
use crate::registry::expand_env;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::UI::Shell::CommandLineToArgvW;
use windows::core::PCWSTR;

pub const EXE_EXT: &[&str] = &["exe", "com", "bat", "cmd"];

/// The text of the error when the file a command names is not there (`ops::uninstaller_gone` tells this error from every other one).
pub const EXE_NOT_FOUND: &str = "executable not found";

/// The text of the refusal when a path cannot be looked at (access denied, an untrusted junction): "present" would grant a launch here, so the
/// command is not parsed at all and never falls back to a shorter prefix (docs/redirection-guard.md, class B).
pub const CANNOT_LOOK: &str = "cannot look";

/// A bare name (no `\`) resolves only to `system_dir\<name>`, never through the CWD or PATH.
fn resolve_bare(token: &str, system_dir: &Path, look: &dyn Fn(&Path) -> Look) -> Result<Option<PathBuf>, String> {
    if token.contains(['\\', '/']) {
        return Ok(None);
    }
    let name = if Path::new(token).extension().is_some() { token.to_string() } else { format!("{token}.exe") };
    let p = system_dir.join(name);
    match look(&p) {
        Look::File => Ok(Some(p)),
        Look::Unknown => Err(CANNOT_LOOK.into()),
        _ => Ok(None),
    }
}

/// Splits a command line into the executable and the verbatim tail. Pure: the filesystem is behind `look`. A probed path that cannot be looked at
/// (`Look::Unknown`) is `Err(CANNOT_LOOK)` at once, never "try a shorter prefix".
pub fn split_command(s: &str, system_dir: &Path, look: &dyn Fn(&Path) -> Look) -> Result<(PathBuf, String), String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty".into());
    }
    let (exe, tail) = if let Some(rest) = s.strip_prefix('"') {
        let end = rest.find('"').ok_or("unbalanced quote")?;
        let first = &rest[..end];
        let tail = rest[end + 1..].trim_start().to_string();
        let p = PathBuf::from(first);
        if is_local_abs(&p) {
            (p, tail)
        } else {
            (resolve_bare(first, system_dir, look)?.ok_or(EXE_NOT_FOUND)?, tail)
        }
    } else {
        // Probe from the longest prefix to the shortest, so `C:\Program Files\x.exe` never resolves to `C:\Program`.
        let mut cuts: Vec<usize> = s.match_indices(' ').map(|(i, _)| i).collect();
        cuts.push(s.len());
        let mut found = None;
        for &c in cuts.iter().rev() {
            let prefix = Path::new(&s[..c]);
            if !is_local_abs(prefix) {
                continue;
            }
            match look(prefix) {
                Look::File => {
                    found = Some((prefix.to_path_buf(), s[c..].trim_start().to_string()));
                    break;
                }
                Look::Unknown => return Err(CANNOT_LOOK.into()),
                _ => {}
            }
        }
        match found {
            Some(f) => f,
            None => {
                let (tok, tail) = s.split_once(' ').unwrap_or((s, ""));
                (resolve_bare(tok, system_dir, look)?.ok_or(EXE_NOT_FOUND)?, tail.trim_start().to_string())
            }
        }
    };
    let ok = exe.extension().and_then(|e| e.to_str()).is_some_and(|e| EXE_EXT.contains(&e.to_lowercase().as_str()));
    if !ok {
        return Err("unsupported executable type".into());
    }
    Ok((exe, tail))
}

/// First `{8-4-4-4-12}` GUID in `s`.
pub(crate) fn find_guid(s: &str) -> Option<String> {
    (0..s.len().saturating_sub(37)).find_map(|i| {
        let w = s.get(i..i + 38)?;
        let wb = w.as_bytes();
        let ok = wb[0] == b'{'
            && wb[37] == b'}'
            && [9, 14, 19, 24].iter().all(|&k| wb[k] == b'-')
            && w[1..37].chars().enumerate().all(|(j, c)| [8, 13, 18, 23].contains(&j) || c.is_ascii_hexdigit());
        ok.then(|| w.to_string())
    })
}

pub(crate) fn argv_of(tail: &str) -> Vec<String> {
    if tail.trim().is_empty() {
        return vec![];
    }
    // The dummy program name makes the first token follow the program-name rules, and an empty string
    // would make the API return the current exe path.
    let w: Vec<u16> = format!("x {tail}").encode_utf16().chain(std::iter::once(0)).collect();
    let mut n = 0i32;
    // SAFETY: the returned array is read within bounds and freed with LocalFree.
    unsafe {
        let p = CommandLineToArgvW(PCWSTR(w.as_ptr()), &mut n);
        if p.is_null() {
            return vec![];
        }
        let out = (1..n as usize).map(|i| (*p.add(i)).to_string().unwrap_or_default()).collect();
        let _ = LocalFree(Some(HLOCAL(p as *mut _)));
        out
    }
}

/// `expand_env` is applied by the caller; `look` decides what counts as an existing file.
pub fn parse_with(raw: &str, system_dir: &Path, product_code: Option<&str>, look: &dyn Fn(&Path) -> Look) -> Result<Launch, String> {
    let (mut exe, mut tail) = split_command(raw, system_dir, look)?;
    let mut msi_product = None;
    let stem = exe.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    if stem == "msiexec" {
        exe = system_dir.join("msiexec.exe");
        let guid = find_guid(&tail).or_else(|| product_code.map(str::to_string)).ok_or("msiexec command without a product code")?;
        // Never /quiet or /norestart. /X also turns a /I modify or repair command into removal.
        tail = format!("/X{guid}");
        msi_product = Some(guid);
    }
    match look(&exe) {
        Look::File => {}
        Look::Unknown => return Err(CANNOT_LOOK.into()),
        _ => return Err(EXE_NOT_FOUND.into()),
    }
    let argv = argv_of(&tail);
    Ok(Launch { raw: raw.to_string(), exe, args: tail, argv, msi_product, package_full_name: None, launcher: None, ..Default::default() })
}

/// Real filesystem and environment expansion. `QuietUninstallString` is not read here: `quiet::detect` judges it separately (docs/quiet.md).
pub fn parse_uninstall(raw: &str, system_dir: &Path, product_code: Option<&str>) -> Result<Launch, String> {
    let mut l = parse_with(&expand_env(raw), system_dir, product_code, &look)?;
    l.raw = raw.to_string();
    Ok(l)
}

/// One argument of a command line, quoted so `CommandLineToArgvW` (and the C runtime) reads it back as exactly `s`: quoted when it is empty or holds a
/// space, tab or quote; backslashes before a quote and at the end of a quoted text are doubled, every quote gets a backslash.
pub fn quote_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '"', '\n', '\u{b}']) {
        return s.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for c in s.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                out.push(c);
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn quote_arg_round_trips_through_the_windows_parser() {
        for s in ["plain", "", "two words", r"C:\Program Files\x", r"trail\", r"trail \", r#"a"b"#, r#"a\"b"#, r#"a\\"b c"#, "tab\there", r"--profile-directory=Profile 1"] {
            let line = format!("x.exe {}", quote_arg(s));
            assert_eq!(argv_via_windows(&line).get(1).map(String::as_str), Some(s), "{line}");
        }
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg(r"a b\"), r#""a b\\""#);
    }

    /// The arguments Windows itself makes of a command line.
    fn argv_via_windows(line: &str) -> Vec<String> {
        let w: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
        let mut n = 0i32;
        // SAFETY: `w` is NUL terminated; the returned block is freed with LocalFree after copying.
        unsafe {
            let p = CommandLineToArgvW(PCWSTR(w.as_ptr()), &mut n);
            let v = (0..n as usize).map(|i| (*p.add(i)).to_string().unwrap()).collect();
            let _ = LocalFree(Some(HLOCAL(p as *mut _)));
            v
        }
    }

    const SYS: &str = r"C:\Windows\System32";
    fn fs(files: &[&str]) -> impl Fn(&Path) -> Look {
        let set: HashSet<String> = files.iter().map(|f| f.to_lowercase()).collect();
        move |p: &Path| {
            assert!(is_local_abs(p), "look() called with a relative path: {}", p.display());
            if set.contains(&p.to_string_lossy().to_lowercase()) { Look::File } else { Look::Absent }
        }
    }
    /// `fs`, except that anything at or under `hidden` cannot be looked at.
    fn fs_hiding(files: &[&str], hidden: &'static str) -> impl Fn(&Path) -> Look {
        let inner = fs(files);
        move |p: &Path| if crate::paths::same_or_inside(p, Path::new(hidden)) { Look::Unknown } else { inner(p) }
    }
    fn split(s: &str, files: &[&str]) -> Result<(PathBuf, String), String> {
        split_command(s, Path::new(SYS), &fs(files))
    }

    #[test]
    fn split_quoted() {
        let (e, t) = split(r#""C:\Program Files\A\un.exe" /S /D="x y""#, &[]).unwrap();
        assert_eq!(e, PathBuf::from(r"C:\Program Files\A\un.exe"));
        assert_eq!(t, r#"/S /D="x y""#);
    }

    #[test]
    fn split_unquoted_longest_prefix() {
        let (e, t) = split(r"C:\Program Files\A B\un.exe /S", &[r"C:\Program Files\A B\un.exe"]).unwrap();
        assert_eq!(e, PathBuf::from(r"C:\Program Files\A B\un.exe"));
        assert_eq!(t, "/S");
    }

    #[test]
    fn split_prefers_longest_over_c_program_trap() {
        // `C:\Program.exe` exists as a hijack file; the real exe is longer.
        let files = [r"C:\Program.exe", r"C:\Program Files\A\un.exe"];
        let (e, _) = split(r"C:\Program Files\A\un.exe -x", &files).unwrap();
        assert_eq!(e, PathBuf::from(r"C:\Program Files\A\un.exe"));
        assert!(split(r"C:\Program Files\A\un.exe -x", &[r"C:\Program"]).is_err());
    }

    #[test]
    fn bare_name_resolves_to_system_dir() {
        let (e, t) = split("cmd /c exit 0", &[r"C:\Windows\System32\cmd.exe"]).unwrap();
        assert_eq!(e, PathBuf::from(r"C:\Windows\System32\cmd.exe"));
        assert_eq!(t, "/c exit 0");
        assert_eq!(split("nothere /x", &[]).unwrap_err(), "executable not found");
    }

    /// Class B: a probe that cannot be looked at refuses the command, it never falls back to a shorter prefix.
    #[test]
    fn unknown_look_refuses_instead_of_trying_a_shorter_prefix() {
        // `C:\link\app\unins.exe /S` with the folder behind an untrusted junction: the shorter prefix `C:\link\app\unins.exe` never becomes the exe
        let files = [r"C:\link\app\unins.exe"];
        let hide = fs_hiding(&files, r"C:\link");
        assert_eq!(split_command(r"C:\link\app\unins.exe /S", Path::new(SYS), &hide).unwrap_err(), CANNOT_LOOK);
        assert_eq!(split_command(r"C:\link\app\unins.exe", Path::new(SYS), &hide).unwrap_err(), CANNOT_LOOK);
        // a path that is not under the hidden folder is unaffected
        assert!(split_command(r"C:\ok\unins.exe /S", Path::new(SYS), &fs_hiding(&[r"C:\ok\unins.exe"], r"C:\link")).is_ok());
        // the System folder cannot be looked at: a bare name is refused, not "not found"
        assert_eq!(split_command("cmd /c exit 0", Path::new(SYS), &fs_hiding(&[], SYS)).unwrap_err(), CANNOT_LOOK);
        // a quoted absolute path is checked at the end
        assert_eq!(parse_with(r#""C:\link\un.exe" /S"#, Path::new(SYS), None, &fs_hiding(&[], r"C:\link")).unwrap_err(), CANNOT_LOOK);
        // a folder where the exe should be is not an exe
        assert_eq!(parse_with(r#""C:\a\un.exe" /S"#, Path::new(SYS), None, &|_: &Path| Look::Dir).unwrap_err(), "executable not found");
    }

    #[test]
    fn empty_and_unbalanced() {
        assert_eq!(split("  ", &[]).unwrap_err(), "empty");
        assert_eq!(split(r#""C:\a\b.exe /S"#, &[]).unwrap_err(), "unbalanced quote");
    }

    #[test]
    fn rejects_unsupported_extension() {
        assert_eq!(split(r"C:\a\b.msi /x", &[r"C:\a\b.msi"]).unwrap_err(), "unsupported executable type");
        assert_eq!(split(r#""C:\a\b.dll""#, &[]).unwrap_err(), "unsupported executable type");
    }

    #[test]
    fn relative_prefix_never_probed() {
        // The fake `look` panics on a relative path; none must be probed.
        assert!(split(r"setup\un.exe /S", &[]).is_err());
        assert!(split(r"..\un.exe", &[]).is_err());
        assert!(split(r"sub dir\un.exe /S", &[]).is_err());
        assert_eq!(split(r#""un.exe" /S"#, &[]).unwrap_err(), "executable not found");
    }

    #[test]
    fn msiexec_i_becomes_x() {
        let g = "{8B1E2B3A-0000-4C4C-9999-ABCDEF012345}";
        let files = [r"C:\Windows\System32\msiexec.exe"];
        for raw in [format!("MsiExec.exe /I{g}"), format!("msiexec /i {g} /quiet /norestart"), format!("msiexec.exe /X{g}")] {
            let l = parse_with(&raw, Path::new(SYS), None, &fs(&files)).unwrap();
            assert_eq!(l.args, format!("/X{g}"));
            assert_eq!(l.msi_product.as_deref(), Some(g));
            assert_eq!(l.exe, PathBuf::from(r"C:\Windows\System32\msiexec.exe"));
            assert_eq!(l.argv, vec![format!("/X{g}")]);
        }
    }

    #[test]
    fn msiexec_without_guid_uses_product_code_or_errors() {
        let files = [r"C:\Windows\System32\msiexec.exe"];
        let g = "{8B1E2B3A-0000-4C4C-9999-ABCDEF012345}";
        let l = parse_with("msiexec.exe /i package.msi", Path::new(SYS), Some(g), &fs(&files)).unwrap();
        assert_eq!(l.args, format!("/X{g}"));
        assert_eq!(parse_with("msiexec.exe /i package.msi", Path::new(SYS), None, &fs(&files)).unwrap_err(), "msiexec command without a product code");
    }

    #[test]
    fn argv_of_tail() {
        assert_eq!(argv_of(r#"/S "C:\a b\c" x\"y"#), vec!["/S", r"C:\a b\c", "x\"y"]);
        assert!(argv_of("").is_empty());
    }

    #[test]
    fn parse_uninstall_real_cmd() {
        let sys = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
        let l = parse_uninstall(r"%SystemRoot%\System32\cmd.exe /c exit 0", &sys, None).unwrap();
        assert_eq!(l.args, "/c exit 0");
        assert_eq!(l.raw, r"%SystemRoot%\System32\cmd.exe /c exit 0");
        assert!(parse_uninstall(r"C:\nonexistent dir\un.exe /S", &sys, None).is_err());
    }
}
