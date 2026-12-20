#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Removable handler shells, docs/handlers.md. Fixtures write HKCU test keys under `classes[0]` of the sandbox; the seeded uninstaller of Sandbox
//! Notes deletes `Sandbox Notes.exe`, so both seeded handlers (`SandboxNotes.note` and `Applications\Sandbox Notes.exe`) dangle.
mod common;
use common::Fixture;
use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use uni_core::env::{self, Env};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, references, registry};
use winreg::RegValue;
use winreg::enums::{KEY_ALL_ACCESS, RegType};

const NOTES: &str = "HKCU64:SandboxNotes";
const NOTE: &str = r"SandboxNotes.note\shell";
const APP: &str = r"Applications\Sandbox Notes.exe\shell";
const EXISTS: &str = "the file type has other commands now; left untouched";
const GONE: &str = "the file type was removed; not recreated";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

/// Begins, runs the native uninstaller and scans the leftovers.
fn flow(env: &Env, app: &str) -> Operation {
    let op = ops::begin(env, app, false).unwrap();
    let op = ops::run_native(env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(env, &op.id).unwrap()
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn text(env: &Env, rel: &str, value: &str) {
    registry::set_string(&registry::create(&env.classes[0].child(rel), KEY_ALL_ACCESS).unwrap(), "", value, false).unwrap();
}

fn named(env: &Env, rel: &str, name: &str, value: &str) {
    registry::set_string(&registry::create(&env.classes[0].child(rel), KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

fn command_of(path: &std::path::Path) -> String {
    format!("\"{}\" \"%1\"", path.display())
}

fn shell(env: &Env, rel: &str) -> RegPath {
    env.classes[0].child(rel)
}

fn id(env: &Env, rel: &str) -> String {
    ops::target_key(&Target::RegKey { key: shell(env, rel) })
}

fn cand<'a>(op: &'a Operation, env: &Env, rel: &str) -> &'a Candidate {
    let want = id(env, rel);
    plan(op).candidates.iter().find(|c| c.id == want).unwrap_or_else(|| panic!("no candidate {want}"))
}

fn handlers(op: &Operation) -> Vec<&Candidate> {
    plan(op).candidates.iter().filter(|c| c.group == Group::Handlers).collect()
}

fn codes(c: &Candidate) -> Vec<BlockCode> {
    c.blocks.iter().map(|b| b.code).collect()
}

fn ids(op: &Operation) -> Vec<String> {
    handlers(op).iter().map(|c| c.id.clone()).collect()
}

fn gone_exe(env: &Env) -> PathBuf {
    notes_dir(env).join("Sandbox Notes.exe")
}

fn item<'a>(op: &'a Operation, id: &str) -> &'a ItemRecord {
    op.items.iter().find(|i| i.candidate_id == id).unwrap_or_else(|| panic!("no item {id}"))
}

#[test]
fn dangling_shells_are_offered() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    let want = [id(&f.env, APP), id(&f.env, NOTE)];
    assert_eq!(ids(&op), want);
    for c in handlers(&op) {
        assert_eq!((c.score, c.tier, c.selected), (80, Tier::Safe, true), "{c:?}");
        assert!(c.blocks.is_empty(), "{:?}", c.blocks);
        assert!(matches!(&c.ident, Ident::Key { node } if node.name == "shell"), "{:?}", c.ident);
        let codes: Vec<EvidenceCode> = c.evidence.iter().map(|e| e.code).collect();
        assert_eq!(codes, [EvidenceCode::RefersToInstallDir, EvidenceCode::InstallDirCorroborated, EvidenceCode::TargetMissing]);
    }
}

#[test]
fn rule_one_sees_a_present_file() {
    let f = Fixture::new();
    let b = references::shell_problem(&f.env, &shell(&f.env, NOTE), &notes_dir(&f.env)).expect("the exe is still there");
    assert_eq!(b.code, BlockCode::AppStillInstalled, "{b:?}");
    let p = ops::preview(&f.env, NOTES).unwrap();
    assert!(p.candidates.iter().all(|c| c.group != Group::Handlers), "a preview before the uninstall offers none");
}

