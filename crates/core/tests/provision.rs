#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! The read side of the provisioned list (docs/provisioned.md): what Windows installs for every new user, as the sandbox's stand-in lists it. Nothing here
//! reaches a real package manager: `Env.provisioned` is a registry key below the test key.
mod common;
use common::Fixture;
use uni_core::model::*;
use uni_core::msix::provisioned;
use uni_core::sandbox::{self, PROV_GONE_FAMILY, PROV_TOOLS_FAMILY, PROV_TOOLS_MAIN, STORE_NOTES_FAMILY, STORE_NOTES_FULL};
use uni_core::{inventory, msix, ops, registry};
use winreg::enums::*;

fn seeded() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_provisioned(&f.env).unwrap();
    f
}

fn tools_id() -> String {
    msix::app_id(PROV_TOOLS_FAMILY)
}

fn info(f: &Fixture, full: &str) -> ProvisionedInfo {
    let family = msix::family_of(full).unwrap();
    let apps = inventory::list_apps(&f.env, true).unwrap();
    apps.into_iter().find(|a| a.package.as_ref().is_some_and(|p| p.family_name == family)).and_then(|a| a.package?.provisioned).unwrap_or_else(|| panic!("{full} is not provisioned"))
}

#[test]
fn provisioned_only_is_a_hidden_row() {
    let f = seeded();
    let shown = inventory::list_apps(&f.env, false).unwrap();
    assert!(!shown.iter().any(|a| a.id == tools_id()), "hidden unless asked for");
    let all = inventory::list_apps(&f.env, true).unwrap();
    let a = all.iter().find(|a| a.id == tools_id()).expect("listed with the hidden ones");
    assert_eq!(a.hidden, Some(HiddenReason::ProvisionedOnly));
    // the `ms-resource` name cannot be resolved in a sandbox: the package name stands in
    assert_eq!(a.display_name, "Sandbox.ProvTools");
    let p = a.package.as_ref().unwrap();
    assert_eq!(p.signature, PackageSignature::Unknown);
    assert_eq!(p.full_name, PROV_TOOLS_MAIN, "the main package of the bundle, picked by the OS architecture");
    assert_eq!(p.installed_path.as_deref(), Some(sandbox::package_dir(&f.env, PROV_TOOLS_MAIN).as_path()));
    assert_eq!(p.provisioned.as_ref().unwrap().full_name, sandbox::PROV_TOOLS_BUNDLE, "the entry is the bundle");
    assert!(msix::logo_png(a).is_some(), "the logo of the main package is readable");
    assert_eq!(a.publisher.as_deref(), Some("Sandbox Store Vendor"));
    // find_app falls back to the provisioned read
    let found = inventory::find_app(&f.env, &tools_id()).unwrap();
    assert_eq!(found.hidden, Some(HiddenReason::ProvisionedOnly));
}

#[test]
fn installed_and_provisioned_carries_the_entry() {
    let f = seeded();
    let all = inventory::list_apps(&f.env, true).unwrap();
    let a = all.iter().find(|a| a.id == msix::app_id(STORE_NOTES_FAMILY)).unwrap();
    assert_eq!(a.hidden, None, "an installed package stays a normal row");
    let p = a.package.as_ref().unwrap().provisioned.as_ref().unwrap();
    assert_eq!(p.full_name, STORE_NOTES_FULL);
    assert_eq!(p.block, None);
    // the card's own read carries it too
    let one = inventory::find_app(&f.env, &msix::app_id(STORE_NOTES_FAMILY)).unwrap();
    assert!(one.package.unwrap().provisioned.is_some());
}

#[test]
fn nothing_changes_without_the_seed() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    let all = inventory::list_apps(&f.env, true).unwrap();
    assert!(all.iter().all(|a| a.package.as_ref().is_none_or(|p| p.provisioned.is_none())) && all.iter().all(|a| a.hidden != Some(HiddenReason::ProvisionedOnly)));
    let r = provisioned::read(&f.env).unwrap();
    assert!(r.entries.is_empty() && r.dropped == 0);
}

