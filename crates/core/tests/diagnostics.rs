//! An isolated inventory, two disposable stores and a real file write. No native program is started.
mod common;
use common::{Fixture, snapshot};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use uni_core::{
    diagnostics::{self, Report},
    env::Env,
    model::Operation,
    ops, paths, registry, sandbox,
    store::Other,
};
use winreg::enums::KEY_ALL_ACCESS;

const SECRET: &str = "CANARY_Секрет_42";
const BUILD: [u32; 3] = [0, 15, 0];

fn preview(env: &Env, other: &Other) -> Report {
    diagnostics::inventory(env)
        .preview(env, other, BUILD, 26100, &AtomicBool::new(false))
        .unwrap()
}

fn hostile(env: &Env, id: &str, secret: &str) {
    let path = format!(r"C:\Users\{secret}\AppData\Private\app.exe");
    let attack = format!("{secret} </pre><img src=x> \"\r\n=cmd /c {path}\u{202e}");
    let mut op: Value = serde_json::from_str(include_str!("fixtures/manifest-0.1.1.json")).unwrap();
    op["id"] = json!(id);
    op["createdMs"] = json!(998877665544u64);
    op["app"]["id"] = json!(secret);
    for field in [
        "displayName",
        "displayVersion",
        "publisher",
        "keyName",
        "uninstallString",
        "quietUninstallString",
    ] {
        op["app"][field] = json!(attack);
    }
    op["app"]["installLocation"] = json!(path);
    op["launch"]["exe"] = json!(path);
    op["launch"]["raw"] = json!(attack);
    op["launch"]["args"] = json!(attack);
    op["native"]["launchError"] = json!(attack);
    op["native"]["exitCode"] = json!(987654321);
    op["status"] = json!("failed");
    op["statusDetail"] = json!(attack);
    op["items"][0]["regBackup"]["val"]["name"] = json!(secret);
    op["items"][0]["regBackup"]["val"]["data"] = json!(secret.as_bytes());
    op["items"][0]["target"]["name"] = json!(attack);
    op["items"][1]["quarantine"] = json!(path);
    op["items"][1]["detail"] = json!(attack);
    op["items"][1]["status"] = json!("locked");
    op[secret] = json!({ "timestamp": attack, "code": secret });
    let parsed: Operation = serde_json::from_value(op.clone()).unwrap();
    ops::save(env, &parsed).unwrap();
    // A real manifest can have unknown keys added by a later producer.
    let manifest = env
        .data_dir
        .join("operations")
        .join(id)
        .join("manifest.json");
    fs::write(manifest, serde_json::to_string(&op).unwrap()).unwrap();
    assert_eq!(ops::load(env, id).unwrap().app.id, secret);

    let upgrades = env.data_dir.join("upgrades");
    fs::create_dir_all(&upgrades).unwrap();
    let up = json!({
        "schema": 1, "id": "up-453123", "appId": secret, "name": attack, "wingetId": secret,
        "fromVersion": secret, "toVersion": attack, "startedMs": 998877665544u64,
        "run": op["native"], "status": "failed"
    });
    fs::write(upgrades.join("up-453123.json"), up.to_string()).unwrap();
}

fn inventory_entry(f: &Fixture, secret: &str) {
    let k = registry::create(
        &f.env.uninstall_roots[0].child("private-diagnostic"),
        KEY_ALL_ACCESS,
    )
    .unwrap();
    for field in [
        "DisplayName",
        "DisplayVersion",
        "Publisher",
        "UninstallString",
        "DisplayIcon",
    ] {
        registry::set_string(&k, field, secret, false).unwrap();
    }
}

