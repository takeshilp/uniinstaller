//! The safety rules of component changes (docs/windows-components.md, "Rules"): a pure table, tested row by row and recomputed in the helper for
//! every request. Principle: offer what Windows' own "Turn Windows features on or off" offers; block only what a measurement or a documented source
//! shows breaks Windows. A `Block` is never overridable, a `Warn` with `risk` needs the request's `risk_ok`.
use super::{State, UpdateKind};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Block,
    Warn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub level: Level,
    /// A warning that needs the user's explicit tick (`risk_ok`).
    pub risk: bool,
}

const fn block(code: &'static str) -> Finding {
    Finding { code, level: Level::Block, risk: false }
}
const fn warn(code: &'static str, risk: bool) -> Finding {
    Finding { code, level: Level::Warn, risk }
}

pub const FEAT_ESSENTIAL: &str = "FEAT_ESSENTIAL";
pub const FEAT_WARN_OFF: &str = "FEAT_WARN_OFF";
pub const FEAT_INSECURE: &str = "FEAT_INSECURE";
pub const FEAT_HYPERVISOR: &str = "FEAT_HYPERVISOR";
pub const UPD_SSU: &str = "UPD_SSU";
pub const UPD_PERMANENT: &str = "UPD_PERMANENT";
pub const UPD_PENDING: &str = "UPD_PENDING";
pub const UPD_SECURITY: &str = "UPD_SECURITY";
pub const UPD_REOFFER: &str = "UPD_REOFFER";
pub const UPD_ENABLEMENT: &str = "UPD_ENABLEMENT";
pub const UPD_DOTNET: &str = "UPD_DOTNET";
pub const RISK_REQUIRED: &str = "RISK_REQUIRED";

/// Features whose removal breaks Windows itself. Empty until a measurement or a documented source names one (docs/windows-components.md): `NetFx4-AdvSrvs`
/// is ASP.NET and WCF, not the .NET 4 core, so it is a warning.
// shortcut: no feature is blocked; Windows' own dialog offers them all; upgrade: add a name only with evidence written in the doc.
const ESSENTIAL: &[&str] = &[];

/// Turning these off removes something people use without knowing the feature's name.
const WARN_OFF: &[&str] = &[
    "NetFx4-AdvSrvs",
    "SearchEngine-Client-Package",
    "Printing-Foundation-Features",
    "Printing-PrintToPDFServices-Features",
    "MSRDC-Infrastructure",
    "MediaPlayback",
    "WCF-Services45",
    "Microsoft-Hyper-V-All",
    "Microsoft-Windows-Subsystem-Linux",
    "VirtualMachinePlatform",
    "Containers-DisposableClientVM",
];

/// Turning these on opens a listening service or an old insecure protocol.
const INSECURE_EXACT: &[&str] = &["Printing-Foundation-LPDPrintService", "TFTP", "SimpleTCP", "TelnetClient"];
const INSECURE_PREFIX: &[&str] = &["IIS-", "MSMQ-", "SMB1Protocol", "MicrosoftWindowsPowerShellV2"];
const HYPERVISOR_PREFIX: &[&str] = &["Microsoft-Hyper-V", "HypervisorPlatform", "VirtualMachinePlatform"];

fn has_prefix(name: &str, list: &[&str]) -> bool {
    let n = name.to_ascii_lowercase();
    list.iter().any(|p| n.starts_with(&p.to_ascii_lowercase()))
}
fn is_one_of(name: &str, list: &[&str]) -> bool {
    list.iter().any(|p| p.eq_ignore_ascii_case(name))
}

/// The findings for turning a feature `on` or off.
pub fn feature_findings(name: &str, on: bool) -> Vec<Finding> {
    let mut v = vec![];
    if !on && is_one_of(name, ESSENTIAL) {
        v.push(block(FEAT_ESSENTIAL));
    }
    if !on && is_one_of(name, WARN_OFF) {
        v.push(warn(FEAT_WARN_OFF, false));
    }
    if on && (is_one_of(name, INSECURE_EXACT) || has_prefix(name, INSECURE_PREFIX)) {
        v.push(warn(FEAT_INSECURE, true));
    }
    if on && has_prefix(name, HYPERVISOR_PREFIX) {
        v.push(warn(FEAT_HYPERVISOR, false));
    }
    v
}

/// What is known about an update package at the moment of a request (the helper reads every field itself).
#[derive(Debug, Clone)]
pub struct UpdateFacts {
    pub name: String,
    pub kind: UpdateKind,
    pub state: State,
    /// The package's own `.mum` says `selfUpdate="true"`.
    pub self_update: bool,
    /// The package's own `.mum` says `permanence="permanent"`.
    pub permanent: bool,
    /// A journal record where DISM refused the removal of this package.
    pub refused_before: bool,
    /// Any listed item is waiting for a restart.
    pub any_pending: bool,
}