#[test]
fn hostile_entries_are_dropped_and_counted() {
    let f = seeded();
    let r = provisioned::read(&f.env).unwrap();
    // a name that is no package, a path with `..`, a manifest of another package's folder
    assert_eq!(r.dropped, 3, "{:?}", r.entries.iter().map(|e| &e.full_name).collect::<Vec<_>>());
    assert!(!r.entries.iter().any(|e| e.full_name.contains("Dots") || e.full_name.contains("Other")));
    let all = inventory::list_apps(&f.env, true).unwrap();
    assert!(!all.iter().any(|a| a.id.contains("Dots") || a.id.contains("Sandbox.Other")));
}

#[test]
fn windows_publisher_is_system() {
    let f = seeded();
    assert_eq!(info(&f, sandbox::PROV_WINDOWS_FULL).block.as_deref(), Some("PKG_SYSTEM"), "cw5n1h2txyewy is a part of Windows");
    assert_eq!(info(&f, sandbox::PROV_INBOX_FULL).block.as_deref(), Some("PKG_SYSTEM"), "InboxApplications");
    assert_eq!(info(&f, sandbox::PROV_STORE_FULL).block.as_deref(), Some("PROV_ESSENTIAL"), "the keep list");
    assert_eq!(info(&f, sandbox::PROV_TWIN_A).block.as_deref(), Some("PROV_AMBIGUOUS"), "two versions of a family");
    let warned = info(&f, sandbox::PROV_WARN_FULL);
    assert_eq!((warned.block.as_deref(), warned.warn.as_deref()), (None, Some("PROV_WARN_SNIP")), "a warning, no block");
    assert_eq!(info(&f, sandbox::PROV_TOOLS_BUNDLE).block, None);
}

#[test]
fn families_compare_case_insensitively() {
    let f = seeded();
    registry::create(&f.env.provisioned.child("Deprovisioned").child(&PROV_TOOLS_FAMILY.to_lowercase()), KEY_ALL_ACCESS).unwrap();
    let r = provisioned::read(&f.env).unwrap();
    assert!(r.is_deprovisioned(PROV_TOOLS_FAMILY) && r.is_deprovisioned(PROV_GONE_FAMILY));
    assert_eq!(r.of_family(&PROV_TOOLS_FAMILY.to_uppercase()).len(), 1);
}

#[test]
fn provisioned_only_cannot_begin() {
    let f = seeded();
    let d = ops::describe(&f.env, &tools_id()).unwrap();
    assert!(d.launch.is_none());
    assert_eq!(d.launch_error.as_deref(), Some("PROV_ONLY"));
    assert!(ops::begin(&f.env, &tools_id(), true).unwrap_err().0.contains("PROV_ONLY"));
    assert!(ops::history(&f.env).unwrap().is_empty(), "nothing was created");
}

#[test]
fn registered_ignores_provisioned() {
    let f = seeded();
    assert_eq!(msix::registered(&f.env, PROV_TOOLS_FAMILY).unwrap(), None);
    assert!(msix::family(&f.env, PROV_TOOLS_FAMILY).unwrap().is_none());
    assert!(!msix::packages(&f.env).unwrap().iter().any(|a| a.id == tools_id()));
    assert_eq!(msix::registered(&f.env, STORE_NOTES_FAMILY).unwrap().as_deref(), Some(STORE_NOTES_FULL));
}

#[test]
fn a_failed_package_read_makes_no_provisioned_only_rows() {
    // the merge needs a package list that was read: with an unreadable stand-in the list has no provisioned-only rows at all
    let f = seeded();
    let mut env = f.env.clone();
    env.packages = None;
    let all = inventory::list_apps(&env, true).unwrap();
    assert!(!all.iter().any(|a| a.hidden == Some(HiddenReason::ProvisionedOnly)));
}

#[test]
fn facts_without_rights_have_no_users() {
    let f = seeded();
    let without = ops::provision_facts(&f.env, &tools_id(), false).unwrap();
    assert!(without.users.is_none() && !without.rights && without.provisioned && without.block.is_none());
    assert!(!without.installed_for_me && without.bundle && without.display_name == "Sandbox.ProvTools");
    let with = ops::provision_facts(&f.env, &tools_id(), true).unwrap();
    assert!(with.rights && with.nobody && with.users.as_deref() == Some(&[]), "nobody has the package: the loss gate applies");
    let notes = ops::provision_facts(&f.env, &msix::app_id(STORE_NOTES_FAMILY), true).unwrap();
    assert!(!notes.nobody && notes.users.as_ref().is_some_and(|u| u.iter().any(|n| n == "Alice") && u.len() == 2), "{:?}", notes.users);
}
