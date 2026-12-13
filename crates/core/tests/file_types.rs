#![allow(clippy::disallowed_methods)] // tests may use the plain existence checks (docs/redirection-guard.md)
//! Whole protocol keys and ProgID/extension keys instead of their shells (docs/protocols.md). Fixtures write HKCU test keys under `classes[0]` of the
//! sandbox; the uninstaller of Sandbox Notes deletes `Sandbox Notes.exe`, so a command that runs it dangles.
mod common;
use common::Fixture;
use std::path::PathBuf;
use std::time::Duration;
use uni_core::env::{self, Env};
use uni_core::model::*;
use uni_core::native::RunOptions;
use uni_core::sandbox::*;
use uni_core::{ops, references, registry};
use winreg::enums::KEY_ALL_ACCESS;

const NOTES: &str = "HKCU64:SandboxNotes";

fn opts() -> RunOptions {
    RunOptions { show_window: false, poll: Duration::from_millis(50), ..Default::default() }
}

fn flow(env: &Env) -> Operation {
    let op = ops::begin(env, NOTES, false).unwrap();
    let op = ops::run_native(env, &op.id, &opts()).unwrap();
    ops::scan_leftovers(env, &op.id).unwrap()
}

fn plan(op: &Operation) -> &Plan {
    op.plan.as_ref().unwrap()
}

fn key(env: &Env, rel: &str) -> RegPath {
    env.classes[0].child(rel)
}

fn id(env: &Env, rel: &str) -> String {
    ops::target_key(&Target::RegKey { key: key(env, rel) })
}

fn gone_exe(env: &Env) -> PathBuf {
    notes_dir(env).join("Sandbox Notes.exe")
}

fn command_of(p: &std::path::Path) -> String {
    format!("\"{}\" \"%1\"", p.display())
}

fn set(env: &Env, rel: &str, name: &str, value: &str) {
    registry::set_string(&registry::create(&key(env, rel), KEY_ALL_ACCESS).unwrap(), name, value, false).unwrap();
}

/// A protocol key the way an Electron app leaves it: default `URL:<name>`, `URL Protocol`, a command of the gone exe.
fn protocol(env: &Env, name: &str) {
    set(env, name, "", &format!("URL:{name}"));
    set(env, name, "URL Protocol", "");
    set(env, &format!(r"{name}\shell\open\command"), "", &command_of(&gone_exe(env)));
}

fn icon(env: &Env, name: &str, text: &str) {
    set(env, &format!(r"{name}\DefaultIcon"), "", text);
}

fn handlers(op: &Operation) -> Vec<&Candidate> {
    plan(op).candidates.iter().filter(|c| c.group == Group::Handlers).collect()
}

fn has(op: &Operation, id: &str) -> bool {
    handlers(op).iter().any(|c| c.id == id)
}

fn cand<'a>(op: &'a Operation, id: &str) -> &'a Candidate {
    handlers(op).into_iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no candidate {id}"))
}

/// The whole key is offered and its shell is not; or the shell is and the key is not.
fn whole(op: &Operation, env: &Env, name: &str) -> bool {
    let (k, s) = (has(op, &id(env, name)), has(op, &id(env, &format!(r"{name}\shell"))));
    assert!(k != s, "{name}: key {k}, shell {s}: {:?}", handlers(op).iter().map(|c| &c.id).collect::<Vec<_>>());
    k
}

#[test]
fn dangling_protocol_is_offered_whole() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    icon(&f.env, "labproto", &format!("{},0", gone_exe(&f.env).display()));
    let op = flow(&f.env);
    assert!(whole(&op, &f.env, "labproto"));
    let c = cand(&op, &id(&f.env, "labproto"));
    assert_eq!((c.score, c.tier, c.selected), (80, Tier::Safe, true), "{c:?}");
    assert!(c.blocks.is_empty() && matches!(&c.ident, Ident::Key { node } if node.name == "labproto"), "{c:?}");
}

#[test]
fn ssh_takeover_is_offered() {
    let f = Fixture::new();
    protocol(&f.env, "ssh");
    let op = flow(&f.env);
    assert!(whole(&op, &f.env, "ssh"));
}