#[test]
fn mixed_shell_is_blocked() {
    let f = Fixture::new();
    text(&f.env, r"SandboxNotes.note\shell\print\command", r#""C:\Windows\System32\notepad.exe" /p "%1""#);
    let op = flow(&f.env, NOTES);
    assert_eq!(codes(cand(&op, &f.env, NOTE)), [BlockCode::SharedWithOtherApp]);
    assert!(cand(&op, &f.env, APP).blocks.is_empty());
}

#[test]
fn unsupported_verbs() {
    type Setup = fn(&Env);
    let cases: [(&str, Setup); 7] = [
        ("a COM verb without a command", |e| named(e, r"SandboxNotes.note\shell\x", "ExplorerCommandHandler", "{00000000-0000-0000-0000-000000000001}")),
        ("SubCommands", |e| {
            text(e, r"SandboxNotes.note\shell\y\command", &command_of(&gone_exe(e)));
            named(e, r"SandboxNotes.note\shell\y", "SubCommands", "a;b");
        }),
        ("a DropTarget subkey", |e| {
            text(e, r"SandboxNotes.note\shell\z\command", &command_of(&gone_exe(e)));
            registry::create(&shell(e, r"SandboxNotes.note\shell\z\DropTarget"), KEY_ALL_ACCESS).unwrap();
        }),
        ("a REG_DWORD command", |e| registry::set_dword(&registry::create(&shell(e, r"SandboxNotes.note\shell\open\command"), KEY_ALL_ACCESS).unwrap(), "", 1).unwrap()),
        ("an empty command", |e| text(e, r"SandboxNotes.note\shell\open\command", "")),
        ("a Windows Installer descriptor", |e| {
            let k = registry::create(&shell(e, r"SandboxNotes.note\shell\open\command"), KEY_ALL_ACCESS).unwrap();
            let bytes: Vec<u8> = "descriptor".encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes).collect();
            k.set_raw_value("command", &RegValue { bytes: Cow::Owned(bytes), vtype: RegType::REG_MULTI_SZ }).unwrap();
        }),
        ("DelegateExecute", |e| named(e, r"SandboxNotes.note\shell\open\command", "DelegateExecute", "{00000000-0000-0000-0000-000000000002}")),
    ];
    for (name, setup) in cases {
        let f = Fixture::new();
        // a second verb that dangles, so the shell is a seed even when the first one cannot be read as a command
        text(&f.env, r"SandboxNotes.note\shell\keep\command", &command_of(&gone_exe(&f.env)));
        setup(&f.env);
        let op = flow(&f.env, NOTES);
        let c = cand(&op, &f.env, NOTE);
        assert_eq!(codes(c), [BlockCode::Unsupported], "{name}: {:?}", c.blocks);
        assert_eq!(c.tier, Tier::Blocked);
        assert!(cand(&op, &f.env, APP).blocks.is_empty(), "{name}: the other shell is offered");
    }
}