/// The findings for removing an update.
pub fn update_findings(f: &UpdateFacts) -> Vec<Finding> {
    let mut v = vec![];
    if f.kind == UpdateKind::ServicingStack || f.self_update || f.name.to_ascii_lowercase().starts_with("package_for_servicingstack") {
        v.push(block(UPD_SSU));
    }
    if f.permanent || f.refused_before {
        v.push(block(UPD_PERMANENT));
    }
    if f.any_pending || f.state.pending() {
        v.push(block(UPD_PENDING));
    }
    if matches!(f.kind, UpdateKind::Security | UpdateKind::Rollup) {
        v.push(warn(UPD_SECURITY, true));
    }
    if f.kind == UpdateKind::Enablement {
        v.push(warn(UPD_ENABLEMENT, false));
    }
    if f.kind == UpdateKind::DotNet {
        v.push(warn(UPD_DOTNET, false));
    }
    v.push(warn(UPD_REOFFER, false));
    v
}

/// The first block, else `RISK_REQUIRED` when a warning needs the tick and `risk_ok` is false, else fine.
pub fn check(findings: &[Finding], risk_ok: bool) -> Result<(), &'static str> {
    if let Some(b) = findings.iter().find(|f| f.level == Level::Block) {
        return Err(b.code);
    }
    if !risk_ok && findings.iter().any(|f| f.risk) {
        return Err(RISK_REQUIRED);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(name: &str, kind: UpdateKind) -> UpdateFacts {
        UpdateFacts { name: name.into(), kind, state: State::Installed, self_update: false, permanent: false, refused_before: false, any_pending: false }
    }
    fn codes(v: &[Finding]) -> Vec<&'static str> {
        v.iter().map(|f| f.code).collect()
    }

    #[test]
    fn feature_rows() {
        assert!(feature_findings("TelnetClient", false).is_empty());
        assert_eq!(codes(&feature_findings("telnetclient", true)), [FEAT_INSECURE]);
        assert_eq!(codes(&feature_findings("SMB1Protocol-Client", true)), [FEAT_INSECURE]);
        assert_eq!(codes(&feature_findings("IIS-WebServerRole", true)), [FEAT_INSECURE]);
        assert!(feature_findings("IIS-WebServerRole", false).is_empty());
        assert_eq!(codes(&feature_findings("NetFx4-AdvSrvs", false)), [FEAT_WARN_OFF]);
        assert!(feature_findings("NetFx4-AdvSrvs", true).is_empty());
        assert_eq!(codes(&feature_findings("Microsoft-Hyper-V-All", true)), [FEAT_HYPERVISOR]);
        assert_eq!(codes(&feature_findings("Microsoft-Hyper-V-All", false)), [FEAT_WARN_OFF]);
        assert_eq!(codes(&feature_findings("VirtualMachinePlatform", true)), [FEAT_HYPERVISOR]);
        assert!(feature_findings("Printing-Foundation-Features", true).is_empty());
        assert!(check(&feature_findings("TelnetClient", true), false) == Err(RISK_REQUIRED));
        assert!(check(&feature_findings("TelnetClient", true), true).is_ok());
        assert!(check(&feature_findings("NetFx4-AdvSrvs", false), false).is_ok());
    }

    #[test]
    fn update_rows() {
        let ssu = facts("Package_for_ServicingStack_10248~x", UpdateKind::ServicingStack);
        assert_eq!(check(&update_findings(&ssu), true), Err(UPD_SSU));
        let mut self_up = facts("Package_for_KB1~x", UpdateKind::Other);
        self_up.self_update = true;
        assert_eq!(check(&update_findings(&self_up), true), Err(UPD_SSU));
        let mut perm = facts("Package_for_KB1~x", UpdateKind::Other);
        perm.permanent = true;
        assert_eq!(check(&update_findings(&perm), true), Err(UPD_PERMANENT));
        perm.permanent = false;
        perm.refused_before = true;
        assert_eq!(check(&update_findings(&perm), true), Err(UPD_PERMANENT));
        let mut pend = facts("Package_for_KB1~x", UpdateKind::Other);
        pend.any_pending = true;
        assert_eq!(check(&update_findings(&pend), true), Err(UPD_PENDING));
        let mut own_pend = facts("Package_for_KB1~x", UpdateKind::Other);
        own_pend.state = State::UninstallPending;
        assert_eq!(check(&update_findings(&own_pend), true), Err(UPD_PENDING));
        let lcu = facts("Package_for_RollupFix~x", UpdateKind::Rollup);
        assert_eq!(check(&update_findings(&lcu), false), Err(RISK_REQUIRED));
        assert!(check(&update_findings(&lcu), true).is_ok());
        let sec = facts("Package_for_KB2~x", UpdateKind::Security);
        assert_eq!(check(&update_findings(&sec), false), Err(RISK_REQUIRED));
        let dn = facts("Package_for_DotNetRollup~x", UpdateKind::DotNet);
        assert!(check(&update_findings(&dn), false).is_ok());
        assert!(codes(&update_findings(&dn)).contains(&UPD_DOTNET));
        assert!(codes(&update_findings(&facts("Package_for_KB3~x", UpdateKind::Enablement))).contains(&UPD_ENABLEMENT));
        assert!(codes(&update_findings(&facts("Package_for_KB3~x", UpdateKind::Other))).contains(&UPD_REOFFER));
    }
}