#[test]
fn preview_and_file_are_identical_and_independent_of_all_untrusted_text_and_metadata() {
    let f = Fixture::new();
    sandbox::seed_packages(&f.env).unwrap();
    inventory_entry(&f, SECRET);
    hostile(&f.env, "op-763112", SECRET);
    let mut protected = f.env.clone();
    protected.data_dir = f.root.join(SECRET);
    protected.protected = true;
    hostile(&protected, "op-666333", SECRET);
    let other = Other {
        env: Some(protected),
        protected: true,
    };
    let before = snapshot(&f);
    let report = preview(&f.env, &other);
    assert_eq!(snapshot(&f), before);
    assert!(!paths::present(&f.env.data_dir.join("snapshots")));
    assert!(!paths::present(&f.env.data_dir.join("reports")));
    let mut doc: Value = serde_json::from_str(report.text()).unwrap();
    // A new field must be reviewed even if its value does not contain one of the test canaries.
    let keys = |object: &Value| {
        let mut names: Vec<_> = object.as_object().unwrap().keys().cloned().collect();
        names.sort();
        names
    };
    assert_eq!(
        keys(&doc),
        [
            "build",
            "durationsMs",
            "errorCodes",
            "history",
            "schema",
            "sources"
        ]
    );
    assert_eq!(
        keys(&doc["build"]),
        ["architecture", "debug", "sandbox", "version", "windows"]
    );
    assert_eq!(keys(&doc["durationsMs"]), ["history", "inventory"]);
    assert_eq!(
        keys(&doc["sources"]),
        [
            "chocolatey",
            "machine32",
            "machine64",
            "scoopGlobal",
            "scoopUser",
            "store",
            "user"
        ]
    );
    for source in doc["sources"].as_object().unwrap().values() {
        assert_eq!(keys(source), ["count", "status"]);
        assert!(source["count"].is_null() || source["count"].is_u64());
    }
    assert_eq!(doc["schema"], 1);
    assert_eq!(doc["build"]["version"], "0.15.0");
    assert_eq!(doc["build"]["windows"], 26100);
    assert!(doc["durationsMs"]["inventory"].is_u64() && doc["durationsMs"]["history"].is_u64());
    assert_eq!(
        doc["sources"]["store"],
        json!({ "status": "complete", "count": 1 })
    );
    assert_eq!(
        doc["history"],
        json!({
            "user": "complete", "protected": "complete", "operations": 2, "items": 4,
            "broken": 0, "states": { "failed": 2 }, "upgrades": { "failed": 1 }
        })
    );
    assert_eq!(doc["errorCodes"]["OPERATION_FAILED"], 2);
    assert_eq!(doc["errorCodes"]["LAUNCH_FAILED"], 2);
    assert_eq!(doc["errorCodes"]["ITEM_LOCKED"], 2);
    assert_eq!(doc["errorCodes"]["UPGRADE_FAILED"], 1);
    for forbidden in [
        SECRET,
        &f.tag,
        "998877665544",
        "987654321",
        "op-763112",
        "op-666333",
        "up-453123",
        "Sandbox",
        "sbxtest3d8bbw",
        "Users",
        "AppData",
        "HKCU",
        "cmd",
        "<img",
        "regBackup",
        "quarantine",
        "statusDetail",
        "exitCode",
        "launchError",
        "backupBytes",
        "appId",
        "publisher",
        "identity",
        r"\",
    ] {
        assert!(!report.text().contains(forbidden), "{forbidden}");
    }
    let ipc: String = serde_json::from_value(serde_json::to_value(&report).unwrap()).unwrap();
    assert_eq!(ipc, report.text());
    inventory_entry(&f, "Different");
    hostile(&f.env, "op-763112", "Different");
    let mut later: Value = serde_json::from_str(preview(&f.env, &other).text()).unwrap();
    for d in [&mut doc, &mut later] {
        d.as_object_mut().unwrap().remove("durationsMs");
    }
    assert_eq!(doc, later);

    let out = f.root.join("out");
    fs::create_dir(&out).unwrap();
    let first = report.save(&out).unwrap();
    assert_eq!(first, out.join("uniinstaller-diagnostics.json"));
    assert_eq!(fs::read(&first).unwrap(), ipc.as_bytes());
    assert!(
        !first
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains(SECRET)
    );
    fs::write(&first, "keep me").unwrap();
    let second = report.save(&out).unwrap();
    assert_eq!(second, out.join("uniinstaller-diagnostics-2.json"));
    assert_eq!(fs::read_to_string(first).unwrap(), "keep me");
    assert_eq!(fs::read_to_string(second).unwrap(), ipc);
    assert_eq!(fs::read_dir(out).unwrap().count(), 2);
}

