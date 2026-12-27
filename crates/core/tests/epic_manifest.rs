//! All buffers are invented. The drive letter and library never need to exist.
use serde_json::{Value, json};
use uni_core::launcher::epic::{
    Budget,
    Reason::{self, Corrupt, Limit, Unsupported},
    Record, Rejection,
};

fn game() -> Value {
    json!({
        "FormatVersion": 0, "bIsApplication": true, "bIsExecutable": true,
        "bIsIncompleteInstall": false, "bNeedsValidation": false,
        "AppCategories": ["public", "games", "applications"],
        "AppName": "Game01", "MainGameAppName": "Game01",
        "CatalogNamespace": "Sample", "CatalogItemId": "a".repeat(32),
        "DisplayName": "Fictional Game", "AppVersionString": "1",
        "InstallLocation": r"Q:\FictionalLibrary\Game01"
    })
}

fn full(incomplete: bool) -> Value {
    let mut row = game();
    let extras = json!({
        "LaunchCommand": "", "LaunchExecutable": "inert", "ManifestLocation": "ignored",
        "BuildLabel": "demo", "FullAppName": "opaque", "InstallationGuid": "irrelevant",
        "InstallSessionId": "DUMMY_PRIVATE", "HostInstallationGuid": "none",
        "StagingLocation": "ignored", "TechnicalType": "public,games,applications",
        "VaultThumbnailUrl": "", "VaultTitleText": "", "MainWindowProcessName": "",
        "MandatoryAppFolderName": "fiction", "OwnershipToken": "DUMMY_PRIVATE",
        "bIsManaged": false, "bRequiresAuth": true, "bCanRunOffline": true,
        "BaseURLs": ["a","b","c","d","e"], "ChunkDbs": [], "CompatibleApps": [],
        "InstallTags": [], "InstallComponents": [], "PrereqIds": [], "ProcessNames": [],
        "InstallSize": 20_000_000_000u64
    });
    row.as_object_mut()
        .unwrap()
        .extend(extras.as_object().unwrap().clone());
    if incomplete {
        row["bAllowMultipleInstances"] = json!(false);
        row["bIsIncompleteInstall"] = json!(true);
        row["AppVersionString"] = json!("++Game+Release-5-Windows");
        row["TechnicalType"] = json!("games,applications");
        row["AppCategories"] = json!(["games", "applications"]);
        row["LaunchCommand"] = json!("DUMMY_PRIVATE");
    }
    row
}

fn read(value: &Value) -> Result<Record, Rejection> {
    Budget::default().parse(7, value.to_string().as_bytes())
}

fn rejects(bytes: &[u8], reason: Reason) {
    assert_eq!(
        Budget::default().parse(7, bytes).err(),
        Some(Rejection { source: 7, reason })
    );
}

fn bad_field(key: &str, value: Value, reason: Reason) {
    let mut row = game();
    row[key] = value;
    rejects(row.to_string().as_bytes(), reason);
}

#[test]
fn both_published_shapes_keep_only_the_report_fields() {
    for incomplete in [true, false] {
        let row = full(incomplete);
        assert_eq!(
            row.as_object().unwrap().len(),
            if incomplete { 40 } else { 39 }
        );
        let record = read(&row).unwrap();
        assert_eq!(record.source, 7);
        assert_eq!(record.title, "Fictional Game");
        assert_eq!(record.version, row["AppVersionString"]);
        assert_eq!(record.incomplete, incomplete);
        let mut minimal = game();
        for (key, value) in minimal.as_object_mut().unwrap() {
            *value = row[key.as_str()].clone();
        }
        assert!(
            record == read(&minimal).unwrap(),
            "discarded fields changed the record"
        );
    }
    let mut pending = game();
    pending["bNeedsValidation"] = json!(true);
    assert!(read(&pending).unwrap().incomplete);
}

