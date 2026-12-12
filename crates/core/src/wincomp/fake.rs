//! The sandbox backend (docs/windows-components.md, "Fake"): the state of "Windows" in `<sandbox root>\wincomp.json`, the mode in
//! `<sandbox root>\wincomp-mode`. Seeded by `sandbox::seed_components`. Never touches Windows; tests and agents use only this.
use super::{ComponentKind, ComponentList, Details, Feature, Restart, Source, State, Update, kb_of};
use crate::env::Env;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What the `.mum` of a package says (read only for the one package a change targets).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mum {
    #[serde(default)]
    pub self_update: bool,
    #[serde(default)]
    pub permanent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeState {
    /// The fake boot counter: a `reboot` mode advances it and settles what waits for a restart.
    #[serde(default)]
    pub boot: u64,
    pub features: Vec<Feature>,
    pub updates: Vec<Update>,
    /// Feature name to the features that depend on it (they follow it when it is turned off).
    #[serde(default)]
    pub dependents: BTreeMap<String, Vec<String>>,
    /// Package identity to its `.mum` facts.
    #[serde(default)]
    pub mum: BTreeMap<String, Mum>,
}

pub fn root(env: &Env) -> Result<PathBuf> {
    if !env.sandbox {
        return Err(Error("the fake components backend runs in a sandbox only".into()));
    }
    env.data_dir.parent().map(PathBuf::from).ok_or_else(|| Error("the sandbox data folder has no parent".into()))
}

pub fn state_file(env: &Env) -> Result<PathBuf> {
    Ok(root(env)?.join("wincomp.json"))
}

/// The mode word: empty (normal) or one of `restart`, `refuse:<hex>`, `nosource`, `pending`, `cbsbusy`, `hang`, `crash-after-intent`, `reverted`, `reboot`.
pub fn mode(env: &Env) -> String {
    root(env).ok().and_then(|r| std::fs::read_to_string(r.join("wincomp-mode")).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

pub fn load(env: &Env) -> Result<FakeState> {
    let p = state_file(env)?;
    let b = std::fs::read(&p).map_err(|e| Error(format!("the components fake is not seeded ({}): {e}", p.display())))?;
    Ok(serde_json::from_slice(&b)?)
}

pub fn save(env: &Env, s: &FakeState) -> Result<()> {
    let p = state_file(env)?;
    let tmp = p.with_extension("json.new");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

/// The fake's list. An unseeded fake is an empty list with the reason in `errors`.
pub fn list(env: &Env) -> ComponentList {
    match load(env) {
        Ok(s) => ComponentList::new(Source::Fake, s.features, s.updates, vec![]),
        Err(e) => ComponentList::new(Source::Fake, vec![], vec![], vec![e.0]),
    }
}

/// A state with every kind of row, for `sandbox::seed_components` and the tests.
pub fn sample() -> FakeState {
    let f = |name: &str, caption: &str, state| Feature { name: name.into(), caption: caption.into(), state };
    let u = |package: &str, kb: &str, title: &str, kind, state, at| Update { package: package.into(), kb: Some(kb.into()), title: title.into(), kind, state, installed_ms: Some(at) };
    use super::UpdateKind::*;
    let features = vec![
        f("TelnetClient", "Клиент Telnet", State::Staged),
        f("SMB1Protocol", "Поддержка общего доступа к файлам SMB 1.0/CIFS", State::Staged),
        f("Printing-Foundation-Features", "Службы печати и документов", State::Installed),
        f("Printing-Foundation-InternetPrinting-Client", "Клиент интернет-печати", State::Installed),
        f("Printing-PrintToPDFServices-Features", "Microsoft Печать в PDF", State::Installed),
        f("NetFx4-AdvSrvs", "Дополнительные службы .NET Framework 4.8", State::Installed),
        f("MediaPlayback", "Компоненты работы с мультимедиа", State::Installed),
        f("Microsoft-Hyper-V-All", "Hyper-V", State::Staged),
        f("Legacy-NoFiles", "Компонент без файлов", State::Removed),
    ];
    let updates = vec![
        u("Package_for_RollupFix~31bf3856ad364e35~amd64~~26100.10075.1.25", "KB5132057", "2026-11 Накопительное обновление для Windows 11 (KB5132057)", Rollup, State::Installed, 1_795_000_000_000),
        u("Package_for_ServicingStack_10248~31bf3856ad364e35~amd64~~26100.10248.1.1", "KB5133001", "Обновление стека обслуживания (KB5133001)", ServicingStack, State::Installed, 1_795_000_000_000),
        u("Package_for_DotNetRollup~31bf3856ad364e35~amd64~~10.0.9200.1", "KB5131009", "2026-11 Накопительное обновление .NET Framework (KB5131009)", DotNet, State::Installed, 1_794_000_000_000),
        u("Package_for_KB5130001~31bf3856ad364e35~amd64~~26100.1.1.0", "KB5130001", "Обновление безопасности (KB5130001)", Security, State::Installed, 1_793_000_000_000),
        u("Package_for_KB5121794~31bf3856ad364e35~amd64~~26100.1.1.0", "KB5121794", "Пакет включения функций (KB5121794)", Enablement, State::Installed, 1_790_000_000_000),
        u("Package_for_KB5120002~31bf3856ad364e35~amd64~~26100.1.1.0", "KB5120002", "Обновление (KB5120002)", Other, State::Installed, 1_789_000_000_000),
        u("Package_for_KB5120003~31bf3856ad364e35~amd64~~26100.1.1.0", "KB5120003", "Постоянное обновление (KB5120003)", Other, State::Installed, 1_788_000_000_000),
    ];
    let dependents = BTreeMap::from([("Printing-Foundation-Features".to_string(), vec!["Printing-Foundation-InternetPrinting-Client".to_string()])]);
    let mum = BTreeMap::from([
        ("Package_for_ServicingStack_10248~31bf3856ad364e35~amd64~~26100.10248.1.1".to_string(), Mum { self_update: true, permanent: true }),
        ("Package_for_KB5120003~31bf3856ad364e35~amd64~~26100.1.1.0".to_string(), Mum { self_update: false, permanent: true }),
    ]);
    FakeState { boot: 1, features, updates, dependents, mum }
}

/// The facts of one fake row; the name is matched without regard to case and the live spelling is returned.
pub fn details(env: &Env, kind: ComponentKind, name: &str) -> Result<Details> {
    let s = load(env)?;
    let mode = mode(env);
    let restart = if mode == "restart" { Restart::Required } else { Restart::Possible };
    match kind {
        ComponentKind::Feature => {
            let f = s.features.iter().find(|f| f.name.eq_ignore_ascii_case(name)).ok_or_else(|| Error("no such feature".into()))?;
            let parents = s.dependents.iter().filter(|(_, kids)| kids.iter().any(|k| k == &f.name)).map(|(p, _)| p.clone()).collect();
            Ok(Details { kind, name: f.name.clone(), state: f.state, release: String::new(), display: f.caption.clone(), description: String::new(), restart, support: String::new(), kb: None, parents })
        }
        ComponentKind::Update => {
            let u = s.updates.iter().find(|u| u.package.eq_ignore_ascii_case(name)).ok_or_else(|| Error("no such update".into()))?;
            Ok(Details { kind, name: u.package.clone(), state: u.state, release: String::new(), display: u.title.clone(), description: String::new(), restart, support: String::new(), kb: u.kb.clone().or_else(|| kb_of(&u.package)), parents: vec![] })
        }
    }
}
