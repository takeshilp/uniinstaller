fn main() {
    // Read one JSON value, without running JavaScript or incorporating the rest of the UI into native dialogs.
    println!("cargo:rerun-if-changed=../ui/strings.js");
    let (_, source) = include_str!("../ui/strings.js").split_once("export const nativeStartup = ").expect("missing nativeStartup in ui/strings.js");
    let messages = serde_json::Deserializer::from_str(source)
        .into_iter::<std::collections::BTreeMap<String, String>>()
        .next()
        .expect("empty nativeStartup")
        .expect("nativeStartup must be a JSON object of strings");
    for (key, text) in messages {
        assert!(key.bytes().all(|c| c.is_ascii_uppercase() || c == b'_') && !text.trim().is_empty() && !text.contains(['\n', '\r', '\0']), "invalid nativeStartup entry {key}");
        println!("cargo:rustc-env=UNI_STARTUP_{key}={text}");
    }
    tauri_build::build()
}
