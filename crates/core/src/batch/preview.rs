//! Evidence for the confirmation row. No process, history or registry reads in this projection.
use crate::manager::{MANAGER_NEEDS_ADMIN, RunCtx};
use crate::model::{AppDetails, InstallerKind, ManagerKind, QuietFrom};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    Uninstaller,
    Msi,
    Inno,
    Nsis,
    Burn,
    InstallShield,
    Store,
    Steam,
    Chocolatey,
    Scoop,
    Winget,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Quiet {
    Available,
    Manager,
    NotOffered,
    NotApplicable,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rights {
    CurrentUser,
    Elevated,
    MayPrompt,
    NeedsAdmin,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Interaction {
    Installer,
    Launcher,
    System,
    Manager,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Restart {
    Possible,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub method: Method,
    pub quiet: Quiet,
    pub rights: Rights,
    pub interaction: Interaction,
    pub restart: Restart,
    /// False means no shared-component hint, never a proof that the program is private.
    pub shared_hint: Option<bool>,
    pub package_warning: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager_refused: Option<String>,
}

pub(super) fn describe(d: &AppDetails, via_manager: bool, ctx: RunCtx) -> Preview {
    let mut p = Preview {
        shared_hint: Some(d.app.shared_component),
        package_warning: d.pkg_non_removable,
        manager_refused: d.manager_refused.clone(),
        ..Preview::default()
    };
    let Some(l) = &d.launch else { return p };
    let package = l.package_full_name.is_some();
    let manager = l.manager.as_ref().filter(|_| via_manager);
    p.method = if let Some(run) = manager {
        match run.kind {
            ManagerKind::Chocolatey => Method::Chocolatey,
            ManagerKind::Scoop => Method::Scoop,
            ManagerKind::Winget => Method::Winget,
            ManagerKind::Unknown => Method::Unknown,
        }
    } else if package {
        Method::Store
    } else if l.launcher.is_some() {
        Method::Steam
    } else if l.msi_product.is_some() {
        Method::Msi
    } else {
        match l.kind {
            Some(InstallerKind::Msi) => Method::Msi,
            Some(InstallerKind::Nsis) => Method::Nsis,
            Some(InstallerKind::Inno) => Method::Inno,
            Some(InstallerKind::InstallShield) => Method::InstallShield,
            Some(InstallerKind::Burn) => Method::Burn,
            _ => Method::Uninstaller,
        }
    };
    (p.quiet, p.interaction) = if manager.is_some() {
        (Quiet::Manager, Interaction::Manager)
    } else if package {
        (Quiet::NotApplicable, Interaction::System)
    } else if l.launcher.is_some() {
        (Quiet::NotApplicable, Interaction::Launcher)
    } else {
        (
            if l.quiet.is_some() {
                Quiet::Available
            } else {
                Quiet::NotOffered
            },
            Interaction::Installer,
        )
    };
    // These are the rights of the native route. A helper can record an operation in a protected
    // store, but it does not run a desktop uninstaller or manager in the user's place.
    p.rights = if via_manager && d.manager_refused.as_deref() == Some(MANAGER_NEEDS_ADMIN) {
        Rights::NeedsAdmin
    } else if package {
        Rights::CurrentUser
    } else if ctx.elevated && !ctx.sandbox {
        Rights::Elevated
    } else if manager.is_some() && d.manager_refused.is_none() {
        Rights::CurrentUser
    } else if !d.app.per_user {
        Rights::MayPrompt
    } else {
        Rights::Unknown
    };
    if matches!(p.method, Method::Chocolatey | Method::Msi | Method::Nsis)
        || (!via_manager
            && l.quiet
                .as_ref()
                .is_some_and(|q| q.from == QuietFrom::Registered))
    {
        p.restart = Restart::Possible;
    }
    p
}