#[test]
fn expand_sz_command_is_read() {
    let f = Fixture::new();
    let k = registry::create(&shell(&f.env, r"SandboxNotes.note\shell\open\command"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&k, "", &command_of(&gone_exe(&f.env)), true).unwrap();
    let op = flow(&f.env, NOTES);
    assert_eq!(ids(&op), [id(&f.env, APP), id(&f.env, NOTE)]);
    assert!(handlers(&op).iter().all(|c| c.blocks.is_empty()));
}

#[test]
fn present_file_is_blocked() {
    let f = Fixture::new();
    text(&f.env, r"Applications\Sandbox Notes.exe\shell\edit\command", &command_of(&notes_dir(&f.env).join("config.ini")));
    let op = flow(&f.env, NOTES);
    assert_eq!(codes(cand(&op, &f.env, APP)), [BlockCode::AppStillInstalled]);
    assert!(cand(&op, &f.env, NOTE).blocks.is_empty());
}

#[test]
fn other_root_with_other_commands_blocks() {
    let f = Fixture::new();
    let mut env = f.env.clone();
    env.classes.push(RegPath::new(Hive::Hkcu, View::V64, format!(r"{}\{}\MachineClasses", env::TEST_KEY_PREFIX, f.tag)));
    let other = |rel: &str, value: &str| registry::set_string(&registry::create(&env.classes[1].child(rel), KEY_ALL_ACCESS).unwrap(), "", value, false).unwrap();
    other(r"SandboxNotes.note\shell\open\command", r#""C:\Windows\System32\notepad.exe" "%1""#);
    other(r"Applications\Sandbox Notes.exe\shell\open\command", &command_of(&gone_exe(&env)));
    let op = flow(&env, NOTES);
    let note = cand(&op, &env, NOTE);
    assert_eq!(codes(note), [BlockCode::SharedWithOtherApp]);
    assert!(note.blocks[0].detail.contains("the same file type has other commands"), "{:?}", note.blocks);
    // the Applications shell of both roots dangles, so both are offered
    let both = [id(&env, APP), ops::target_key(&Target::RegKey { key: env.classes[1].child(APP) })];
    for want in &both {
        let c = plan(&op).candidates.iter().find(|c| &c.id == want).unwrap_or_else(|| panic!("no candidate {want}"));
        assert!(c.blocks.is_empty() && c.group == Group::Handlers, "{c:?}");
    }
    assert_eq!(handlers(&op).len(), 3, "{:?}", ids(&op));
}

#[test]
fn nested_program_blocks() {
    let f = Fixture::new();
    let sd = suite_dir(&f.env);
    let tool = sd.join(r"Shared Tool\tool.exe");
    fs::remove_file(&tool).unwrap();
    text(&f.env, r"SandboxSuite.doc\shell\open\command", &command_of(&sd.join("suite.exe")));
    text(&f.env, r"SandboxSuite.doc\shell\tool\command", &command_of(&tool));
    let op = flow(&f.env, "HKCU64:SandboxSuite");
    let c = cand(&op, &f.env, r"SandboxSuite.doc\shell");
    assert_eq!(codes(c), [BlockCode::SharedWithOtherApp], "{:?}", c.blocks);
    assert!(c.blocks[0].detail.contains("another app's install dir"), "{:?}", c.blocks);
}

/// One fresh fixture per case: the scan, then a change, then apply.
#[test]
fn apply_revalidates() {
    // (a) the exe comes back: both shells run a file that exists again
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    fs::write(gone_exe(&f.env), b"MZ back").unwrap();
    let applied = ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    for c in handlers(&op) {
        let i = item(&applied, &c.id);
        assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
        assert!(i.detail.as_deref().unwrap().starts_with("AppStillInstalled"), "{i:?}");
    }
    assert!(registry::exists(&shell(&f.env, NOTE)) && registry::exists(&shell(&f.env, APP)));

    // (b) a command changed to another gone file
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    text(&f.env, r"SandboxNotes.note\shell\open\command", &command_of(&notes_dir(&f.env).join("other.exe")));
    let applied = ops::apply(&f.env, &op.id, &[id(&f.env, NOTE)]).unwrap();
    assert_eq!(item(&applied, &id(&f.env, NOTE)).status, ItemStatus::Changed);
    assert!(registry::exists(&shell(&f.env, NOTE)));

    // (c) no confirmed folder in the stored plan
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    let mut stored = ops::load(&f.env, &op.id).unwrap();
    stored.plan.as_mut().unwrap().install_dir_status = DirStatus::NotSet {};
    ops::save(&f.env, &stored).unwrap();
    let applied = ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    for c in handlers(&op) {
        let i = item(&applied, &c.id);
        assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
        assert!(i.detail.as_deref().unwrap().starts_with("OutsideAllowedZone"), "{i:?}");
    }
    assert!(registry::exists(&shell(&f.env, NOTE)) && registry::exists(&shell(&f.env, APP)));

    // (d) a made-up id creates no item, although the key is a shape
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    text(&f.env, r"Other.File\shell\open\command", &command_of(&gone_exe(&f.env)));
    let applied = ops::apply(&f.env, &op.id, &[id(&f.env, r"Other.File\shell")]).unwrap();
    assert!(applied.items.is_empty(), "{:?}", applied.items);
    assert!(registry::exists(&shell(&f.env, r"Other.File\shell")));
}

#[test]
fn apply_and_restore_roundtrip() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    let before = registry::capture(&f.env.classes[0]).unwrap();
    let others = [&f.env.firewall_rules, &f.env.clsid[1], &f.env.event_log].map(|k| registry::capture(k).unwrap());
    let applied = ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    for rel in [NOTE, APP] {
        assert_eq!(item(&applied, &id(&f.env, rel)).status, ItemStatus::Removed);
        assert!(!registry::exists(&shell(&f.env, rel)), "{rel}");
        assert!(registry::exists(&shell(&f.env, rel).path.rsplit_once('\\').map(|(p, _)| RegPath::new(Hive::Hkcu, View::V64, p)).unwrap()), "the file type itself stays");
    }
    assert_eq!([&f.env.firewall_rules, &f.env.clsid[1], &f.env.event_log].map(|k| registry::capture(k).unwrap()), others);
    let restored = ops::restore(&f.env, &op.id).unwrap();
    for rel in [NOTE, APP] {
        assert_eq!(item(&restored, &id(&f.env, rel)).restore, Some(RestoreStatus::Restored), "{rel}");
    }
    assert_eq!(registry::capture(&f.env.classes[0]).unwrap(), before);
}

#[test]
fn restore_leaves_an_existing_shell() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    text(&f.env, r"SandboxNotes.note\shell\open\command", "other text");
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let i = item(&restored, &id(&f.env, NOTE));
    assert_eq!((i.restore, i.restore_detail.as_deref()), (Some(RestoreStatus::Conflict), Some(EXISTS)));
    let k = registry::open(&shell(&f.env, r"SandboxNotes.note\shell\open\command"), winreg::enums::KEY_READ).unwrap();
    assert_eq!(registry::read_string(&k, "", false).as_deref(), Some("other text"));
    assert_eq!(item(&restored, &id(&f.env, APP)).restore, Some(RestoreStatus::Restored));
}

