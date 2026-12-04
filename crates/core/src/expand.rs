//! `%NAME%` expansion that does not depend on the user (docs/services.md, docs/handlers.md). The Service Control Manager expands in the system
//! environment, the Task Scheduler in the task principal's, Explorer in each user's. A process that expands with its own environment sees what
//! its user set in `HKCU\Environment`, and an elevated process or the helper gets an environment built from the user's profile: so text that
//! lives machine-wide is judged here, by the system block or by a user-independent agreement, never by the process alone.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// One piece of expanded text: literal text, or a defined name with its value.
enum Piece {
    Lit(String),
    Var(String, String),
}

/// Windows' `%NAME%` semantics: a pair of `%` around a defined name is replaced; an undefined or empty pair stays literal and the scan goes on after
/// its closing `%` (so `%1`, `%L`, `%*` stay); a lone `%` stays. Expansion is not recursive. Checked against `ExpandEnvironmentStringsW` by a test.
fn scan(raw: &str, get: &dyn Fn(&str) -> Option<String>) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find('%') {
        lit.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('%') else {
            lit.push_str(&rest[i..]);
            rest = "";
            break;
        };
        let name = &after[..j];
        match (!name.is_empty()).then(|| get(name)).flatten() {
            Some(v) => {
                if !lit.is_empty() {
                    out.push(Piece::Lit(std::mem::take(&mut lit)));
                }
                out.push(Piece::Var(name.to_string(), v));
            }
            None => {
                // undefined: `%name` stays and the closing `%` may open the next pair (measured against ExpandEnvironmentStringsW)
                lit.push_str(&rest[i..i + 1 + j]);
                rest = &after[j..];
                continue;
            }
        }
        rest = &after[j + 1..];
    }
    lit.push_str(rest);
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    out
}

fn join(pieces: Vec<Piece>) -> String {
    pieces.into_iter().map(|p| match p { Piece::Lit(s) | Piece::Var(_, s) => s }).collect()
}

/// `raw` with every name `get` defines replaced. Pure.
pub fn expand_with(raw: &str, get: &dyn Fn(&str) -> Option<String>) -> String {
    join(scan(raw, get))
}

/// The machine environment block (`CreateEnvironmentBlock` without a token: system variables only), parsed into upper-case names.
fn read_system_vars() -> HashMap<String, String> {
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    let mut map = HashMap::new();
    let mut block = std::ptr::null_mut();
    // SAFETY: the block is a double-NUL-terminated UTF-16 list that stays valid until DestroyEnvironmentBlock; it is copied before that.
    unsafe {
        if CreateEnvironmentBlock(&mut block, None, false).is_err() || block.is_null() {
            return map;
        }
        let mut p = block as *const u16;
        while *p != 0 {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let entry = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            if let Some((k, v)) = entry.split_once('=').filter(|(k, _)| !k.is_empty()) {
                // measured (docs/services.md): without a token the block holds the Default profile as USERPROFILE and SYSTEM as USERNAME; they are
                // no machine value, so they stay literal like the other per-user names
                if !["USERPROFILE", "USERNAME"].contains(&k.to_uppercase().as_str()) {
                    map.insert(k.to_uppercase(), v.to_string());
                }
            }
            p = p.add(n + 1);
        }
        let _ = DestroyEnvironmentBlock(block);
    }
    map
}

/// The system variables, read once per process.
// shortcut: read once per process; a machine variable changed while the app or helper runs needs a restart of it, and an unreadable block is empty
// (every name then stays literal, which fails closed).
pub fn system_vars() -> &'static HashMap<String, String> {
    static VARS: OnceLock<HashMap<String, String>> = OnceLock::new();
    VARS.get_or_init(read_system_vars)
}

fn system_get(name: &str) -> Option<String> {
    system_vars().get(&name.to_uppercase()).cloned()
}

