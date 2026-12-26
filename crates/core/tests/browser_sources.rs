//! Read-only browser associations, real ZIP streams and manager guards on disposable fixtures.
#![allow(clippy::disallowed_methods)]
mod common;
use common::Fixture;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use uni_core::browser::{self, Slot};
use uni_core::model::*;
use uni_core::sandbox::{self, FIXTURE_STORE_EXT as ID};
use uni_core::{ops, registry};
use winreg::enums::KEY_ALL_ACCESS;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const FF: &str = "notes@example.test";
const FF_REG: &str = r"Software\Mozilla\Firefox\Extensions";
const FF_FORCE: &str = r"Software\Policies\Mozilla\Firefox\Extensions\Install";
const CHROME: &str = r"Software\Google\Chrome\Extensions";
const CHROME_HOST: &str = r"Software\Google\Chrome\NativeMessagingHosts";
const FORCE: &str = r"Software\Policies\Google\Chrome\ExtensionInstallForcelist";

fn fixture() -> Fixture {
    let f = Fixture::new();
    sandbox::seed_browser(&f.env).unwrap();
    f
}

fn root(f: &Fixture, logical: &str) -> RegPath {
    f.env
        .browsers
        .roots
        .iter()
        .find(|r| r.logical == logical && r.slot == Slot::Hkcu)
        .unwrap()
        .key
        .clone()
}

fn put(key: &RegPath, name: &str, value: &str) {
    registry::set_string(
        &registry::create(key, KEY_ALL_ACCESS).unwrap(),
        name,
        value,
        false,
    )
    .unwrap();
}

fn write(path: &Path, data: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn profile(f: &Fixture, records: serde_json::Value) -> PathBuf {
    let root = f.env.folders.named["RoamingAppData"].join(r"Mozilla\Firefox");
    let dir = root.join(r"Profiles\fixture.default");
    write(
        &root.join("profiles.ini"),
        "[Profile0]\nName=Research\nIsRelative=1\nPath=Profiles/fixture.default\n",
    );
    write(
        &dir.join("extensions.json"),
        serde_json::json!({"addons":records}).to_string(),
    );
    dir
}

fn record(id: &str) -> serde_json::Value {
    serde_json::json!({"type":"extension","id":id,"version":"1.0","location":"app-profile","active":true})
}

fn archive(files: &[(&str, &[u8])], method: CompressionMethod) -> Vec<u8> {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        z.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn manifest(id: &str) -> String {
    serde_json::json!({"manifest_version":3,"name":"Notes XPI","version":"1.0","browser_specific_settings":{"gecko":{"id":id}}}).to_string()
}

fn xpi(data: impl AsRef<[u8]>) -> Vec<u8> {
    archive(
        &[("manifest.json", data.as_ref())],
        CompressionMethod::Deflated,
    )
}

fn ext<'a>(list: &'a BrowserList, browser: &str, id: &str) -> &'a ProfileExt {
    list.browsers
        .iter()
        .find(|b| b.key == browser)
        .unwrap()
        .profiles
        .iter()
        .flat_map(|p| &p.extensions)
        .find(|x| x.id == id)
        .unwrap()
}

fn firefox(f: &Fixture) -> XpiReport {
    ext(&browser::list_with(&f.env, false), "firefox", FF)
        .sources
        .xpi
        .clone()
        .unwrap()
}