/// `RegDeleteTree` is not atomic: an item that is `Failed` or `InProgress` keeps its backup and a partial key, which the merge completes.
#[test]
fn restore_after_a_partial_delete() {
    for status in [ItemStatus::Failed, ItemStatus::InProgress] {
        let f = Fixture::new();
        let op = flow(&f.env, NOTES);
        ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
        let mut stored = ops::load(&f.env, &op.id).unwrap();
        let want = id(&f.env, NOTE);
        let i = stored.items.iter_mut().find(|i| i.candidate_id == want).unwrap();
        i.status = status;
        let Some(Ident::Key { node }) = i.reg_backup.clone() else { panic!("no backup: {i:?}") };
        ops::save(&f.env, &stored).unwrap();
        registry::create(&shell(&f.env, NOTE), KEY_ALL_ACCESS).unwrap(); // the shell is back, empty: the verb is missing
        let restored = ops::restore(&f.env, &op.id).unwrap();
        assert_eq!(item(&restored, &want).restore, Some(RestoreStatus::Restored), "{status:?}: {:?}", item(&restored, &want));
        assert_eq!(registry::capture(&shell(&f.env, NOTE)).unwrap(), node);
    }
}

#[test]
fn restore_does_not_recreate_the_file_type() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    registry::delete_key(&shell(&f.env, "SandboxNotes.note")).unwrap();
    let restored = ops::restore(&f.env, &op.id).unwrap();
    let i = item(&restored, &id(&f.env, NOTE));
    assert_eq!((i.restore, i.restore_detail.as_deref()), (Some(RestoreStatus::Conflict), Some(GONE)));
    assert!(!registry::exists(&shell(&f.env, "SandboxNotes.note")));
    assert_eq!(item(&restored, &id(&f.env, APP)).restore, Some(RestoreStatus::Restored));
}

