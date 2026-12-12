//! The write side of the `uni` command line (roadmap 3r, docs/cli.md): prepare, uninstall, review, apply, restore, holders and close-retry over the same
//! core calls the window makes, with the window's plan binding, through the same helper when `--elevate` is given.
pub mod exit;
pub mod flow;
pub mod select;
pub mod seen;
pub mod shared_log;
pub mod term;

#[cfg(test)]
mod tests {
    /// `uni.exe` is shipped next to `uniinstaller.exe` and starts it as the helper, which refuses another version: the two versions are one number.
    #[test]
    fn version_is_the_windows() {
        let own = include_str!("../Cargo.toml");
        let window = include_str!("../../../src-tauri/Cargo.toml");
        let version = |t: &str| t.lines().find(|l| l.starts_with("version")).map(str::to_string);
        assert_eq!(version(own), version(window), "bump crates/cli/Cargo.toml with src-tauri/Cargo.toml");
        assert_eq!(env!("CARGO_PKG_VERSION"), version(window).unwrap().split('"').nth(1).unwrap());
    }
}