#[test]
fn system_scheme_gives_only_its_shell() {
    let f = Fixture::new();
    protocol(&f.env, "mailto");
    protocol(&f.env, "ms-lab");
    let op = flow(&f.env);
    for n in ["mailto", "ms-lab"] {
        assert!(!whole(&op, &f.env, n), "{n}");
        assert!(cand(&op, &id(&f.env, &format!(r"{n}\shell"))).blocks.is_empty());
    }
    let b = references::type_problem(&f.env, &key(&f.env, "mailto"), &notes_dir(&f.env)).unwrap();
    assert_eq!(b.code, BlockCode::ProtectedRegistry);
}

#[test]
fn icon_in_folder_is_offered() {
    for text in [
        format!("{},0", notes_dir_text()),
        format!("\"{}\",-1", notes_dir_text()),
        format!("\"{},1\"", notes_dir_text()),
        notes_dir_text(),
    ] {
        let f = Fixture::new();
        protocol(&f.env, "labproto");
        icon(&f.env, "labproto", &text.replace("NOTES", &gone_exe(&f.env).to_string_lossy()));
        let op = flow(&f.env);
        assert!(whole(&op, &f.env, "labproto"), "{text}");
    }
}

fn notes_dir_text() -> String {
    "NOTES".into()
}

#[test]
fn icon_elsewhere_falls_back_to_shell() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    icon(&f.env, "labproto", &format!("{},0", f.second_dir().join("other.exe").display()));
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, "labproto"));
    let b = references::type_problem(&f.env, &key(&f.env, "labproto"), &notes_dir(&f.env)).unwrap();
    assert_eq!(b.code, BlockCode::SharedWithOtherApp, "{b:?}");
}

#[test]
fn bare_icon_name_falls_back_to_shell() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    icon(&f.env, "labproto", "steam.exe");
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, "labproto"));
    let b = references::type_problem(&f.env, &key(&f.env, "labproto"), &notes_dir(&f.env)).unwrap();
    assert_eq!(b.code, BlockCode::Unsupported);
}

#[test]
fn extra_value_falls_back_to_shell() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    set(&f.env, "labproto", "FriendlyTypeName", "Lab");
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, "labproto"));
}

#[test]
fn allowed_extra_values() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let k = registry::create(&key(&f.env, "labproto"), KEY_ALL_ACCESS).unwrap();
    registry::set_dword(&k, "EditFlags", 2).unwrap();
    registry::set_dword(&k, "UseOriginalUrlEncoding", 1).unwrap();
    let op = flow(&f.env);
    assert!(whole(&op, &f.env, "labproto"));
}

#[test]
fn extra_subkey_falls_back_to_shell() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    registry::create(&key(&f.env, r"labproto\Application"), KEY_ALL_ACCESS).unwrap();
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, "labproto"));
}

#[test]
fn package_declared_scheme_falls_back_to_shell() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let u = registry::create(&f.env.package_repo.child(r"Lab.Pkg_1.0_x64__abc\App\Capabilities\URLAssociations"), KEY_ALL_ACCESS).unwrap();
    registry::set_string(&u, "LabProto", "lab.pkg.protocol", false).unwrap();
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, "labproto"));
    let b = references::type_problem(&f.env, &key(&f.env, "labproto"), &notes_dir(&f.env)).unwrap();
    assert_eq!(b.code, BlockCode::SharedWithOtherApp);
    assert!(references::package_declares(&f.env, "labproto").unwrap());
    assert!(!references::package_declares(&f.env, "other").unwrap());
}

fn two_roots(f: &Fixture) -> Env {
    let mut env = f.env.clone();
    env.classes.push(RegPath::new(Hive::Hkcu, View::V64, format!(r"{}\{}\MachineClasses", env::TEST_KEY_PREFIX, f.tag)));
    env
}

#[test]
fn other_root_live_protocol_falls_back() {
    let f = Fixture::new();
    let env = two_roots(&f);
    protocol(&env, "labproto");
    set_other(&env, r"labproto\shell\open\command", &command_of(&env.folders.windows_dir.join(r"System32\notepad.exe")));
    set_other(&env, "labproto", "URL:labproto");
    let op = flow(&env);
    assert!(!whole(&op, &env, "labproto"));
}

fn set_other(env: &Env, rel: &str, value: &str) {
    registry::set_string(&registry::create(&env.classes[1].child(rel), KEY_ALL_ACCESS).unwrap(), "", value, false).unwrap();
}