#[test]
fn firefox_reads_only_the_root_manifest_of_a_known_profile_addon() {
    let f = fixture();
    let dir = profile(&f, serde_json::json!([record(FF)]));
    let file = dir.join("extensions").join(format!("{FF}.xpi"));
    let other = dir.join("extensions/other@example.test.xpi");
    let data = manifest(FF);
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        let bytes = archive(
            &[
                ("manifest.json", data.as_bytes()),
                ("payload.exe", b"never extract"),
            ],
            method,
        );
        write(&file, &bytes);
        write(&other, xpi(manifest("other@example.test")));
        let l = browser::list_with(&f.env, false);
        let b = l.browsers.iter().find(|b| b.key == "firefox").unwrap();
        assert_eq!(b.profiles[0].name, "Research");
        assert_eq!(b.profiles[0].extensions.len(), 1);
        let x = ext(&l, "firefox", FF);
        assert!(
            x.name.is_none(),
            "untrusted metadata never replaces browser facts"
        );
        let meta = x.sources.xpi.as_ref().unwrap();
        assert_eq!(meta.state, XpiState::Matched);
        assert_eq!(meta.name.as_deref(), Some("Notes XPI"));
        assert_eq!(meta.version.as_deref(), Some("1.0"));
        assert!(!l.entries.iter().any(|e| e.name == FF));
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert!(!dir.join("payload.exe").exists() && !dir.join("extensions/payload.exe").exists());
    }
    write(
        &file,
        xpi(
            r#"{"manifest_version":2,"name":"Legacy","version":"1.0","applications":{"gecko":{"id":"notes@example.test"}}}"#,
        ),
    );
    assert_eq!(firefox(&f).state, XpiState::Matched);
    write(
        &file,
        xpi(r#"{"manifest_version":2,"name":"Legacy","version":"1.0"}"#),
    );
    assert_eq!(firefox(&f).state, XpiState::Unverified);
    for text in [
        manifest("other@example.test"),
        manifest(FF).replace("1.0", "2.0"),
    ] {
        write(&file, xpi(text));
        let m = firefox(&f);
        assert_eq!(m.state, XpiState::Mismatch);
        assert!(m.name.is_none() && m.version.is_none());
    }
    let elevated = browser::list_with(&f.env, true);
    assert!(elevated.browsers.iter().all(|b| b.profiles.is_empty()));
}