/// A file-only forced removal has no confirmed folder, so it is offered no shell even when a handler of the picked file dangles.
#[test]
fn file_only_forced_gets_none() {
    let f = Fixture::new();
    let lonely = pf(&f.env).join("lonely.exe");
    fs::write(&lonely, b"MZ lonely").unwrap();
    text(&f.env, r"Lonely.File\shell\open\command", &command_of(&lonely));
    let op = ops::begin_forced(&f.env, &lonely, "Lonely", None, None).unwrap();
    fs::remove_file(&lonely).unwrap();
    let op = ops::scan_leftovers(&f.env, &op.id).unwrap();
    assert!(matches!(plan(&op).install_dir_status, DirStatus::NotSet {}));
    let r = plan(&op).references.as_ref().expect("the picked file is a target");
    assert!(r.found.iter().any(|x| x.kind == RefKind::Handler && x.missing), "the handler dangles: {r:?}");
    assert!(handlers(&op).is_empty());
}

/// The owner of every key of a shell tree is read (docs/handlers.md, variant F): a test key belongs to the current user (or to Administrators when
/// the shell is elevated), which blocks nothing, and the shell is still offered.
#[test]
fn owner_is_read() {
    let f = Fixture::new();
    let k = registry::open(&shell(&f.env, NOTE), winreg::enums::KEY_READ).unwrap();
    let owner = registry::key_owner(&k).unwrap();
    let me = uni_core::elevation::user_sid().unwrap();
    assert!(owner == me || owner == "S-1-5-32-544", "owner {owner}");
    assert!(references::owner_block(Ok(owner)).is_none());
    let op = flow(&f.env, NOTES);
    assert!(cand(&op, &f.env, NOTE).blocks.is_empty());
}

/// One shell of two comes back alone; the other stays removed.
#[test]
fn restore_one_of_two_shells() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    let applied = ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    let seen = |rel: &str| vec![SeenItem { id: id(&f.env, rel), at_ms: item(&applied, &id(&f.env, rel)).at_ms }];
    let r = ops::restore_items(&f.env, &op.id, &seen(NOTE)).unwrap();
    assert_eq!(item(&r, &id(&f.env, NOTE)).restore, Some(RestoreStatus::Restored));
    assert!(item(&r, &id(&f.env, APP)).restore.is_none());
    assert!(registry::exists(&shell(&f.env, NOTE)) && !registry::exists(&shell(&f.env, APP)));
    assert_eq!(r.status_detail.as_deref(), Some(ops::SOME_RESTORED));
    let r = ops::restore_items(&f.env, &op.id, &seen(APP)).unwrap();
    assert_eq!(r.status, OpStatus::Restored);
}