#[test]
fn other_root_dangling_twin_gives_two_rows() {
    let f = Fixture::new();
    let env = two_roots(&f);
    protocol(&env, "labproto");
    for (n, v) in [("", "URL:labproto"), ("URL Protocol", "")] {
        registry::set_string(&registry::create(&env.classes[1].child("labproto"), KEY_ALL_ACCESS).unwrap(), n, v, false).unwrap();
    }
    set_other(&env, r"labproto\shell\open\command", &command_of(&gone_exe(&env)));
    let op = flow(&env);
    let a = id(&env, "labproto");
    let b = ops::target_key(&Target::RegKey { key: env.classes[1].child("labproto") });
    assert!(has(&op, &a) && has(&op, &b), "{:?}", handlers(&op).iter().map(|c| &c.id).collect::<Vec<_>>());
    assert!(cand(&op, &a).blocks.is_empty() && cand(&op, &b).blocks.is_empty());
}

#[test]
fn progid_without_url_protocol_gives_its_shell() {
    let f = Fixture::new();
    let op = flow(&f.env);
    // the seeded `SandboxNotes.note` has no `URL Protocol` and an InfoTip: its shell, as before
    assert!(has(&op, &id(&f.env, r"SandboxNotes.note\shell")));
    assert!(!has(&op, &id(&f.env, "SandboxNotes.note")));
}

#[test]
fn bare_protocol_is_never_offered() {
    let f = Fixture::new();
    set(&f.env, "labbare", "URL Protocol", "");
    set(&f.env, "labbare", "", "URL:labbare");
    let op = flow(&f.env);
    assert!(!has(&op, &id(&f.env, "labbare")));
    let b = references::type_problem(&f.env, &key(&f.env, "labbare"), &notes_dir(&f.env)).unwrap();
    assert_eq!(b.code, BlockCode::Unsupported, "{b:?}");
    let applied = ops::apply(&f.env, &op.id, &[id(&f.env, "labbare")]).unwrap();
    assert!(applied.items.is_empty());
    assert!(registry::exists(&key(&f.env, "labbare")));
}

fn applied(f: &Fixture, ids: &[String]) -> (Operation, Operation) {
    let op = flow(&f.env);
    let a = ops::apply(&f.env, &op.id, ids).unwrap();
    (op, a)
}

#[test]
fn protocol_apply_and_restore_roundtrip() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    icon(&f.env, "labproto", &format!("{},0", gone_exe(&f.env).display()));
    let before = registry::capture(&f.env.classes[0]).unwrap();
    let want = id(&f.env, "labproto");
    let (op, a) = applied(&f, std::slice::from_ref(&want));
    assert_eq!(a.items.iter().find(|i| i.candidate_id == want).unwrap().status, ItemStatus::Removed);
    assert!(!registry::exists(&key(&f.env, "labproto")));
    assert!(registry::exists(&f.env.classes[0]), "the Classes root stays");
    let r = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(r.items.iter().find(|i| i.candidate_id == want).unwrap().restore, Some(RestoreStatus::Restored));
    assert_eq!(registry::capture(&f.env.classes[0]).unwrap(), before);
}

#[test]
fn protocol_restore_leaves_a_reinstalled_key() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let want = id(&f.env, "labproto");
    let (op, _) = applied(&f, std::slice::from_ref(&want));
    set(&f.env, r"labproto\shell\open\command", "", "other text");
    let r = ops::restore(&f.env, &op.id).unwrap();
    let i = r.items.iter().find(|i| i.candidate_id == want).unwrap();
    assert_eq!(i.restore, Some(RestoreStatus::Conflict), "{i:?}");
}