#[test]
fn malformed_truncated_oversized_and_compressed_inputs_do_not_hide_the_profile() {
    let f = fixture();
    let dir = profile(&f, serde_json::json!([record(FF)]));
    let file = dir.join("extensions").join(format!("{FF}.xpi"));
    let data = manifest(FF);
    let valid = xpi(&data);
    let mut crc = archive(
        &[("manifest.json", data.as_bytes())],
        CompressionMethod::Stored,
    );
    let offset = crc.windows(9).position(|w| w == b"Notes XPI").unwrap();
    crc[offset] ^= 1;
    let mut forged = xpi(format!("{}{}", data, " ".repeat(512 * 1024)));
    let central = forged.windows(4).position(|b| b == b"PK\x01\x02").unwrap();
    for at in [22, central + 24] {
        forged[at..at + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
    }
    let mut many = valid.clone();
    let end = many.len() - 22;
    many[end + 8..end + 12].fill(0xff);
    let cases = [
        (b"not an archive".to_vec(), XpiState::Invalid),
        (valid[..valid.len() - 1].to_vec(), XpiState::Invalid),
        (xpi("{"), XpiState::Invalid),
        (xpi(r#"{"name":"only a name"}"#), XpiState::Invalid),
        (crc, XpiState::Invalid),
        (forged, XpiState::Invalid),
        (many, XpiState::TooLarge),
        (
            xpi(format!("{}{}", data, " ".repeat(512 * 1024))),
            XpiState::TooLarge,
        ),
        (
            archive(
                &[("nested/manifest.json", data.as_bytes())],
                CompressionMethod::Deflated,
            ),
            XpiState::Invalid,
        ),
        (
            archive(
                &[
                    ("manifest.json", data.as_bytes()),
                    ("MANIFEST.JSON", data.as_bytes()),
                ],
                CompressionMethod::Stored,
            ),
            XpiState::Invalid,
        ),
        (
            archive(
                &[("manifest.json", data.as_bytes()), ("../escape", b"skip")],
                CompressionMethod::Stored,
            ),
            XpiState::Unsafe,
        ),
    ];
    for (i, (bytes, state)) in cases.iter().enumerate() {
        write(&file, bytes);
        let m = firefox(&f);
        assert_eq!(m.state, *state, "case {i}");
        assert!(m.name.is_none());
    }
    fs::File::create(&file)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(firefox(&f).state, XpiState::TooLarge);
    write(&file, &valid);
    fs::hard_link(&file, dir.join("second")).unwrap();
    assert_eq!(firefox(&f).state, XpiState::Unsafe);
    assert!(!dir.join("escape").exists());
}

#[test]
fn profile_junctions_device_names_and_batch_limits_fail_closed() {
    let f = fixture();
    let mut records: Vec<_> = (0..129)
        .map(|i| record(&format!("x{i}@example.test")))
        .collect();
    for id in ["../other", "C:\\other", "NUL", "COM3.file", FF] {
        records.insert(0, record(id));
    }
    let dir = profile(&f, serde_json::Value::Array(records));
    let other = uni_core::paths::canonical(f.second_dir())
        .unwrap()
        .join("elsewhere");
    write(&other.join(format!("{FF}.xpi")), xpi(manifest(FF)));
    uni_core::paths::make_junction(&dir.join("extensions"), &other).unwrap();
    let view = browser::list_with(&f.env, false);
    for id in ["../other", "C:\\other", "NUL", "COM3.file", FF] {
        assert_eq!(
            ext(&view, "firefox", id)
                .sources
                .xpi
                .as_ref()
                .unwrap()
                .state,
            XpiState::Unsafe
        );
    }
    assert_eq!(
        ext(&view, "firefox", "x128@example.test")
            .sources
            .xpi
            .as_ref()
            .unwrap()
            .state,
        XpiState::Limit
    );
}

fn seen(e: &BrowserEntry) -> SeenEntry {
    SeenEntry {
        id: e.id.clone(),
        seen: e.seen.clone(),
    }
}

fn install_registration(f: &Fixture) -> RegPath {
    let path = sandbox::notes_dir(&f.env).join("ext.crx");
    write(&path, b"stand-in");
    let key = root(f, CHROME).child(ID);
    put(&key, "path", &path.display().to_string());
    key
}

#[test]
fn conflicting_preference_files_and_duplicate_addons_never_offer_a_page() {
    let f = fixture();
    let chrome = f.env.folders.named["LocalAppData"].join(r"Google\Chrome\User Data\Default");
    let other = serde_json::json!({"extensions":{"settings":{(ID):{"location":1,"manifest":{"version":"2"}}}}});
    write(&chrome.join("Preferences"), other.to_string());
    profile(&f, serde_json::json!([record(FF), record(FF)]));
    let l = browser::list_with(&f.env, false);
    assert!(ext(&l, "chrome", ID).sources.ambiguous);
    assert!(ext(&l, "firefox", FF).sources.ambiguous);
    assert!(browser::page_launch(&f.env, "chrome", "Default", ID).is_err());
}

#[test]
fn the_page_must_still_belong_to_an_unmanaged_profile_extension() {
    let f = fixture();
    assert!(browser::page_launch(&f.env, "chrome", "Default", ID).is_ok());
    let absent = "jjjjjjjjjjjjjjjjjjjjjjjjjjjjjjjj";
    assert!(browser::valid_chromium_id(absent));
    assert!(browser::page_launch(&f.env, "chrome", "Default", absent).is_err());
    let policy = root(&f, FORCE);
    put(&policy, "1", ID);
    let before = registry::capture(&policy).unwrap();
    assert!(browser::page_launch(&f.env, "chrome", "Default", ID).is_err());
    assert_eq!(registry::capture(&policy).unwrap(), before);
}

#[test]
fn check_a_set_of_registrations_against_the_same_read_only_snapshot() {
    let f = fixture();
    let base = root(&f, CHROME);
    let ids: Vec<_> = (0..24)
        .map(|i| {
            format!(
                "{}{}{}",
                "j".repeat(30),
                (b'a' + (i / 16)) as char,
                (b'a' + i % 16) as char
            )
        })
        .collect();
    for id in &ids {
        registry::create(&base.child(id), KEY_ALL_ACCESS).unwrap();
    }
    let entries: Vec<_> = browser::list_with(&f.env, true)
        .entries
        .iter()
        .filter(|e| ids.contains(&e.name))
        .map(seen)
        .collect();
    assert_eq!(entries.len(), ids.len());
    let start = std::time::Instant::now();
    let routed = browser::deletable_items(&f.env, &entries).unwrap();
    eprintln!(
        "scope check: {} entries in {:?}",
        routed.len(),
        start.elapsed()
    );
    assert_eq!(routed.len(), ids.len());
    assert!(
        routed
            .iter()
            .all(|f| f.entry.scope == Scope::User && f.entry.deletable)
    );
    assert!(routed.iter().zip(&entries).all(|(f, e)| f.entry.id == e.id));
    assert!(browser::deletable_items(&f.env, &vec![entries[0].clone(); 201]).is_err());
    let mut stale = entries;
    stale[23].seen = "0".repeat(64);
    assert!(browser::deletable_items(&f.env, &stale).is_err());
}

#[test]
fn one_browser_profile_connects_to_its_host_owner_and_policy_only() {
    let f = fixture();
    install_registration(&f);
    let manifest = sandbox::notes_dir(&f.env).join("bridge.json");
    write(&manifest,serde_json::json!({"path":"native.exe","allowed_origins":[format!("chrome-extension://{ID}/")],"allowed_extensions":[FF]}).to_string());
    put(
        &root(&f, CHROME_HOST).child("org.notes.bridge"),
        "",
        &manifest.display().to_string(),
    );
    let policy = root(&f, FORCE);
    put(
        &policy,
        "2",
        &format!("{ID};https://example.invalid/update"),
    );
    put(
        &root(
            &f,
            r"Software\Policies\Microsoft\Edge\ExtensionInstallForcelist",
        ),
        "7",
        ID,
    );
    let before = registry::capture(&policy).unwrap();
    let l = browser::list_with(&f.env, false);
    let links = &ext(&l, "chrome", ID).sources;
    assert_eq!(links.registrations.len(), 1);
    assert_eq!(links.policies.len(), 1);
    assert!(links.policies[0].contains("Chrome") && links.policies[0].ends_with("2"));
    assert_eq!(links.hosts.len(), 1);
    assert!(links.hosts[0].contains("org.notes.bridge"));
    assert_eq!(links.owners.len(), 1);
    assert!(links.owners[0].contains("Notes"));
    assert!(!links.ambiguous);
    assert_eq!(
        ext(&l, "chrome", sandbox::FIXTURE_EXTERNAL_EXT).sources,
        ExtensionSources::default()
    );
    for e in l
        .entries
        .iter()
        .filter(|e| e.name == ID || e.kind == "force" || e.name == "org.notes.bridge")
    {
        assert!(
            !e.deletable && e.blocks.iter().any(|b| b.code == BlockCode::BrowserPolicy),
            "{e:?}"
        );
        assert!(ops::begin_browser(&f.env, &[seen(e)]).is_err());
    }
    assert_eq!(registry::capture(&policy).unwrap(), before);
}

#[test]
fn firefox_links_only_equal_registration_paths_without_reading_a_policy_file() {
    let f = fixture();
    let dir = profile(&f, serde_json::json!([record(FF)]));
    let remote = dir.join("policy-only.xpi");
    write(&remote, xpi(manifest(FF)));
    let policy = root(&f, FF_FORCE);
    put(&policy, "1", &remote.display().to_string());
    let l = browser::list_with(&f.env, false);
    let links = &ext(&l, "firefox", FF).sources;
    assert!(links.xpi.is_none() && links.policies.is_empty());
    let reg = root(&f, FF_REG);
    put(&reg, FF, &remote.display().to_string());
    let host = dir.join("native.json");
    write(
        &host,
        serde_json::json!({"path":"ff.exe","allowed_extensions":[FF]}).to_string(),
    );
    put(
        &root(&f, r"Software\Mozilla\NativeMessagingHosts").child("org.notes"),
        "",
        &host.display().to_string(),
    );
    let view = browser::list_with(&f.env, false);
    let links = &ext(&view, "firefox", FF).sources;
    assert_eq!(
        (
            links.registrations.len(),
            links.policies.len(),
            links.hosts.len()
        ),
        (1, 1, 1)
    );
    assert!(links.xpi.is_none());
    assert!(
        !view
            .entries
            .iter()
            .find(|e| e.name == FF)
            .unwrap()
            .deletable
    );
}

#[test]
fn a_truncated_policy_list_cannot_authorise_a_registration_change() {
    let f = fixture();
    install_registration(&f);
    let policy = registry::create(&root(&f, FORCE), KEY_ALL_ACCESS).unwrap();
    for n in 0..=5000 {
        registry::set_string(&policy, &format!("note-{n}"), "", false).unwrap();
    }
    let l = browser::list_with(&f.env, false);
    assert!(!l.unread.is_empty());
    let e = l.entries.iter().find(|e| e.name == ID).unwrap();
    assert!(!e.deletable);
    assert!(!browser::read_entry(&f.env, &e.id).unwrap().deletable);
    assert!(ops::begin_browser(&f.env, &[seen(e)]).is_err());
}

#[test]
fn a_new_policy_stops_a_previously_reviewed_manager_plan_and_rescan() {
    let f = fixture();
    let key = install_registration(&f);
    let l = browser::list_with(&f.env, false);
    let e = l.entries.iter().find(|e| e.name == ID).unwrap();
    assert!(e.deletable);
    let old = ops::begin_browser(&f.env, &[seen(e)]).unwrap();
    let review = ops::begin_browser(&f.env, &[seen(e)]).unwrap();
    put(&root(&f, FORCE), "1", ID);
    let before = registry::capture(&key).unwrap();
    let op = ops::apply(&f.env, &old.id, std::slice::from_ref(&e.id)).unwrap();
    assert_eq!(op.items[0].status, ItemStatus::Blocked);
    let refreshed = ops::scan_leftovers(&f.env, &review.id).unwrap();
    assert_eq!(refreshed.plan.unwrap().candidates[0].tier, Tier::Blocked);
    assert_eq!(registry::capture(&key).unwrap(), before);
}

#[test]
fn ambiguous_folders_and_enterprise_management_produce_reports() {
    let f = fixture();
    install_registration(&f);
    let other = f.env.uninstall_roots[0].child("OtherOwner");
    put(&other, "DisplayName", "Another App");
    put(&other, "UninstallString", "cmd.exe /c exit 0");
    put(
        &other,
        "InstallLocation",
        &sandbox::notes_dir(&f.env).display().to_string(),
    );
    let view = browser::list_with(&f.env, false);
    let links = &ext(&view, "chrome", ID).sources;
    assert!(links.ambiguous && links.owners.len() == 2, "{links:?}");
    let e = view.entries.iter().find(|e| e.name == ID).unwrap();
    assert!(e.owner.is_none() && !e.deletable);
    assert!(ops::begin_browser(&f.env, &[seen(e)]).is_err());
    put(
        f.env.browsers.managed.domain.as_ref().unwrap(),
        "Domain",
        "corp.example",
    );
    let view = browser::list_with(&f.env, false);
    assert!(ext(&view, "chrome", ID).sources.managed);
    assert!(view.entries.iter().all(|e| !e.deletable));
}
