use std::{env, path::PathBuf, process::Command};

fn build_shell_menu() {
    // The classic handler runs inside the x64 shell. Never register the wrong architecture.
    assert_eq!(
        env::var("TARGET").unwrap(),
        "x86_64-pc-windows-msvc",
        "the Explorer menu requires x64 MSVC"
    );
    for path in [
        "shell/menu.cpp",
        "shell/menu.def",
        "shell/menu.rc",
        "shell/menu_test.cpp",
        "icons/icon.ico",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let cl = cc::Build::new()
        .cpp(true)
        .cargo_metadata(false)
        .get_compiler();
    let run = |cmd: &mut Command| {
        cmd.current_dir("shell");
        cmd.envs(cl.get_envs());
        let status = cmd
            .status()
            .expect("MSVC and Windows SDK required for the Explorer menu");
        assert!(
            status.success(),
            "Explorer menu build failed ({:?}, {status})",
            cmd.get_program()
        );
    };
    let res = out.join("menu.res");
    run(Command::new("rc.exe")
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg("menu.rc"));
    for (name, binary) in [
        ("menu", "UninstallerMenu.dll"),
        ("menu_test", "menu_test.exe"),
    ] {
        let mut cmd = Command::new(cl.path());
        cmd.args([
            "/nologo",
            "/utf-8",
            "/std:c++17",
            "/EHsc",
            "/O2",
            "/MT",
            "/W4",
            "/WX",
            "/guard:cf",
            "/sdl",
            "/Brepro",
        ])
        .args(["/DUNICODE", "/D_UNICODE", "/D_WIN32_WINNT=0x0A00"])
        .arg(format!("/Fo:{}/{name}.obj", out.display()))
        .arg(format!("/Fe:{}/{binary}", out.display()));
        if name == "menu" {
            cmd.arg("/LD");
        }
        cmd.arg(format!("{name}.cpp")).arg(&res).arg("/link");
        if name == "menu" {
            cmd.arg("/DEF:menu.def");
        }
        cmd.args([
            "/WX",
            "/MACHINE:X64",
            "/DYNAMICBASE",
            "/HIGHENTROPYVA",
            "/NXCOMPAT",
            "/GUARD:CF",
            "/Brepro",
        ])
        .args([
            "kernel32.lib",
            "advapi32.lib",
            "ole32.lib",
            "user32.lib",
            "gdi32.lib",
            "uuid.lib",
            "shell32.lib",
        ]);
        run(&mut cmd);
    }

    // NSIS packages the sibling of its main binary. The app embeds the exact same
    // image from its private build directory to verify it before registration.
    // Cargo supports both build/<crate>-<id>/out and build/<crate>/<id>/out.
    let profile = out
        .ancestors()
        .find(|p| p.ends_with("build"))
        .and_then(|p| p.parent())
        .expect("Cargo target profile");
    std::fs::copy(
        out.join("UninstallerMenu.dll"),
        profile.join("UninstallerMenu.dll"),
    )
    .expect("stage the Explorer menu for NSIS");
}

fn main() {
    build_shell_menu();
    // Read one JSON value, without running JavaScript or incorporating the rest of the UI into native dialogs.
    println!("cargo:rerun-if-changed=../ui/strings.js");
    let (_, source) = include_str!("../ui/strings.js")
        .split_once("export const nativeStartup = ")
        .expect("missing nativeStartup in ui/strings.js");
    let messages = serde_json::Deserializer::from_str(source)
        .into_iter::<std::collections::BTreeMap<String, String>>()
        .next()
        .expect("empty nativeStartup")
        .expect("nativeStartup must be a JSON object of strings");
    for (key, text) in messages {
        assert!(
            key.bytes().all(|c| c.is_ascii_uppercase() || c == b'_')
                && !text.trim().is_empty()
                && !text.contains(['\n', '\r', '\0']),
            "invalid nativeStartup entry {key}"
        );
        println!("cargo:rustc-env=UNI_STARTUP_{key}={text}");
    }
    tauri_build::build()
}
