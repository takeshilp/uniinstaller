//! The independent lab rule for an initial scan or preview. Nothing here applies a selection.
use std::collections::HashSet;
use uni_core::model::{EvidenceCode, Plan, Tier};
use uni_core::safety::W_TRACE_FAR;

// D1 and rule 47 apply in both directions. No row in an incomplete record is safe to tick.
// These readers do not integrate optional mention selections or edit an existing review.
pub(super) fn check(plan: &Plan) -> Result<(), (usize, &'static str)> {
    let unread = plan.packages_unread.is_some() || plan.managers_unread.is_some();
    let blocked_records: HashSet<_> = plan.candidates.iter()
        .filter(|c| !c.blocks.is_empty() || c.tier == Tier::Blocked)
        .filter_map(|c| c.together.as_deref())
        .collect();
    for (i, c) in plan.candidates.iter().enumerate() {
        let blocked = !c.blocks.is_empty();
        if (c.tier == Tier::Blocked) != blocked {
            return Err((i, "tier disagrees with blocks"));
        }
        let joint = c.together.as_deref().is_some_and(|id| blocked_records.contains(id));
        let far = c.evidence.iter().any(|e| e.code == EvidenceCode::TraceCreated && e.points == W_TRACE_FAR);
        let expected = !(blocked || unread || joint || far);
        if c.selected != expected {
            return Err((i, if expected { "missing default selection" } else { "unsafe default selection" }));
        }
    }
    Ok(())
}

#[test]
fn rejects_both_selection_errors_and_honors_the_exceptions() {
    use crate::common::Fixture;
    use uni_core::model::{Block, BlockCode, Evidence};
    let f = Fixture::new();
    let mut p = uni_core::ops::preview(&f.env, "HKCU64:SandboxNotes").unwrap();
    check(&p).unwrap();
    let ordinary = p.candidates.iter().find(|c| c.selected && matches!(c.tier, Tier::Weak | Tier::Review)).unwrap().clone();
    p.candidates = vec![ordinary.clone()];
    p.candidates[0].selected = false;
    assert_eq!(check(&p), Err((0, "missing default selection")));
    for packages in [true, false] {
        let mut unread = p.clone();
        if packages {
            unread.packages_unread = Some("fixture".into());
        } else {
            unread.managers_unread = Some("fixture".into());
        }
        check(&unread).unwrap();
        unread.candidates[0].selected = true;
        assert_eq!(check(&unread), Err((0, "unsafe default selection")));
    }
    let mut trace = p.clone();
    trace.candidates[0].evidence = vec![Evidence { code: EvidenceCode::TraceCreated, points: W_TRACE_FAR, detail: "fixture".into() }];
    check(&trace).unwrap();
    trace.candidates[0].selected = true;
    assert_eq!(check(&trace), Err((0, "unsafe default selection")));

    trace.candidates[0].evidence[0].points = uni_core::safety::W_TRACE_CREATED;
    check(&trace).unwrap();

    p.candidates[0].together = Some("pair".into());
    let mut blocked = ordinary;
    blocked.together = Some("pair".into());
    blocked.id.push_str("-peer");
    blocked.blocks.push(Block { code: BlockCode::AppStillInstalled, detail: "fixture".into(), path: None });
    blocked.tier = Tier::Blocked;
    blocked.selected = false;
    p.candidates.push(blocked);
    check(&p).unwrap();
    for i in [0, 1] {
        p.candidates[i].selected = true;
        assert_eq!(check(&p), Err((i, "unsafe default selection")));
        p.candidates[i].selected = false;
    }
    p.candidates[1].tier = Tier::Review;
    assert_eq!(check(&p), Err((1, "tier disagrees with blocks")));
}

#[test]
fn listed_game_key_stays_blocked_in_the_default_selection() {
    use uni_core::model::{BlockCode, Target};
    let f = crate::common::Fixture::new();
    uni_core::sandbox::seed_steam(&f.env).unwrap();
    let plan = uni_core::ops::preview(&f.env, "HKCU64:Steam App 4242").unwrap();
    check(&plan).unwrap();
    let game = plan.candidates.iter().find(|c| matches!(&c.target, Target::RegKey { key } if key.path.ends_with("Steam App 4242"))).unwrap();
    assert!(game.blocks.iter().any(|b| b.code == BlockCode::AppStillInstalled));
    assert!(!game.selected);
}
