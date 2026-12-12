#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Windows updates and features (docs/windows-components.md): the sandbox fake and the list. Nothing here reaches Windows: `Env.sandbox` selects the fake.
mod common;
use common::Fixture;
use uni_core::sandbox;
use uni_core::wincomp::{self, Source, State, UpdateKind, fake};

fn seeded() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_components(&f.env).unwrap();
    f
}

#[test]
fn the_fake_lists_every_kind_of_row() {
    let f = seeded();
    let l = wincomp::list_unelevated(&f.env);
    assert_eq!(l.source, Source::Fake);
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    assert!(!l.pending);
    assert!(l.features.iter().any(|x| x.name == "TelnetClient" && x.state == State::Staged));
    assert!(l.features.iter().any(|x| x.state == State::Removed));
    for kind in [UpdateKind::Rollup, UpdateKind::ServicingStack, UpdateKind::DotNet, UpdateKind::Security, UpdateKind::Enablement, UpdateKind::Other] {
        assert!(l.updates.iter().any(|u| u.kind == kind), "{kind:?}");
    }
    // the names are in the set the helper will accept
    assert!(l.features.iter().all(|x| !x.name.is_empty() && x.name.len() <= wincomp::NAME_MAX));
    // the kinds the package names carry are what the names say
    for u in l.updates.iter().filter(|u| matches!(u.kind, UpdateKind::Rollup | UpdateKind::ServicingStack | UpdateKind::DotNet)) {
        assert_eq!(wincomp::update_kind(&u.package, ""), u.kind);
    }
}

#[test]
fn a_pending_state_sets_the_flag() {
    let f = seeded();
    let mut s = fake::load(&f.env).unwrap();
    s.features[0].state = State::InstallPending;
    fake::save(&f.env, &s).unwrap();
    assert!(wincomp::list_unelevated(&f.env).pending);
}

#[test]
fn an_unseeded_fake_is_an_empty_list_with_the_reason() {
    let f = Fixture::new();
    let l = wincomp::list_unelevated(&f.env);
    assert_eq!(l.source, Source::Fake);
    assert!(l.features.is_empty() && l.updates.is_empty());
    assert_eq!(l.errors.len(), 1);
}

#[test]
fn the_list_round_trips_through_json_in_camel_case() {
    let f = seeded();
    let l = wincomp::list_unelevated(&f.env);
    let text = serde_json::to_string(&l).unwrap();
    assert!(text.contains("\"installedMs\"") && text.contains("\"servicingStack\"") && text.contains("\"installPending\"") == l.pending);
    assert_eq!(serde_json::from_str::<wincomp::ComponentList>(&text).unwrap(), l);
}
