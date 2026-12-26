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

/// Only one current, unmanaged extension in that exact browser and profile. Recheck the read-only rules here in case
/// the registry changed while the page was open. No name or path from a profile can choose the program to start.
pub fn page_launch(env: &Env, browser: &str, profile: &str, ext_id: &str) -> Result<PageLaunch> {
    if !env.sandbox && crate::elevation::is_elevated() {
        return Err(Error(BROWSER_ELEVATED.into()));
    }
    let view = list::list_with(env, false);
    let mut browsers = view.browsers.iter().filter(|b| b.key == browser);
    let info = browsers.next().filter(|_| browsers.next().is_none()).ok_or_else(|| Error(format!("{BROWSER_REFUSED}:browser")))?;
    let mut matches = info.profiles.iter().filter(|p| p.dir == profile).flat_map(|p| &p.extensions).filter(|x| x.id == ext_id);
    let Some(x) = matches.next() else { return Err(Error(format!("{BROWSER_REFUSED}:profile"))) };
    if matches.next().is_some() || x.kind == "policy" || x.sources.ambiguous || x.sources.managed || !x.sources.policies.is_empty() || x.sources.limited {
        return Err(Error(format!("{BROWSER_REFUSED}:report")));
    }
    let exe = exe_of(env, browser).filter(|e| crate::paths::look(e) == crate::paths::Look::File).ok_or_else(|| Error(format!("{BROWSER_REFUSED}:exe")))?;
    if !info.chromium {
        return Ok(PageLaunch { exe, args: vec!["about:addons".into()] });
    }
    if !valid_chromium_id(ext_id) || !valid_profile_dir(profile) {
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
