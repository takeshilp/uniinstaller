//! The token file (docs/cli.md): what a showing command (`prepare`, `review`, `history`, `holders` with `--out`) wrote and an acting command (`uninstall`,
//! `apply`, `restore`, `close-retry` with `--seen`) reads. It carries tokens only: values to compare with what the acting process reads itself from the
//! store or the live system. Every list, order and status that decides what is acted on comes from there, never from this file.
use crate::exit::{R, fail, refused};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use uni_core::model::{BatchEntry, HiddenReason, Holder, Launch, Operation};

/// Larger files are refused unread: an elevated console never parses more of user-written JSON than this.
pub const MAX_BYTES: u64 = 1 << 20;
pub const KIND: &str = "uni-seen";
pub const VERSION: u32 = 1;

/// What one program looked like when `prepare` showed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryToken {
    pub app_id: String,
    pub launch: Option<Launch>,
    pub excluded: Option<String>,
    pub via_manager: bool,
    pub hidden: Option<HiddenReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
}

impl EntryToken {
    pub fn of(e: &BatchEntry) -> EntryToken {
        let identity = e.app.as_ref().and_then(|a| uni_core::batch::identity(a, e.via_manager).ok());
        EntryToken { app_id: e.app_id.clone(), launch: e.launch.clone(), excluded: e.excluded.clone(), via_manager: e.via_manager, hidden: e.app.as_ref().and_then(|a| a.hidden), identity }
    }

    /// Whether a fresh entry is the one that was shown: the same program, exclusion, route and hidden kind, and the same command (a quiet queue's quiet
    /// command too: the token binds it whether or not `--quiet` is given, so a changed detection fails closed).
    pub fn matches(&self, fresh: &BatchEntry) -> bool {
        let live = EntryToken::of(fresh);
        let same_launch = match (&self.launch, &live.launch) {
            (None, None) => true,
            (Some(shown), Some(now)) => now.same_run(shown, true, live.via_manager),
            _ => false,
        };
        same_launch && self.app_id == live.app_id && self.excluded == live.excluded && self.via_manager == live.via_manager && self.hidden == live.hidden
            && self.identity == live.identity && (live.launch.is_none() || live.identity.is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Seen {
    pub kind: String,
    pub version: u32,
    /// Which command made it: `prepare`, `review`, `history` or `holders`.
    pub of: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_ms: Option<u64>,
    /// `(candidate id, the record's atMs)` of the items that could be restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<(String, u64)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<EntryToken>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holders: Option<Vec<Holder>>,
}

impl Seen {
    fn new(of: &str) -> Seen {
        Seen { kind: KIND.into(), version: VERSION, of: of.into(), op: None, plan_ms: None, items: None, entries: None, holders: None }
    }

    pub fn prepared(entries: &[BatchEntry]) -> Seen {
        Seen { entries: Some(entries.iter().map(EntryToken::of).collect()), ..Seen::new("prepare") }
    }

    pub fn reviewed(op: &Operation) -> Seen {
        Seen { op: Some(op.id.clone()), plan_ms: op.plan.as_ref().map(|p| p.created_ms), ..Seen::new("review") }
    }

    pub fn history(op: &Operation) -> Seen {
        let items = op.items.iter().filter(|i| i.has_backup()).map(|i| (i.candidate_id.clone(), i.at_ms)).collect();
        Seen { op: Some(op.id.clone()), items: Some(items), ..Seen::new("history") }
    }

    pub fn holders(op_id: &str, holders: Vec<Holder>) -> Seen {
        Seen { op: Some(op_id.into()), holders: Some(holders), ..Seen::new("holders") }
    }

    pub fn write(&self, path: &Path) -> R<()> {
        let text = serde_json::to_string_pretty(self).map_err(|e| fail(1, e.to_string()))?;
        std::fs::write(path, text).map_err(|e| fail(1, format!("cannot write {}: {e}", path.display())))
    }

    /// Reads and checks a token file: at most `MAX_BYTES`, one closed shape, this kind and version, and the command that made it (`of`).
    pub fn read(path: &Path, of: &str) -> R<Seen> {
        let mut text = String::new();
        let file = std::fs::File::open(path).map_err(|e| refused(format!("cannot read {}: {e}", path.display())))?;
        file.take(MAX_BYTES + 1).read_to_string(&mut text).map_err(|e| refused(format!("cannot read {}: {e}", path.display())))?;
        if text.len() as u64 > MAX_BYTES {
            return Err(refused(format!("{} is larger than {} bytes: not a file `uni` wrote", path.display(), MAX_BYTES)));
        }
        let s: Seen = serde_json::from_str(&text).map_err(|e| refused(format!("{} is not a token file: {e}", path.display())))?;
        if s.kind != KIND || s.version != VERSION {
            return Err(refused(format!("{} is not a token file of this version", path.display())));
        }
        if s.of != of {
            return Err(refused(format!("{} was made by `{}`, this command needs the file of `{of}`", path.display(), s.of)));
        }
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_refuses_foreign_and_big_files() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.json");
        let ok = Seen { op: Some("op-1".into()), plan_ms: Some(5), ..Seen::new("review") };
        ok.write(&p).unwrap();
        assert_eq!(Seen::read(&p, "review").unwrap(), ok);
        assert!(Seen::read(&p, "prepare").unwrap_err().msg.contains("made by `review`"));
        std::fs::write(&p, r#"{"kind":"uni-seen","version":1,"of":"review","extra":1}"#).unwrap();
        assert!(Seen::read(&p, "review").unwrap_err().msg.contains("not a token file"), "an unknown field is refused");
        std::fs::write(&p, r#"{"kind":"other","version":1,"of":"review"}"#).unwrap();
        assert_eq!(Seen::read(&p, "review").unwrap_err().code, 2);
        std::fs::write(&p, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(Seen::read(&p, "review").unwrap_err().msg.contains("larger"));
        assert_eq!(Seen::read(&dir.path().join("none.json"), "review").unwrap_err().code, 2);
    }
}
