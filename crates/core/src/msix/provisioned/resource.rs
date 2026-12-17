//! Resolve a display string for a package Windows has staged for new users (docs/provisioned.md).
use super::*;
use crate::paths;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::PCWSTR;

const MAX_PRI: u64 = 32 * 1024 * 1024;

fn indirect(source: &str, resource: &str) -> Option<String> {
    let src: Vec<u16> = format!("@{{{source}?{resource}}}").encode_utf16().chain(std::iter::once(0)).collect();
    let mut out = [0u16; 512];
    // SAFETY: the source is NUL-terminated and lives through the call. The API receives the writable buffer and its size.
    unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut out, None).ok()? };
    let n = out.iter().position(|c| *c == 0)?;
    let s = clean(&String::from_utf16_lossy(&out[..n]), 200);
    (!s.is_empty() && !s.starts_with("ms-resource:") && !s.starts_with("@{")).then_some(s)
}

// A PRI file needs the resource map and subtree even for a short manifest value such as ms-resource:AppName.
// Only compose references into the package's own resources subtree. No paths or other package names from the manifest.
fn resource_uri(name: &str, resource: &str) -> Option<String> {
    let raw = resource.strip_prefix("ms-resource:")?;
    let key = if raw.contains('/') {
        let path = if let Some(path) = raw.strip_prefix("///") {
            path
        } else if let Some(qualified) = raw.strip_prefix("//") {
            let (owner, path) = qualified.split_once('/')?;
            if !owner.eq_ignore_ascii_case(name) {
                return None;
            }
            path
        } else {
            raw.strip_prefix('/')?
        };
        let (tree, key) = path.split_once('/')?;
        if !tree.eq_ignore_ascii_case("resources") {
            return None;
        }
        key
    } else {
        raw
    };
    let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');
    if key.is_empty() || key.len() > 200 || key.contains("..") || key == "." || !key.bytes().all(allowed) {
        return None;
    }
    Some(format!("ms-resource://{name}/resources/{key}"))
}

// The shell opens the index by name. Reconstruct the path from the machine known folder and validated identity,
// then hold the checked file without write or delete sharing until the shell is done with it.
fn index_file(program_files: &Path, main_dir: &Path, full: &str) -> Option<(File, PathBuf)> {
    if !valid_full_name(full) || !is_local_abs(program_files) {
        return None;
    }
    let store = program_files.join("WindowsApps");
    let dir = store.join(full);
    if paths::norm(main_dir) != paths::norm(&dir) || !paths::is_canonical(program_files)
        || paths::is_reparse(&store).ok()? || paths::is_reparse(&dir).ok()?
    {
        return None;
    }
    let path = dir.join("resources.pri");
    if path.to_str()?.contains(['{', '}', '?', '\0']) {
        return None;
    }
    let file = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(&path).ok()?;
    let info = paths::info(&file).ok()?;
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    if info.dwFileAttributes & paths::REPARSE_ATTR != 0 || info.nNumberOfLinks != 1 || !(1..=MAX_PRI).contains(&size)
        || !paths::local_ntfs(&file).ok()? || paths::norm(&paths::final_path(&file).ok()?) != paths::norm(&path)
    {
        return None;
    }
    Some((file, path))
}

// shortcut: direct PRI reads cover the main package on the system drive and simple keys under Resources.
// Extend to a verified secondary package volume or a localized split resource pack when a fixture needs one.
pub(super) fn resolve(env: &Env, full: &str, main_dir: Option<&Path>, resource: &str) -> Option<String> {
    if env.sandbox || !resource.starts_with("ms-resource:") || resource.contains(['{', '}', '?', '\0']) {
        return None;
    }
    let name = parse_full_name(full)?.name;
    // The full-name form requires a current-user registration. For a staged-only app use the file form.
    indirect(full, resource).or_else(|| {
        let uri = resource_uri(name, resource)?;
        let (_held, path) = index_file(env.folders.program_files.first()?, main_dir?, full)?;
        indirect(path.to_str()?, &uri)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::RUNTIME_FULL;
    use std::fs;

    #[test]
    fn short_and_qualified_resources_are_bound_to_the_main_package() {
        let expected = "ms-resource://Sandbox.Runtime/resources/AppName";
        for value in ["ms-resource:AppName", "ms-resource:/resources/AppName", "ms-resource:///Resources/AppName", expected] {
            assert_eq!(resource_uri("Sandbox.Runtime", value).as_deref(), Some(expected));
        }
        for value in ["AppName", "ms-resource:", "ms-resource:../key", "ms-resource:..", "ms-resource:.", "ms-resource://Other/resources/AppName",
            "ms-resource:///Files/name", "ms-resource:///resources/a/b", "ms-resource:%2fsecret", "ms-resource:name?query", "ms-resource:key}"] {
            assert!(resource_uri("Sandbox.Runtime", value).is_none(), "{value}");
        }
    }

    #[test]
    fn index_must_be_a_bounded_single_file_in_the_exact_package_directory() {
        let temp = tempfile::tempdir().unwrap();
        let base = paths::canonical(temp.path()).unwrap();
        let dir = base.join("WindowsApps").join(RUNTIME_FULL);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("resources.pri");
        let open = || index_file(&base, &dir, RUNTIME_FULL);
        assert!(open().is_none());
        let file = File::create(&path).unwrap();
        file.set_len(MAX_PRI + 1).unwrap();
        drop(file);
        assert!(open().is_none());
        fs::write(&path, "stand-in").unwrap();
        // Windows CI can pass an 8.3 TEMP. Production uses a canonical Program Files root and rejects aliases.
        if paths::norm(temp.path()) != paths::norm(&base) {
            let alias = temp.path().join("WindowsApps").join(RUNTIME_FULL);
            assert!(index_file(temp.path(), &alias, RUNTIME_FULL).is_none());
        }
        assert!(index_file(&base, &dir, "invalid").is_none());
        assert!(index_file(&base, &base.join(RUNTIME_FULL), RUNTIME_FULL).is_none());
        assert!(index_file(&base, &dir, &RUNTIME_FULL.replace("_x64_", "_x86_")).is_none());
        let (held, checked) = open().unwrap();
        assert_eq!(checked, path);
        assert!(File::open(&path).is_ok(), "the shell can read while the index is held");
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        assert!(fs::rename(&path, dir.join("other.pri")).is_err());
        drop(held);
        fs::hard_link(&path, base.join("copy.pri")).unwrap();
        assert!(open().is_none());
    }

    #[test]
    fn index_cannot_follow_a_redirected_store_or_package_folder() {
        for store in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let base = paths::canonical(temp.path()).unwrap();
            let outside = base.join("elsewhere");
            let parent = base.join("WindowsApps");
            let dir = parent.join(RUNTIME_FULL);
            let target = if store { outside.join(RUNTIME_FULL) } else { outside.clone() };
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join("resources.pri"), "outside").unwrap();
            if !store {
                fs::create_dir(&parent).unwrap();
            }
            paths::make_junction(if store { &parent } else { &dir }, &outside).unwrap();
            assert!(index_file(&base, &dir, RUNTIME_FULL).is_none());
        }
    }
}