#[test]
fn required_types_and_identity_are_exact() {
    for key in game().as_object().unwrap().keys() {
        let mut row = game();
        row.as_object_mut().unwrap().remove(key);
        rejects(row.to_string().as_bytes(), Corrupt);
    }
    for key in full(true).as_object().unwrap().keys() {
        bad_field(key, Value::Null, Corrupt);
    }
    for (key, value) in [
        ("FormatVersion", json!(0.0)),
        ("InstallSize", json!(-1)),
        ("bIsApplication", json!(1)),
        ("AppCategories", json!(["games", 1])),
        ("AppName", json!("")),
        ("CatalogNamespace", json!("-")),
        ("CatalogItemId", json!("a".repeat(31))),
        ("CatalogItemId", json!("a".repeat(33))),
        ("CatalogItemId", json!("z".repeat(32))),
        ("MainGameAppName", json!("name.ext")),
    ] {
        bad_field(key, value, Corrupt);
    }
}

#[test]
fn other_formats_and_non_games_remain_unsupported() {
    for (key, value) in [
        ("FormatVersion", json!(1)),
        ("bIsApplication", json!(false)),
        ("bIsExecutable", json!(false)),
        ("AppCategories", json!(["games", "dlc"])),
        ("MainGameAppName", json!("Other")),
        ("UnknownPrivate", json!("DUMMY_PRIVATE")),
        ("appname", json!("Game01")),
    ] {
        bad_field(key, value, Unsupported);
    }
}

#[test]
fn duplicates_do_not_overwrite_values_even_when_escaped_or_discarded() {
    let row = full(false).to_string();
    for extra in [
        r#""AppName":"Other""#,
        r#""\u0041ppName":"Game01""#,
        r#""LaunchCommand":"DUMMY_PRIVATE""#,
        r#""Format\u0056ersion":0"#,
    ] {
        let duplicate = format!("{{{extra},{}", &row[1..]);
        rejects(duplicate.as_bytes(), Corrupt);
    }
}

#[test]
fn encoding_trailing_data_and_nuls_are_checked_before_use() {
    let row = game().to_string();
    let bom = b"\xef\xbb\xbf";
    assert!(
        Budget::default()
            .parse(1, &[bom, row.as_bytes()].concat())
            .is_ok()
    );
    rejects(&[bom, bom, row.as_bytes()].concat(), Corrupt);
    for prefix in [b"\xff\xfe".as_slice(), b"\xfe\xff", b"\x00\x00\xfe\xff"] {
        rejects(&[prefix, row.as_bytes()].concat(), Unsupported);
    }
    for bad in [
        b"".as_slice(),
        b"\xff",
        b"[]",
        b"{",
        b"null",
        b"{\0}",
        b"{}{}",
    ] {
        rejects(bad, Corrupt);
    }
    rejects(format!("{row}{row}").as_bytes(), Corrupt);
    bad_field("LaunchCommand", json!("hidden\0value"), Corrupt);
    bad_field("BaseURLs", json!(["hidden\0value"]), Corrupt);
    bad_field("name\0", json!(1), Corrupt);
}