/// A shell whose file-type key is an open item and gone now needs that key; with the file type present it does not.
#[test]
fn shell_needs_an_absent_file_type() {
    let f = Fixture::new();
    let op = flow(&f.env, NOTES);
    let applied = ops::apply(&f.env, &op.id, &ids(&op)).unwrap();
    let ftype = shell(&f.env, "SandboxNotes.note");
    let node = registry::capture(&ftype).unwrap();
    let mut stored = applied.clone();
    let at = stored.items.iter().map(|i| i.at_ms).max().unwrap() + 1;
    stored.items.push(ItemRecord {
        candidate_id: ops::target_key(&Target::RegKey { key: ftype.clone() }),
        target: Target::RegKey { key: ftype.clone() },
        status: ItemStatus::Removed,
        detail: None,
        quarantine: None,
        size: None,
        reg_backup: Some(Ident::Key { node }),
        restore: None,
        restore_detail: None,
        at_ms: at,
        restore_ms: None,
        displaced: None,
        volume_backup: None, no_copy: None,
        unblocked_ms: None,
        payload_id: None,
        task_folder: None,
    });
    ops::save(&f.env, &stored).unwrap();
    let seen = vec![SeenItem { id: id(&f.env, NOTE), at_ms: item(&applied, &id(&f.env, NOTE)).at_ms }];
    registry::delete_key(&ftype).unwrap();
    let e = ops::restore_items(&f.env, &op.id, &seen).unwrap_err().0;
    assert_eq!(e, format!("{}{}", ops::RESTORE_NEEDS, ops::target_key(&Target::RegKey { key: ftype.clone() })));
    assert!(!registry::exists(&ftype), "nothing was written");
    // the file type is back (a reinstall): the shell goes into it and the file type's own item stays open
    registry::create(&ftype, KEY_ALL_ACCESS).unwrap();
    let r = ops::restore_items(&f.env, &op.id, &seen).unwrap();
    assert_eq!(item(&r, &id(&f.env, NOTE)).restore, Some(RestoreStatus::Restored));
    assert!(item(&r, &ops::target_key(&Target::RegKey { key: ftype })).restore.is_none());
}

/// The candidate that removes one file of the program.
fn path_id(op: &Operation, p: &std::path::Path) -> String {
    let want = ops::target_key(&Target::Path { path: p.to_path_buf(), kind: PathKind::File });
    plan(op).candidates.iter().find(|c| c.id == want && c.blocks.is_empty()).unwrap_or_else(|| panic!("no applicable candidate {want}")).id.clone()
}

#[test]
fn removed_folder_frees_a_handler_and_the_rescan_offers_it() {
    let f = Fixture::new();
    // A file type whose command runs a file that exists at scan time, a file this apply removes: not offered now (K2 needs a dangling file).
    text(&f.env, r"LabKeep.note\shell\open\command", &command_of(&notes_dir(&f.env).join("config.ini")));
    let op = flow(&f.env, NOTES);
    let keep = id(&f.env, r"LabKeep.note\shell");
    assert!(!ids(&op).contains(&keep));
    let r = plan(&op).references.as_ref().unwrap().found.iter().find(|x| x.kind == RefKind::Handler && x.key.path.contains("LabKeep.note")).expect("the record is read");
    assert!(!r.missing);
    assert_eq!(op.verify, None);
    let applied = ops::apply(&f.env, &op.id, &[path_id(&op, &notes_dir(&f.env).join("config.ini"))]).unwrap();
    assert!(!notes_dir(&f.env).join("config.ini").exists());
    assert!(applied.verify.as_ref().unwrap().rescan_may_find >= 1, "{:?}", applied.verify);
    let again = ops::scan_leftovers(&f.env, &op.id).unwrap();
    // A ProgID whose only command dangles is offered whole (docs/protocols.md), so the key stands for its shell.
    assert!(ids(&again).contains(&keep) || ids(&again).contains(&id(&f.env, "LabKeep.note")), "the rescan offers the freed key: {:?}", ids(&again));
    assert_eq!(again.verify.as_ref().unwrap().rescan_may_find, 0, "the hint does not outlive the rescan");
}

#[test]
fn data_only_apply_frees_nothing() {
    let f = Fixture::new();
    text(&f.env, r"LabKeep.note\shell\open\command", &command_of(&notes_dir(&f.env).join("config.ini")));
    let op = flow(&f.env, NOTES);
    let data = plan(&op).candidates.iter().find(|c| matches!(&c.target, Target::Path { path, .. } if path.ends_with(r"Sandbox Soft\Sandbox Notes")) && c.blocks.is_empty()).expect("a data folder").id.clone();
    let applied = ops::apply(&f.env, &op.id, &[data]).unwrap();
    assert!(notes_dir(&f.env).join("config.ini").exists());
    assert_eq!(applied.verify.as_ref().unwrap().rescan_may_find, 0, "{:?}", applied.verify);
}