fn process_get(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// What the Service Control Manager and SYSTEM tasks see: only system variables. A per-user name stays literal.
pub fn expand_system(raw: &str) -> String {
    expand_with(raw, &system_get)
}

fn same_value(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// Text that Windows expands per user but that lives machine-wide: every name it uses must have the same value in the system block and in the
/// process environment, else `Err(name)` (the first that differs or is missing on one side). Then the expansion is the same for every user.
pub fn expand_agreed(raw: &str) -> Result<String, String> {
    agreed_with(raw, &system_get, &process_get)
}

fn agreed_with(raw: &str, sys: &dyn Fn(&str) -> Option<String>, proc: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let either = |n: &str| sys(n).or_else(|| proc(n));
    let pieces = scan(raw, &either);
    for p in &pieces {
        if let Piece::Var(n, _) = p {
            match (sys(n), proc(n)) {
                (Some(a), Some(b)) if same_value(&a, &b) => {}
                _ => return Err(n.clone()),
            }
        }
    }
    Ok(join(pieces))
}

/// The per-user names that have a trusted default under a profile, and that default.
fn user_default(name: &str, profile: &Path) -> Option<PathBuf> {
    let p = profile;
    match name.to_uppercase().as_str() {
        "USERPROFILE" => Some(p.to_path_buf()),
        "LOCALAPPDATA" => Some(p.join(r"AppData\Local")),
        "APPDATA" => Some(p.join(r"AppData\Roaming")),
        "TEMP" | "TMP" => Some(p.join(r"AppData\Local\Temp")),
        _ => None,
    }
}

/// Text a task of the current user runs: like `expand_agreed`, but a per-user name that differs is accepted when the process value is the trusted
/// default under `profile` (the profile folder that HKLM `ProfileList` names for the user's own SID). A redirected or spoofed value fails closed.
pub fn expand_for_me(raw: &str, profile: &Path) -> Result<String, String> {
    for_me_with(raw, profile, &system_get, &process_get)
}

fn for_me_with(raw: &str, profile: &Path, sys: &dyn Fn(&str) -> Option<String>, proc: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let either = |n: &str| sys(n).or_else(|| proc(n));
    let pieces = scan(raw, &either);
    let mut out = String::new();
    for p in pieces {
        match p {
            Piece::Lit(s) => out.push_str(&s),
            Piece::Var(n, _) => match (sys(&n), proc(&n)) {
                (Some(a), Some(b)) if same_value(&a, &b) => out.push_str(&b),
                (_, Some(b)) if user_default(&n, profile).is_some_and(|d| same_value(&b, &d.to_string_lossy())) => out.push_str(&b),
                _ => return Err(n),
            },
        }
    }
    Ok(out)
}

/// Why a machine-wide command may not be judged by the process environment, if it may not: the first name whose value depends on the user.
pub fn user_dependent(raw: &str) -> Option<String> {
    raw.contains('%').then(|| expand_agreed(raw).err()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |n| pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.to_string())
    }

    #[test]
    fn expand_with_follows_windows() {
        let g = table(&[("A", "x"), ("B", "y"), ("Empty", "")]);
        for (raw, want) in [
            ("plain", "plain"),
            ("%A%", "x"),
            ("%a%\\%B%", "x\\y"),
            ("%A%%B%", "xy"),
            ("%1", "%1"),
            ("\"%1\" %*", "\"%1\" %*"),
            ("%L", "%L"),
            ("50%", "50%"),
            ("%%", "%%"),
            ("%C%", "%C%"),
            ("%C%A%", "%Cx"),
            ("%A", "%A"),
            ("a%A%b%B%c", "axbyc"),
            ("%Empty%z", "z"),
            ("%A%B%", "xB%"),
        ] {
            assert_eq!(expand_with(raw, &g), want, "{raw}");
        }
        // not recursive: a value that holds a name is not expanded again
        let g = table(&[("A", "%B%"), ("B", "y")]);
        assert_eq!(expand_with("%A%", &g), "%B%");
    }

    #[test]
    fn expand_with_agrees_with_windows() {
        for raw in [
            "plain", "%SystemRoot%", r"%SystemRoot%\x %1", "%1", "%L", "%*", "50%", "%%", "%", "%nosuchname_xyz%", "%nosuchname_xyz%SystemRoot%", "%SystemRoot%SystemRoot%",
            "%SystemRoot%%windir%", "a%b", "%SystemRoot", "%SystemRoot%\\%nosuch%\\%windir%", "%%SystemRoot%%", "%SystemRoot%%", "100%%SystemRoot%", "%PATH%",
        ] {
            assert_eq!(expand_with(raw, &process_get), crate::registry::expand_env(raw), "{raw}");
        }
    }

    fn sys(n: &str) -> Option<String> {
        table(&[("SystemRoot", r"C:\Windows"), ("ProgramFiles", r"C:\Program Files"), ("TEMP", r"C:\Windows\TEMP"), ("ProgramData", r"C:\ProgramData")])(n)
    }

    #[test]
    fn system_expansion_leaves_user_names_literal() {
        assert_eq!(expand_with(r"%SystemRoot%\x;%LOCALAPPDATA%\y;%TEMP%", &sys), r"C:\Windows\x;%LOCALAPPDATA%\y;C:\Windows\TEMP");
    }

    #[test]
    fn agreed_table() {
        let proc = |n: &str| table(&[("SystemRoot", r"C:\Windows"), ("ProgramFiles", r"C:\Program Files\"), ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"), ("TEMP", r"C:\Users\me\AppData\Local\Temp")])(n);
        let run = |raw: &str| agreed_with(raw, &sys, &proc);
        assert_eq!(run(r"%SystemRoot%\a.exe"), Ok(r"C:\Windows\a.exe".into()));
        assert_eq!(run(r"%ProgramFiles%\a.exe"), Ok(r"C:\Program Files\a.exe".into()), "a trailing backslash is not a difference");
        assert_eq!(run(r"%LOCALAPPDATA%\a.exe"), Err("LOCALAPPDATA".into()), "defined for the user only");
        assert_eq!(run(r"%TEMP%\a.exe"), Err("TEMP".into()), "differs between the system and the user");
        assert_eq!(run(r#""%1" %SystemRoot%"#), Ok(r#""%1" C:\Windows"#.into()));
        assert_eq!(run("%1"), Ok("%1".into()), "only %1: nothing depends on the user");
        assert_eq!(run("%nosuch%"), Ok("%nosuch%".into()), "an undefined name stays");
        assert_eq!(run("50%"), Ok("50%".into()));
        assert_eq!(run("%%"), Ok("%%".into()));
        // a spoofed ProgramFiles in the process environment
        let spoof = |n: &str| if n.eq_ignore_ascii_case("ProgramFiles") { Some(r"C:\Users\me\evil".to_string()) } else { proc(n) };
        assert_eq!(agreed_with(r"%ProgramFiles%\a.exe", &sys, &spoof), Err("ProgramFiles".into()));
        // the first differing name is named
        assert_eq!(run(r"%SystemRoot%\%TEMP%\%LOCALAPPDATA%"), Err("TEMP".into()));
    }

    #[test]
    fn for_me_accepts_only_the_trusted_defaults() {
        let profile = Path::new(r"C:\Users\me");
        let mk = |local: &'static str, temp: &'static str, user: &'static str| {
            move |n: &str| match n.to_uppercase().as_str() {
                "SYSTEMROOT" => Some(r"C:\Windows".to_string()),
                "PROGRAMFILES" => Some(r"C:\Program Files".to_string()),
                "LOCALAPPDATA" => Some(local.to_string()),
                "TEMP" | "TMP" => Some(temp.to_string()),
                "USERPROFILE" => Some(user.to_string()),
                "APPDATA" => Some(r"C:\Users\me\AppData\Roaming".to_string()),
                "HOMEDRIVE" => Some("C:".to_string()),
                _ => None,
            }
        };
        let good = mk(r"C:\Users\me\AppData\Local", r"C:\Users\me\AppData\Local\Temp", r"C:\Users\me");
        let run = |raw: &str, p: &dyn Fn(&str) -> Option<String>| for_me_with(raw, profile, &sys, p);
        assert_eq!(run(r"%LOCALAPPDATA%\a;%APPDATA%\b;%USERPROFILE%\c;%TEMP%\d;%TMP%\e", &good).unwrap(), r"C:\Users\me\AppData\Local\a;C:\Users\me\AppData\Roaming\b;C:\Users\me\c;C:\Users\me\AppData\Local\Temp\d;C:\Users\me\AppData\Local\Temp\e");
        assert_eq!(run(r"%SystemRoot%\x", &good).unwrap(), r"C:\Windows\x");
        // a redirected or spoofed per-user value fails closed
        let redirected = mk(r"D:\Redirected\Local", r"C:\Users\me\AppData\Local\Temp", r"C:\Users\me");
        assert_eq!(run(r"%LOCALAPPDATA%\a", &redirected), Err("LOCALAPPDATA".into()));
        let temp = mk(r"C:\Users\me\AppData\Local", r"C:\evil", r"C:\Users\me");
        assert_eq!(run(r"%TEMP%\a", &temp), Err("TEMP".into()));
        // another per-user name that has no trusted default
        assert_eq!(run(r"%HOMEDRIVE%\a", &good), Err("HOMEDRIVE".into()));
        // a spoofed machine name
        let spoof = |n: &str| if n.eq_ignore_ascii_case("ProgramFiles") { Some(r"C:\evil".to_string()) } else { good(n) };
        assert_eq!(run(r"%ProgramFiles%\a", &spoof), Err("ProgramFiles".into()));
    }

    /// Measured assumption (docs/handlers.md): the system block has the Windows and Program Files folders and no per-user name.
    #[test]
    fn system_block_has_machine_names_only() {
        let sr = std::env::var("SystemRoot").unwrap();
        assert_eq!(expand_system(r"%SystemRoot%\x"), format!(r"{sr}\x"));
        assert_eq!(expand_system("%LOCALAPPDATA%"), "%LOCALAPPDATA%");
        assert_eq!(expand_system("%USERPROFILE%"), "%USERPROFILE%");
    }
}
