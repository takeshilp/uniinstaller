//! Build the browser manager's read-only associations from registry facts. Profile files
//! can add annotations, never permissions, registry targets or removal evidence.
use super::*;
use std::collections::BTreeSet;

// shortcut: show up to eight distinct examples per source. Keep all matches for ambiguity
// and policy checks. Add a dedicated detailed view if larger real profiles need one.
const SHOWN: usize = 8;

pub(super) fn owners(env: &Env, apps: Vec<InstalledApp>) -> Vec<(PathBuf, AppRef)> {
    apps.into_iter()
        .filter(|a| a.package.is_none())
        .filter_map(|a| {
            let dir = crate::scan::own_folder_raw(env, &a)?;
            if crate::startup::drive_fixed(&dir) != Some(true)
                || crate::scan::dir_problem(env, &dir, &Default::default()).is_some()
            {
                return None;
            }
            Some((
                dir,
                AppRef {
                    id: a.id,
                    name: show(&a.display_name),
                },
            ))
        })
        .collect()
}

pub(super) fn possible(owners: &[(PathBuf, AppRef)], probe: Option<&Path>) -> Vec<AppRef> {
    let Some(p) =
        probe.filter(|p| crate::startup::drive_fixed(p) == Some(true) && paths::is_canonical(p))
    else {
        return vec![];
    };
    owners
        .iter()
        .filter(|(dir, _)| same_or_inside(p, dir))
        .map(|(_, owner)| owner.clone())
        .take(SHOWN + 1)
        .collect()
}

fn add(values: &mut Vec<String>, text: String, limited: &mut bool) {
    if !values.contains(&text) {
        if values.len() < SHOWN {
            values.push(text);
        } else {
            *limited = true;
        }
    }
}

fn summarise(found: &[Found], ids: &[usize]) -> ExtensionSources {
    let mut links = ExtensionSources::default();
    let mut owners = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for index in ids {
        let f = &found[*index];
        let e = &f.entry;
        match e.kind.as_str() {
            "host" => add(
                &mut links.hosts,
                format!("{} · {}", e.name, e.place),
                &mut links.limited,
            ),
            "force" => add(
                &mut links.policies,
                format!("{} · {}", e.place, e.name),
                &mut links.limited,
            ),
            _ => {
                targets.insert(f.probe.as_deref().map(paths::norm));
                add(
                    &mut links.registrations,
                    e.place.clone(),
                    &mut links.limited,
                );
            }
        }
        for owner in &f.owners {
            if owners.insert(&owner.id) {
                add(&mut links.owners, owner.name.clone(), &mut links.limited);
            }
        }
    }
    links.ambiguous = owners.len() > 1 || targets.len() > 1;
    links
}

fn protect(f: &mut Found, code: BlockCode, why: &str) {
    f.entry.deletable = false;
    if !f.entry.blocks.iter().any(|b| b.code == code) {
        f.entry.blocks.push(block(code, why));
    }
}

pub(super) fn attach(
    found: &mut [Found],
    browsers: &mut [BrowserInfo],
    management: Managed,
    unread: bool,
) {
    // Firefox install policies name a path. Join only to a registration of that exact path.
    // Never open the path or derive an id from a policy URL, filename or archive contents.
    let mut firefox = BTreeMap::<String, Vec<String>>::new();
    for f in found.iter().filter(|f| f.entry.kind == "moz") {
        if let Some(p) = &f.probe {
            firefox
                .entry(paths::norm(p))
                .or_default()
                .push(f.entry.name.clone());
        }
    }
    let mut index: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, f) in found.iter_mut().enumerate() {
        if f.entry.kind == "force"
            && let Some(p) = &f.probe
        {
            f.ids = firefox.get(&paths::norm(p)).cloned().unwrap_or_default();
        }
        if unread {
            protect(
                f,
                BlockCode::Unverifiable,
                "incomplete browser registry inventory",
            );
        }
        if f.owners.len() > 1 {
            protect(
                f,
                BlockCode::SharedWithOtherApp,
                "more than one installed owner",
            );
        }
        match management {
            Managed::Yes(_) => protect(
                f,
                BlockCode::ProtectedRegistry,
                "managed by an organisation",
            ),
            Managed::Unverifiable(_) => protect(
                f,
                BlockCode::Unverifiable,
                "management could not be verified",
            ),
            Managed::No => {}
        }
        for browser in &f.entry.readers {
            for id in &f.ids {
                index
                    .entry((browser.clone(), id.clone()))
                    .or_default()
                    .push(i);
            }
        }
    }

    // Do this even in the helper, where there are no profiles. Facts from a profile
    // are never used to authorise an operation on a different user's or machine key.
    let mut reports = BTreeMap::new();
    for (key, rows) in index {
        let mut sources = summarise(found, &rows);
        sources.managed = matches!(management, Managed::Yes(_));
        sources.limited |= matches!(management, Managed::Unverifiable(_));
        for i in rows {
            if sources.ambiguous {
                protect(
                    &mut found[i],
                    BlockCode::SharedWithOtherApp,
                    "conflicting extension registrations or owners",
                );
            }
            if !sources.policies.is_empty() {
                protect(
                    &mut found[i],
                    BlockCode::BrowserPolicy,
                    "linked to a browser installation policy",
                );
            }
        }
        if !browsers.is_empty() {
            reports.insert(key, sources);
        }
    }
    for b in browsers {
        for p in &mut b.profiles {
            for x in &mut p.extensions {
                let key = (b.key.clone(), x.id.clone());
                let mut sources = if x.sources.ambiguous && !b.chromium {
                    ExtensionSources::default()
                } else {
                    reports.get(&key).cloned().unwrap_or_default()
                };
                sources.xpi = x.sources.xpi.take();
                sources.ambiguous |= x.sources.ambiguous
                    || sources
                        .xpi
                        .as_ref()
                        .is_some_and(|x| x.state == XpiState::Mismatch);
                sources.managed |= x.kind == "policy" || matches!(management, Managed::Yes(_));
                sources.limited |= unread || matches!(management, Managed::Unverifiable(_));
                x.sources = sources;
            }
        }
    }
}