#[test]
fn protocol_apply_revalidates() {
    // the exe is back
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let want = id(&f.env, "labproto");
    let op = flow(&f.env);
    std::fs::write(gone_exe(&f.env), b"MZ").unwrap();
    let a = ops::apply(&f.env, &op.id, std::slice::from_ref(&want)).unwrap();
    let i = a.items.iter().find(|i| i.candidate_id == want).unwrap();
    assert_eq!(i.status, ItemStatus::Blocked, "{i:?}");
    assert!(i.detail.as_deref().unwrap().starts_with("AppStillInstalled"), "{i:?}");
    assert!(registry::exists(&key(&f.env, "labproto")));
    // a value added after the scan
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let want = id(&f.env, "labproto");
    let op = flow(&f.env);
    set(&f.env, "labproto", "Extra", "x");
    let a = ops::apply(&f.env, &op.id, std::slice::from_ref(&want)).unwrap();
    let i = a.items.iter().find(|i| i.candidate_id == want).unwrap();
    assert!(matches!(i.status, ItemStatus::Blocked | ItemStatus::Changed), "{i:?}");
    assert!(registry::exists(&key(&f.env, "labproto")));
    // a command changed to another gone file
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let want = id(&f.env, "labproto");
    let op = flow(&f.env);
    set(&f.env, r"labproto\shell\open\command", "", &command_of(&notes_dir(&f.env).join("other.exe")));
    let a = ops::apply(&f.env, &op.id, std::slice::from_ref(&want)).unwrap();
    let i = a.items.iter().find(|i| i.candidate_id == want).unwrap();
    assert!(matches!(i.status, ItemStatus::Blocked | ItemStatus::Changed), "{i:?}");
    assert!(registry::exists(&key(&f.env, "labproto")));
}

/// `RegDeleteTree` is not atomic: a `Failed` item keeps its backup and a partial key, which the merge completes.
#[test]
fn restore_after_a_partial_protocol_delete() {
    let f = Fixture::new();
    protocol(&f.env, "labproto");
    let want = id(&f.env, "labproto");
    let (op, _) = applied(&f, std::slice::from_ref(&want));
    let mut stored = ops::load(&f.env, &op.id).unwrap();
    let i = stored.items.iter_mut().find(|i| i.candidate_id == want).unwrap();
    i.status = ItemStatus::Failed;
    let Some(Ident::Key { node }) = i.reg_backup.clone() else { panic!("no backup") };
    ops::save(&f.env, &stored).unwrap();
    set(&f.env, "labproto", "", "URL:labproto"); // the base is left, the shell is gone
    let r = ops::restore(&f.env, &op.id).unwrap();
    assert_eq!(r.items.iter().find(|i| i.candidate_id == want).unwrap().restore, Some(RestoreStatus::Restored));
    assert_eq!(registry::capture(&key(&f.env, "labproto")).unwrap(), node);
}

// ---------- the file-type side (docs/protocols.md, rule 2b) ----------

const PROGID: &str = "SandboxNotes.trail";
const EXT: &str = ".snotes";

fn progid(env: &Env, with_icon: bool) {
    set(env, PROGID, "", "Sandbox Notes trail");
    set(env, &format!(r"{PROGID}\shell\open\command"), "", &command_of(&gone_exe(env)));
    if with_icon {
        icon(env, PROGID, &format!("{},0", gone_exe(env).display()));
    }
}

fn ext(env: &Env) {
    set(env, EXT, "", PROGID);
}

fn vid(env: &Env, rel: &str) -> String {
    ops::target_key(&Target::RegValue { key: key(env, rel), name: String::new() })
}

#[test]
fn progid_is_offered_whole() {
    let f = Fixture::new();
    progid(&f.env, true);
    let op = flow(&f.env);
    assert!(whole(&op, &f.env, PROGID));
    let c = cand(&op, &id(&f.env, PROGID));
    assert!(c.selected && c.blocks.is_empty(), "D1: ticked, nothing blocks it: {c:?}");
}

#[test]
fn seeded_progid_with_infotip_gives_its_shell() {
    let f = Fixture::new();
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, "SandboxNotes.note"));
    let b = references::type_problem(&f.env, &key(&f.env, "SandboxNotes.note"), &notes_dir(&f.env)).unwrap();
    assert_eq!(b.code, BlockCode::Unsupported, "{b:?}");
}

#[test]
fn progid_with_friendly_resource_falls_back_to_shell() {
    let f = Fixture::new();
    progid(&f.env, false);
    set(&f.env, PROGID, "FriendlyTypeName", r"@C:\Windows\x.dll,-100");
    let op = flow(&f.env);
    assert!(!whole(&op, &f.env, PROGID));
}

#[test]
fn extension_key_is_offered_whole() {
    let f = Fixture::new();
    progid(&f.env, true);
    ext(&f.env);
    set(&f.env, &format!(r"{EXT}\OpenWithProgids"), PROGID, "");
    let op = flow(&f.env);
    assert!(whole(&op, &f.env, PROGID));
    let c = cand(&op, &id(&f.env, EXT));
    assert!(c.selected && c.blocks.is_empty() && c.group == Group::Handlers, "{c:?}");
}

