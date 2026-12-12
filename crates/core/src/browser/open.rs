//! Opening an extension's page in its browser (docs/browser-extensions.md). Removing a user's own extension is the browser's job: Uniinstaller opens the
//! page (`chrome://extensions/?id=<id>`, `about:addons` for Firefox) in the right profile and the user presses the browser's own button. It never edits a
//! profile file and never starts a browser from a test or a debug build.
use super::*;
use crate::{Error, Result};
use list::exe_of;

// shortcut: Firefox opens `about:addons` only, with no profile and no extension chosen (its command line has no switch for an add-on's page); upgrade: none.

/// What to start: a program and its arguments, one per element (the standard library quotes them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageLaunch {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

/// The launch for one extension of one profile. Every part is checked against the live list: the browser and the profile must be listed, the id must be
/// an extension id, the program must exist. A profile folder name never starts with `-`, so it cannot become a switch; the page address follows `--`.
pub fn page_launch(env: &Env, browser: &str, profile: &str, ext_id: &str) -> Result<PageLaunch> {
    let info = list::browsers(env, false).into_iter().find(|b| b.key == browser).ok_or_else(|| Error(format!("{BROWSER_REFUSED}:browser")))?;
    let exe = exe_of(env, browser).filter(|e| crate::paths::look(e) == crate::paths::Look::File).ok_or_else(|| Error(format!("{BROWSER_REFUSED}:exe")))?;
    if !info.chromium {
        return Ok(PageLaunch { exe, args: vec!["about:addons".into()] });
    }
    if !valid_chromium_id(ext_id) || !valid_profile_dir(profile) || !info.profiles.iter().any(|p| p.dir == profile) {
        return Err(Error(format!("{BROWSER_REFUSED}:profile")));
    }
    let scheme = BROWSERS.iter().find(|d| d.key == browser).map_or("chrome://", |d| d.scheme);
    Ok(PageLaunch { exe, args: vec![format!("--profile-directory={profile}"), "--".into(), format!("{scheme}extensions/?id={ext_id}")] })
}

/// Starts the browser. An elevated process refuses (`BROWSER_ELEVATED`: the browser would start with administrator rights). In a sandbox the launch is
/// written to `launched.txt` instead; a debug build outside a sandbox refuses, so no test or development run ever starts a real browser.
pub fn launch(env: &Env, l: &PageLaunch) -> Result<()> {
    if crate::elevation::is_elevated() {
        return Err(Error(BROWSER_ELEVATED.into()));
    }
    if let Some(file) = &env.browsers.launched {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
        writeln!(f, "{}\t{}", l.exe.display(), l.args.join("\t"))?;
        return Ok(());
    }
    if cfg!(debug_assertions) {
        return Err(Error(format!("{BROWSER_REFUSED}:debug")));
    }
    std::process::Command::new(&l.exe).args(&l.args).spawn().map_err(|e| Error(format!("the browser did not start: {e}")))?;
    Ok(())
}
