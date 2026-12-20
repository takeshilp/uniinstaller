use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Totals {
    pub status: Status,
    pub count: usize,
}

impl From<&Records> for Totals {
    fn from(records: &Records) -> Self {
        Self { status: records.status, count: records.rows.len() }
    }
}

#[derive(Debug, Serialize)]
pub struct Coverage {
    pub source: Source,
    pub before: Totals,
    pub after: Option<Totals>,
    pub unknown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind { Present, Added, Missing, Updated, Moved, Ambiguous }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason { Twins, Identity, Incomplete, Metadata }

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub source: Source,
    pub kind: Kind,
    pub before: Vec<Label>,
    pub after: Vec<Label>,
    pub moved: bool,
    pub reason: Option<Reason>,
}

#[derive(Debug, Default, Serialize)]
pub struct Comparison {
    pub sources: Vec<Coverage>,
    pub changes: Vec<Change>,
    pub unchanged: usize,
}

impl Comparison {
    fn push(&mut self, source: Source, kind: Kind, before: &[&Entry], after: &[&Entry], reason: Option<Reason>) {
        let labels = |entries: &[&Entry]| entries.iter().map(|e| e.label.clone()).collect();
        self.changes.push(Change { source, kind, before: labels(before), after: labels(after), moved: kind == Kind::Moved, reason });
    }

    fn pair(&mut self, source: Source, old: &Entry, new: &Entry) {
        let version = old.label.version != new.label.version;
        let location = old.location != new.location;
        let updated = version && old.label.version.is_some() && new.label.version.is_some();
        let moved = location && old.location.is_some() && new.location.is_some();
        let (kind, reason) = if updated {
            (Kind::Updated, None)
        } else if moved {
            (Kind::Moved, None)
        } else if version || location {
            (Kind::Ambiguous, Some(Reason::Incomplete))
        } else if old.label.name != new.label.name || old.package != new.package {
            (Kind::Ambiguous, Some(Reason::Metadata))
        } else {
            self.unchanged += 1;
            return;
        };
        // One change per matched registration even if both version and location changed.
        self.changes.push(Change { source, kind, before: vec![old.label.clone()], after: vec![new.label.clone()], moved, reason });
    }
}

#[derive(Default)]
struct Group<'a> {
    old: Vec<&'a Entry>,
    new: Vec<&'a Entry>,
}

fn compare_source(out: &mut Comparison, source: Source, left: &Records, right: &Records) {
    let mut identities = BTreeMap::<&str, Group>::new();
    for row in &left.rows { identities.entry(&row.identity).or_default().old.push(row); }
    for row in &right.rows { identities.entry(&row.identity).or_default().new.push(row); }
    let mut unmatched = BTreeMap::<String, Group>::new();
    for mut group in identities.into_values() {
        group.old.sort();
        group.new.sort();
        match (group.old.as_slice(), group.new.as_slice()) {
            ([old], [new]) => out.pair(source, old, new),
            (_, []) | ([], _) => {
                for row in group.old { unmatched.entry(row.label.name.to_lowercase()).or_default().old.push(row); }
                for row in group.new { unmatched.entry(row.label.name.to_lowercase()).or_default().new.push(row); }
            }
            (old, new) if old == new => out.unchanged += old.len(),
            // No positional matching of twin registrations or parallel versions of one family.
            (old, new) => out.push(source, Kind::Ambiguous, old, new, Some(Reason::Twins)),
        }
    }
    for group in unmatched.into_values() {
        match (group.old.as_slice(), group.new.as_slice()) {
            // A familiar name with a different key or family is not evidence of an update.
            ([], new) => for row in new { out.push(source, Kind::Added, &[], &[*row], None); },
            (old, []) => for row in old { out.push(source, Kind::Missing, &[*row], &[], None); },
            (old, new) => out.push(source, Kind::Ambiguous, old, new, Some(Reason::Identity)),
        }
    }
}

pub(super) fn between(left: &Snapshot, right: Option<&Snapshot>) -> Comparison {
    let mut out = Comparison::default();
    for source in SOURCES {
        let old = &left.sources[&source];
        let new = right.map(|r| &r.sources[&source]);
        let unknown = new.map_or(matches!(old.status, Status::Partial | Status::Unavailable), |r| old.unknown(r));
        out.sources.push(Coverage { source, before: old.into(), after: new.map(Into::into), unknown });
        if let Some(new) = new {
            // A partial inventory is not negative evidence, in either direction. Report the gap once,
            // without thousands of speculative changes, and continue with the other sources.
            if !unknown { compare_source(&mut out, source, old, new); }
        } else {
            for row in &old.rows { out.push(source, Kind::Present, &[row], &[], None); }
        }
    }
    out.changes.sort_by_cached_key(|c| c.after.first().or_else(|| c.before.first()).map(|r| r.name.to_lowercase()));
    out
}