#[test]
fn extension_with_content_type_gives_only_its_default() {
    let f = Fixture::new();
    progid(&f.env, true);
    ext(&f.env);
    set(&f.env, EXT, "Content Type", "text/x-notes");
    let op = flow(&f.env);
    assert!(!has(&op, &id(&f.env, EXT)));
    let c = cand(&op, &vid(&f.env, EXT));
    assert!(c.blocks.is_empty() && c.selected, "{c:?}");
}

#[test]
fn extension_named_by_other_root_gives_only_its_default() {
    let f = Fixture::new();
    let env = two_roots(&f);
    progid(&env, true);
    ext(&env);
    set_other(&env, EXT, "Other.File");
    let op = flow(&env);
    assert!(!has(&op, &id(&env, EXT)));
    assert!(has(&op, &vid(&env, EXT)));
}

#[test]
fn system_extension_is_never_offered() {
    let f = Fixture::new();
    progid(&f.env, true);
    ext(&f.env);
    set(&f.env, ".exe", "", PROGID);
    let op = flow(&f.env);
    assert!(!has(&op, &id(&f.env, ".exe")) && !has(&op, &vid(&f.env, ".exe")));
    let applied = ops::apply(&f.env, &op.id, &[id(&f.env, ".exe")]).unwrap();
    assert!(applied.items.is_empty() || applied.items.iter().all(|i| i.status == ItemStatus::Blocked), "{:?}", applied.items);
    assert!(registry::exists(&key(&f.env, ".exe")));
}

#[test]
fn extension_of_a_live_progid_is_blocked() {
    let f = Fixture::new();
    let env = two_roots(&f);
    progid(&env, true);
    ext(&env);
    set_other(&env, &format!(r"{PROGID}\shell\open\command"), &command_of(&env.folders.windows_dir.join(r"System32\notepad.exe")));
    let op = flow(&env);
    assert!(!has(&op, &id(&env, PROGID)) && !has(&op, &id(&env, EXT)) && !has(&op, &vid(&env, EXT)));
    let b = references::ext_problem(&env, &key(&env, EXT), true, &notes_dir(&env)).unwrap();
    assert_eq!(b.code, BlockCode::SharedWithOtherApp, "{b:?}");
}

#[test]
fn progid_and_extension_apply_and_restore_roundtrip() {
    for content_type in [false, true] {
        let f = Fixture::new();
        progid(&f.env, true);
        ext(&f.env);
        if content_type {
            set(&f.env, EXT, "Content Type", "text/x-notes");
        }
        let before = registry::capture(&f.env.classes[0]).unwrap();
        let ext_id = if content_type { vid(&f.env, EXT) } else { id(&f.env, EXT) };
        let ids = [id(&f.env, PROGID), ext_id.clone()];
        let (op, a) = applied(&f, &ids);
        for i in &ids {
            assert_eq!(a.items.iter().find(|x| &x.candidate_id == i).unwrap().status, ItemStatus::Removed, "{i}");
        }
        assert!(!registry::exists(&key(&f.env, PROGID)));
        assert_eq!(registry::exists(&key(&f.env, EXT)), content_type, "the extension key stays only when it holds other values");
        let r = ops::restore(&f.env, &op.id).unwrap();
        for i in &ids {
            assert_eq!(r.items.iter().find(|x| &x.candidate_id == i).unwrap().restore, Some(RestoreStatus::Restored), "{i}");
        }
        assert_eq!(registry::capture(&f.env.classes[0]).unwrap(), before, "content_type {content_type}");
    }
}

#[test]
fn extension_value_restore_into_a_missing_key_is_a_conflict() {
    let f = Fixture::new();
    progid(&f.env, true);
    ext(&f.env);
    set(&f.env, EXT, "Content Type", "text/x-notes");
    let want = vid(&f.env, EXT);
    let (op, _) = applied(&f, &[id(&f.env, PROGID), want.clone()]);
    registry::delete_key(&key(&f.env, EXT)).unwrap();
    let r = ops::restore(&f.env, &op.id).unwrap();
    let i = r.items.iter().find(|i| i.candidate_id == want).unwrap();
    assert_eq!(i.restore, Some(RestoreStatus::Conflict), "{i:?}");
    assert!(!registry::exists(&key(&f.env, EXT)));
}