#[test]
fn a_broken_record_and_unreadable_sources_get_fixed_codes_without_raw_errors() {
    let f = Fixture::new();
    let mut own = f.env.clone();
    own.packages = None;
    let broken = own.data_dir.join("operations").join("op-12121212");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("manifest.json"), SECRET).unwrap();
    let bad = registry::create(&own.uninstall_roots[0].child(SECRET), KEY_ALL_ACCESS).unwrap();
    registry::set_dword(&bad, "DisplayName", 1).unwrap();
    let other = Other {
        env: None,
        protected: true,
    };
    let report = preview(&own, &other);
    let doc: Value = serde_json::from_str(report.text()).unwrap();
    assert_eq!(
        doc["sources"]["store"],
        json!({ "status": "unavailable", "count": null })
    );
    assert_eq!(doc["sources"]["user"]["status"], "partial");
    assert_eq!(doc["history"]["user"], "partial");
    assert_eq!(doc["history"]["protected"], "unavailable");
    assert_eq!(doc["history"]["broken"], 1);
    for key in [
        "HISTORY_UNAVAILABLE",
        "SOURCE_PARTIAL",
        "MANIFEST_UNREADABLE",
        "SOURCE_UNAVAILABLE",
    ] {
        assert!(doc["errorCodes"][key].as_u64().unwrap() >= 1, "{key}");
    }
    for text in [
        SECRET,
        "op-12121212",
        "manifest.json",
        "other store",
        "expected value",
    ] {
        assert!(!report.text().contains(text));
    }
}

#[test]
fn cancelled_read_never_yields_a_preview_and_the_writer_requires_a_local_plain_folder() {
    let f = Fixture::new();
    let other = Other {
        env: None,
        protected: true,
    };
    assert!(
        diagnostics::inventory(&f.env)
            .preview(&f.env, &other, BUILD, 0, &AtomicBool::new(true))
            .is_err()
    );
    let report = preview(&f.env, &other);
    for dir in [Path::new("relative"), Path::new(r"\\server\reports")] {
        assert_eq!(report.save(dir).unwrap_err().0, diagnostics::FOLDER);
    }
    let missing = f.root.join(SECRET);
    assert_eq!(report.save(&missing).unwrap_err().0, diagnostics::WRITE);
    assert!(!paths::present(&missing));
}

#[test]
fn occupied_temporary_and_report_names_are_never_reused_even_at_the_limit() {
    let f = Fixture::new();
    let other = Other {
        env: None,
        protected: true,
    };
    let report = preview(&f.env, &other);
    let out = f.root.join("occupied");
    fs::create_dir(&out).unwrap();
    for n in 1..100 {
        let suffix = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        fs::write(
            out.join(format!("uniinstaller-diagnostics{suffix}.tmp")),
            SECRET,
        )
        .unwrap();
    }
    let last = out.join("uniinstaller-diagnostics-100.json");
    assert_eq!(report.save(&out).unwrap(), last);
    assert_eq!(fs::read_to_string(&last).unwrap(), report.text());
    fs::write(&last, SECRET).unwrap();
    assert_eq!(report.save(&out).unwrap_err().0, diagnostics::EXISTS);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 100);
    for entry in fs::read_dir(&out).unwrap() {
        assert_eq!(fs::read_to_string(entry.unwrap().path()).unwrap(), SECRET);
    }
}