#[test]
fn depth_and_array_limits_apply_even_to_discarded_fields() {
    let mut row = game();
    row["BaseURLs"] = json!(vec![r#"escaped "\"[[[{{{"#; 32]);
    assert!(read(&row).is_ok());
    bad_field("BaseURLs", json!(vec!["inert"; 33]), Limit);
    bad_field("BaseURLs", json!([["x"]]), Limit);
    bad_field("BuildLabel", json!({"value":{"nested":"x"}}), Limit);
    rejects("[".repeat(16_384).as_bytes(), Limit);
}

#[test]
fn decoded_utf8_lengths_are_bytes_and_inclusive() {
    let mut row = game();
    row["DisplayName"] = json!("Я".repeat(64));
    row["AppVersionString"] = json!("1".repeat(128));
    for key in ["AppName", "MainGameAppName", "CatalogNamespace"] {
        row[key] = json!("x".repeat(64));
        bad_field(key, json!("x".repeat(65)), Limit);
    }
    row["LaunchCommand"] = json!("x".repeat(1024));
    row["BaseURLs"] = json!(["Я".repeat(512)]);
    assert!(read(&row).is_ok());
    bad_field("DisplayName", json!(format!("{}a", "Я".repeat(64))), Limit);
    bad_field("AppVersionString", json!("1".repeat(129)), Limit);
    bad_field("LaunchCommand", json!("x".repeat(1025)), Limit);
    bad_field("BaseURLs", json!(["x".repeat(1025)]), Limit);
}

#[test]
fn display_fields_cannot_carry_paths_links_or_commands() {
    for key in ["DisplayName", "AppVersionString"] {
        for bad in [
            "",
            " ",
            "name\n",
            "a\u{202e}b",
            "cmd /c x",
            "powershell -file x",
            "cmd echo",
            "Bearer 123",
            "1.example.invalid",
            "fake1.exe",
            r"Q:\DUMMY_PRIVATE",
            "https://example.invalid",
            "<tag>",
            "x\0y",
        ] {
            bad_field(key, json!(bad), Corrupt);
        }
    }
}

#[test]
fn only_a_plain_drive_location_is_retained_without_a_probe() {
    for value in [
        "",
        ".",
        "game",
        r"Q:game",
        r"Q:\",
        r"\\server\games\a",
        r"\\?\Q:\a",
        r"\\.\pipe\demo",
        r"Q:\a\..\b",
        r"Q:\a/./b",
        r"Q:\\a",
        r"Q:\a:b",
        r"Q:\a.",
        r"Q:\nul.txt",
        r"Q:\NUL .txt",
        r"Q:\COM¹",
        r"Q:\CONOUT$",
        r"Q:\*",
        "Q:\\a\0b",
    ] {
        bad_field("InstallLocation", json!(value), Corrupt);
    }
    let mut row = game();
    row["AppVersionString"] = json!("v1.2.3");
    row["InstallLocation"] = json!(format!("Q:\\{}", "x".repeat(255)));
    assert!(read(&row).is_ok());
    bad_field(
        "InstallLocation",
        json!(format!("Q:\\{}", "x".repeat(256))),
        Corrupt,
    );
    let at_limit = format!("Q:\\{}x", ("x".repeat(254) + "\\").repeat(4));
    assert_eq!(at_limit.len(), 1024);
    row["InstallLocation"] = json!(at_limit);
    assert!(read(&row).is_ok());
    bad_field("InstallLocation", json!(format!("{at_limit}a")), Limit);
}

fn padded(size: usize) -> Vec<u8> {
    let mut bytes = game().to_string().into_bytes();
    bytes.resize(size, b' ');
    bytes
}

#[test]
fn file_and_request_limits_count_repeated_records_and_failures() {
    let mut bytes = padded(16_384 - 3);
    bytes.splice(..0, *b"\xef\xbb\xbf");
    assert!(Budget::default().parse(1, &bytes).is_ok());
    bytes.push(b' ');
    rejects(&bytes, Limit);
    for (count, size) in [(512, 2048), (512, 8192), (256, 16384)] {
        let mut budget = Budget::default();
        let data = padded(size);
        for source in 1..=count {
            assert_eq!(budget.parse(source, &data).unwrap().source, source);
        }
        assert_eq!(
            budget.parse(700, b"x").err(),
            Some(Rejection {
                source: 700,
                reason: Limit
            })
        );
    }
    let mut budget = Budget::default();
    for _ in 0..512 {
        assert_eq!(budget.parse(1, b"").err().unwrap().reason, Corrupt);
    }
    assert_eq!(budget.parse(1, &padded(2048)).err().unwrap().reason, Limit);
}

#[test]
fn damaged_records_are_charged_and_one_extra_byte_is_refused() {
    let mut budget = Budget::default();
    let invalid = vec![0xff; 16_384];
    for _ in 0..255 {
        assert_eq!(budget.parse(3, &invalid).err().unwrap().reason, Corrupt);
    }
    assert!(budget.parse(4, &padded(16_383)).is_ok());
    assert_eq!(budget.parse(5, b"{}").err().unwrap().reason, Limit);
    assert_eq!(budget.parse(6, &padded(2048)).err().unwrap().reason, Limit);
}
