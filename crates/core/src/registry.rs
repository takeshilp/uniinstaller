//! View-aware registry access, structured capture and restore.
//! Every open and create passes the WOW64 view flag; paths never contain `Wow6432Node`.
// shortcut: backups hold values, types, subkeys and view only; no ACLs, class names or volatile keys, and
// restored keys get default ACLs. Upgrade if a restore ever needs security descriptors.
use crate::model::*;
use std::borrow::Cow;
use std::io;
use winreg::RegKey;
use winreg::RegValue;
use winreg::enums::*;
use windows::Wdk::System::Registry::{KeyNameInformation, NtQueryKey};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::HKEY;
use windows::core::PCWSTR;

pub const MAX_NODES: usize = 5000;

fn hive_key(h: Hive) -> RegKey {
    RegKey::predef(match h {
        Hive::Hklm => HKEY_LOCAL_MACHINE,
        Hive::Hkcu => HKEY_CURRENT_USER,
        Hive::Hku => HKEY_USERS,
    })
}

fn view_flag(v: View) -> u32 {
    match v {
        View::V64 => KEY_WOW64_64KEY,
        View::V32 => KEY_WOW64_32KEY,
    }
}

pub const USERS_READ_ONLY: &str = "another user's registry is read only";

/// Another user's registry is only ever read (docs/profiles.md): any other access is refused before Windows sees the call.
// shortcut: the read-only rule guards registry::open and registry::create; a KEY_READ handle could still open a subkey for writing through winreg,
// so only profiles.rs holds HKEY_USERS handles and it only enumerates and reads; add a read-only handle type if another module needs HKU.
fn guard_users(p: &RegPath, access: u32) -> io::Result<()> {
    if p.hive == Hive::Hku && access & !KEY_READ != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, USERS_READ_ONLY));
    }
    Ok(())
}

/// The key's own object-manager name, lower case (`\registry\machine\software\...`): the physical identity of a key whatever its view or links.
pub(crate) fn nt_name(h: HKEY) -> Option<String> {
    let mut buf = vec![0u8; 1024];
    loop {
        let mut need = 0u32;
        // SAFETY: the buffer is passed with its length; the information is a length followed by UTF-16.
        let st = unsafe { NtQueryKey(HANDLE(h.0), KeyNameInformation, Some(buf.as_mut_ptr() as *mut _), buf.len() as u32, &mut need) };
        if st.0 == 0 {
            let n = u32::from_le_bytes(buf[..4].try_into().ok()?) as usize;
            let u: Vec<u16> = buf.get(4..4 + n)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            return Some(String::from_utf16_lossy(&u).to_lowercase());
        }
        let (small, overflow) = (st.0 as u32 == 0xC000_0023, st.0 as u32 == 0x8000_0005);
        if (small || overflow) && (need as usize) > buf.len() && need < 1 << 20 {
            buf = vec![0u8; need as usize];
            continue;
        }
        return None;
    }
}

pub const LEAVES_HIVE: &str = "the key lies outside its own hive (a registry link)";

/// Pure part of `stay_in_hive`: HKCU is the user's root or its `_Classes` root (and what lies below them), HKLM is `\registry\machine`. A name that merely starts with
/// the user's root (`...-1000` against `...-10001`) is another hive. Names are lower case.
fn contained(hive: Hive, name: &str, user_root: &str) -> bool {
    let at = |root: &str| name == root || name.strip_prefix(root).is_some_and(|r| r.starts_with('\\'));
    match hive {
        Hive::Hkcu => at(user_root) || at(&format!("{user_root}_classes")),
        Hive::Hklm => at(r"\registry\machine"),
        Hive::Hku => true, // HKU is never opened for writing (`guard_users`)
    }
}

/// The name of the user's own hive root (the predefined HKCU handle has no name of its own, so the real key is opened).
pub(crate) fn user_root_name() -> Option<String> {
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenCurrentUser};
    let mut h = HKEY::default();
    // SAFETY: `h` receives the handle, which is closed below.
    unsafe {
        if RegOpenCurrentUser(KEY_READ, &mut h).0 != 0 {
            return None;
        }
        let n = nt_name(h);
        let _ = RegCloseKey(h);
        n
    }
}

/// Every key a registry write goes through must lie in the hive it was asked for. `open` follows registry links, so a link inside the user's hive could lead an
/// elevated helper into another loaded user's hive, past `guard_users`. The check is on the handle that is then written: the key's own name, so there is no gap
/// between the check and the write. Fails closed when the name cannot be read.
// shortcut: the kernel's own refusal to follow a user-hive link into HKLM is relied on, not measured; upgrade: one lab probe (an HKCU link into HKLM opened by an elevated process).
fn stay_in_hive(hive: Hive, k: &RegKey) -> io::Result<()> {
    let denied = || io::Error::new(io::ErrorKind::PermissionDenied, LEAVES_HIVE);
    let name = nt_name(HKEY(k.raw_handle() as *mut _)).ok_or_else(denied)?;
    let user_root = if hive == Hive::Hkcu { user_root_name().ok_or_else(denied)? } else { String::new() };
    if contained(hive, &name, &user_root) { Ok(()) } else { Err(denied()) }
}

/// Test keys live alongside real HKCU keys. Even a link into the same hive must not take a write into
/// a different fixture or onto the real system. Check the actual write handle, including during restore.
fn stay_at(hive: Hive, path: &str, k: &RegKey) -> io::Result<()> {
    stay_in_hive(hive, k)?;
    if hive == Hive::Hkcu && let Some(base) = sandbox_base(path) {
        let deny = || io::Error::new(io::ErrorKind::PermissionDenied, "the key lies outside its sandbox");
        let root = format!(r"{}\{}", user_root_name().ok_or_else(deny)?, base.to_lowercase());
        let name = nt_name(HKEY(k.raw_handle() as *mut _)).ok_or_else(deny)?;
        if name != root && !name.strip_prefix(&root).is_some_and(|s| s.starts_with('\\')) {
            return Err(deny());
        }
    }
    Ok(())
}

pub(crate) fn sandbox_base(path: &str) -> Option<&str> {
    let n = crate::env::TEST_KEY_PREFIX.len();
    if !path.get(..n)?.eq_ignore_ascii_case(crate::env::TEST_KEY_PREFIX) {
        return None;
    }
    let tag = path[n..].strip_prefix('\\')?.split('\\').next()?;
    crate::env::valid_tag(tag).then(|| &path[..n + 1 + tag.len()])
}

/// Read only: opens `p` for reading and applies the check a write open applies (`stay_in_hive`). `NotFound` for a key that is not there.
pub fn check_hive(p: &RegPath) -> io::Result<()> {
    stay_in_hive(p.hive, &open(p, KEY_READ)?)
}

pub fn open(p: &RegPath, access: u32) -> io::Result<RegKey> {
    open_as(p, access, p.hive)
}

/// `open`, with the hive the handle must stay in given apart from the path (the test seam: a real link out of the hive needs rights a test does not have).
fn open_as(p: &RegPath, access: u32, hive: Hive) -> io::Result<RegKey> {
    guard_users(p, access)?;
    let k = hive_key(p.hive).open_subkey_with_flags(&p.path, access | view_flag(p.view))?;
    // the hive root itself (an empty path) cannot be a link, and the predefined handle has no name to check
    if access & !KEY_READ != 0 && !p.path.is_empty() {
        stay_at(hive, &p.path, &k)?;
    }
    Ok(k)
}

/// Creates the key (and parents) if missing, or opens it. A missing tail is created below the deepest existing ancestor, which is checked first, so a link on the
/// way leaves no empty keys behind it; the result is checked too. The way down is one component at a time: a one-call open of a very long path is refused with
/// ERROR_INVALID_PARAMETER where a create is not.
pub fn create(p: &RegPath, access: u32) -> io::Result<RegKey> {
    guard_users(p, KEY_ALL_ACCESS)?;
    let parts: Vec<&str> = p.path.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return open(p, access);
    }
    let (root, flag) = (hive_key(p.hive), view_flag(p.view));
    let mut chain: Vec<RegKey> = vec![]; // chain[i] is the key `parts[..=i]`
    for part in &parts {
        match chain.last().unwrap_or(&root).open_subkey_with_flags(part, KEY_READ | flag) {
            Ok(k) => chain.push(k),
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e),
        }
    }
    let done = chain.len();
    let above = |n: usize| if n == 0 { &root } else { &chain[n - 1] }; // the key `parts[..n]`
    let k = if done == parts.len() {
        above(done - 1).open_subkey_with_flags(parts[done - 1], access | flag)?
    } else {
        let base = above(done);
        let base_w;
        let base = if done == 0 {
            base
        } else {
            base_w = above(done - 1).open_subkey_with_flags(parts[done - 1], KEY_READ | KEY_CREATE_SUB_KEY | flag)?;
            stay_at(p.hive, &parts[..done].join("\\"), &base_w)?;
            &base_w
        };
        base.create_subkey_with_flags(parts[done..].join("\\"), access | flag)?.0
    };
    stay_at(p.hive, &p.path, &k)?;
    Ok(k)
}

/// The owner SID (`S-1-5-...`) of an open key. The handle needs READ_CONTROL, which `KEY_READ` includes.
pub fn key_owner(k: &RegKey) -> io::Result<String> {
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::Security::{GetSecurityDescriptorOwner, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};
    use windows::Win32::System::Registry::{HKEY, RegGetKeySecurity};
    let h = HKEY(k.raw_handle() as *mut _);
    let mut len = 0u32;
    // SAFETY: the first call only asks for the size; the buffer holds a self-relative descriptor that the owner pointer points into until the end of
    // this function, and `h` stays open because `k` is borrowed.
    unsafe {
        let r = RegGetKeySecurity(h, OWNER_SECURITY_INFORMATION, None, &mut len);
        if r != ERROR_INSUFFICIENT_BUFFER {
            return Err(io::Error::from_raw_os_error(r.0 as i32));
        }
        let mut buf = vec![0u8; len as usize];
        let psd = PSECURITY_DESCRIPTOR(buf.as_mut_ptr() as *mut _);
        let r = RegGetKeySecurity(h, OWNER_SECURITY_INFORMATION, Some(psd), &mut len);
        if r.0 != 0 {
            return Err(io::Error::from_raw_os_error(r.0 as i32));
        }
        let (mut owner, mut defaulted) = (PSID::default(), windows::core::BOOL(0));
        GetSecurityDescriptorOwner(psd, &mut owner, &mut defaulted).map_err(|e| io::Error::other(e.message()))?;
        if owner.0.is_null() {
            return Err(io::Error::other("the key has no owner"));
        }
        crate::elevation::sid_string(owner).map_err(|e| io::Error::other(e.0))
    }
}

pub fn exists(p: &RegPath) -> bool {
    open(p, KEY_READ).is_ok()
}

/// The key has no value (the default value included) and no subkey: the shape Steam leaves an `Uninstall\Steam App <id>` key in.
pub fn is_empty(p: &RegPath) -> io::Result<bool> {
    let info = open(p, KEY_READ)?.query_info()?;
    Ok(info.values == 0 && info.sub_keys == 0)
}

pub fn expand_env(s: &str) -> String {
    let w: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `w` is NUL-terminated; the buffer is sized by the first call.
    unsafe {
        let n = ExpandEnvironmentStringsW(PCWSTR(w.as_ptr()), None);
        if n == 0 {
            return s.to_string();
        }
        let mut buf = vec![0u16; n as usize];
        let m = ExpandEnvironmentStringsW(PCWSTR(w.as_ptr()), Some(&mut buf));
        if m == 0 || m as usize > buf.len() {
            return s.to_string();
        }
        String::from_utf16_lossy(&buf[..(m as usize).saturating_sub(1)])
    }
}

fn decode_utf16(bytes: &[u8]) -> String {
    let u: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&u).trim_end_matches('\0').to_string()
}

/// The text of an already enumerated REG_SZ / REG_EXPAND_SZ value, not expanded.
pub fn raw_text(v: &RegValue<'_>) -> Option<String> {
    matches!(v.vtype, RegType::REG_SZ | RegType::REG_EXPAND_SZ).then(|| decode_utf16(&v.bytes))
}

/// REG_SZ / REG_EXPAND_SZ as text; `expand` runs environment expansion (harmless on plain REG_SZ).
pub fn read_string(k: &RegKey, name: &str, expand: bool) -> Option<String> {
    let v = k.get_raw_value(name).ok()?;
    match v.vtype {
        RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
            let s = decode_utf16(&v.bytes);
            Some(if expand { expand_env(&s) } else { s })
        }
        _ => None,
    }
}

/// Text of a captured REG_SZ / REG_EXPAND_SZ (expanded, like `read_string(.., true)`) or REG_MULTI_SZ (one item per line).
pub fn val_text(v: &RegVal) -> Option<String> {
    val_text_with(v, &expand_env)
}

/// The same, expanded in the system environment (`expand::expand_system`): what machine-wide text means whatever the user set.
pub fn val_text_system(v: &RegVal) -> Option<String> {
    val_text_with(v, &crate::expand::expand_system)
}

fn val_text_with(v: &RegVal, expand: &dyn Fn(&str) -> String) -> Option<String> {
    let s = decode_utf16(&v.data);
    match to_regtype(v.kind)? {
        RegType::REG_SZ | RegType::REG_EXPAND_SZ => Some(expand(&s)),
        RegType::REG_MULTI_SZ => Some(s.replace('\0', "\n")),
        _ => None,
    }
}

/// The text of a captured REG_SZ / REG_EXPAND_SZ, not expanded.
pub fn val_raw(v: &RegVal) -> Option<String> {
    matches!(to_regtype(v.kind)?, RegType::REG_SZ | RegType::REG_EXPAND_SZ).then(|| decode_utf16(&v.data))
}

pub fn read_dword(k: &RegKey, name: &str) -> Option<u32> {
    let v = k.get_raw_value(name).ok()?;
    match v.vtype {
        RegType::REG_DWORD if v.bytes.len() == 4 => Some(u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]])),
        _ => None,
    }
}

pub fn set_string(k: &RegKey, name: &str, value: &str, expand: bool) -> io::Result<()> {
    let bytes: Vec<u8> = value.encode_utf16().chain(std::iter::once(0)).flat_map(|c| c.to_le_bytes()).collect();
    let vtype = if expand { RegType::REG_EXPAND_SZ } else { RegType::REG_SZ };
    k.set_raw_value(name, &RegValue { bytes: Cow::Owned(bytes), vtype })
}

pub fn set_dword(k: &RegKey, name: &str, value: u32) -> io::Result<()> {
    k.set_raw_value(name, &RegValue { bytes: Cow::Owned(value.to_le_bytes().to_vec()), vtype: RegType::REG_DWORD })
}

/// `winreg::RegType` has no `TryFrom<u32>`.
pub fn to_regtype(k: u32) -> Option<RegType> {
    Some(match k {
        0 => RegType::REG_NONE,
        1 => RegType::REG_SZ,
        2 => RegType::REG_EXPAND_SZ,
        3 => RegType::REG_BINARY,
        4 => RegType::REG_DWORD,
        5 => RegType::REG_DWORD_BIG_ENDIAN,
        6 => RegType::REG_LINK,
        7 => RegType::REG_MULTI_SZ,
        8 => RegType::REG_RESOURCE_LIST,
        9 => RegType::REG_FULL_RESOURCE_DESCRIPTOR,
        10 => RegType::REG_RESOURCE_REQUIREMENTS_LIST,
        11 => RegType::REG_QWORD,
        _ => return None,
    })
}

pub(crate) fn to_val(name: String, v: RegValue<'_>) -> RegVal {
    RegVal { name, kind: v.vtype as u32, data: v.bytes.to_vec() }
}

fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn capture_key(k: &RegKey, name: &str, count: &mut usize) -> io::Result<RegNode> {
    let too_large = || io::Error::new(io::ErrorKind::FileTooLarge, "registry key has more than 5000 values and subkeys");
    let mut values = Vec::new();
    for item in k.enum_values() {
        let (n, v) = item?; // a value type above 11 surfaces here as ERROR_BAD_FILE_TYPE
        *count += 1;
        if *count > MAX_NODES {
            return Err(too_large());
        }
        values.push(to_val(n, v));
    }
    values.sort_by_key(|v| v.name.to_lowercase());
    let mut names = k.enum_keys().collect::<io::Result<Vec<String>>>()?;
    names.sort_by_key(|n| n.to_lowercase());
    let mut keys = Vec::new();
    for n in names {
        *count += 1;
        if *count > MAX_NODES {
            return Err(too_large());
        }
        let sub = k.open_subkey_with_flags(&n, KEY_READ)?; // the view is inherited from the parent handle
        keys.push(capture_key(&sub, &n, count)?);
    }
    Ok(RegNode { name: name.to_string(), values, keys })
}

/// Recursive snapshot. Over `MAX_NODES` values plus keys returns `ErrorKind::FileTooLarge`.
pub fn capture(p: &RegPath) -> io::Result<RegNode> {
    let k = open(p, KEY_READ)?;
    capture_key(&k, leaf(&p.path), &mut 0)
}

/// Merge semantics: recreate keys, set a value only if it is absent.
pub fn restore_node(p: &RegPath, node: &RegNode) -> io::Result<()> {
    let k = create(p, KEY_ALL_ACCESS)?;
    restore_into(p, &k, node)
}

fn restore_into(p: &RegPath, k: &RegKey, node: &RegNode) -> io::Result<()> {
    for v in &node.values {
        let Some(t) = to_regtype(v.kind) else { return Err(io::Error::other("unknown value type in backup")) };
        match k.get_raw_value(&v.name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                k.set_raw_value(&v.name, &RegValue { bytes: Cow::Borrowed(&v.data), vtype: t })?;
            }
            Err(e) => return Err(e),
            Ok(_) => {}
        }
    }
    for sub in &node.keys {
        let (child, _) = k.create_subkey_with_flags(&sub.name, KEY_ALL_ACCESS)?;
        stay_at(p.hive, &p.path, &child)?;
        restore_into(p, &child, sub)?;
    }
    Ok(())
}

pub const LINK_IN_TREE: &str = "the key is or holds a registry link";

/// Whether `name` below `parent`, or any key under it, is a registry link. Everything is opened with REG_OPTION_OPEN_LINK, so a link is seen, not followed.
/// A key that holds a REG_LINK `SymbolicLinkValue` counts as a link. A key that cannot be opened (missing, or no right) is not one: the delete reports that itself.
fn holds_link(parent: HKEY, name: &str) -> bool {
    use windows::Win32::System::Registry::{REG_LINK, REG_OPTION_OPEN_LINK, REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, KEY_READ as READ};
    let w = crate::wide(name);
    let mut h = HKEY::default();
    // SAFETY: `w` is NUL-terminated; `h` receives the handle and is closed before return; the enum buffer is passed with its length in characters.
    unsafe {
        if RegOpenKeyExW(parent, PCWSTR(w.as_ptr()), Some(REG_OPTION_OPEN_LINK.0), READ, &mut h).0 != 0 {
            return false;
        }
        let v = crate::wide("SymbolicLinkValue");
        let mut t = REG_VALUE_TYPE(0);
        let mut found = RegQueryValueExW(h, PCWSTR(v.as_ptr()), None, Some(&mut t), None, None).0 == 0 && t == REG_LINK;
        let mut i = 0;
        while !found {
            let mut buf = [0u16; 256];
            let mut n = buf.len() as u32;
            if RegEnumKeyExW(h, i, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut n, None, None, None, None).0 != 0 {
                break;
            }
            found = holds_link(h, &String::from_utf16_lossy(&buf[..n as usize]));
            i += 1;
        }
        let _ = RegCloseKey(h);
        found
    }
}

/// Only used for a sandbox's stand-ins (ordinary HKCU paths without any WOW64 redirection).
/// A key that might need to be recreated is checked at its first existing ancestor.
pub(crate) fn sandbox_record(key: &RegPath, tree: bool, restoring: bool) -> bool {
    if key.hive != Hive::Hkcu || sandbox_base(&key.path).is_none() {
        return false;
    }
    let Some(root) = user_root_name() else { return false };
    let mut at = key.clone();
    loop {
        match open(&at, KEY_READ) {
            Ok(k) => {
                let name = nt_name(HKEY(k.raw_handle() as *mut _));
                if name != Some(format!(r"{}\{}", root, at.path.to_lowercase())) {
                    return false;
                }
                if !tree || at != *key {
                    return true;
                }
                let Some((parent, leaf)) = key.path.rsplit_once('\\') else { return false };
                return open(&RegPath::new(key.hive, key.view, parent), KEY_READ)
                    .is_ok_and(|p| !holds_link(HKEY(p.raw_handle() as *mut _), leaf));
            }
            Err(e) if restoring && e.kind() == io::ErrorKind::NotFound => {
                let Some(pos) = at.path.rfind('\\') else { return false };
                at.path.truncate(pos);
                if sandbox_base(&at.path).is_none() {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
}

/// Deletes the key with everything below it. `RegDeleteTreeW` follows registry links (measured, `delete_key_refuses_links`: deleting a link deleted its target's
/// whole tree), so a tree that is or holds one is refused.
// shortcut: the walk and the delete are two steps, so a link planted in between is followed; upgrade: delete bottom up with REG_OPTION_OPEN_LINK handles.
pub fn delete_key(p: &RegPath) -> io::Result<()> {
    let (parent, name) = match p.path.rsplit_once('\\') {
        Some((a, b)) => (RegPath::new(p.hive, p.view, a), b),
        None => (RegPath::new(p.hive, p.view, ""), p.path.as_str()),
    };
    let parent = open(&parent, KEY_ALL_ACCESS)?;
    if holds_link(HKEY(parent.raw_handle() as *mut _), name) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, LINK_IN_TREE));
    }
    parent.delete_subkey_all(name)
}

pub fn read_value(p: &RegPath, name: &str) -> io::Result<RegVal> {
    let v = open(p, KEY_READ)?.get_raw_value(name)?;
    Ok(to_val(name.to_string(), v))
}

pub fn delete_value(p: &RegPath, name: &str) -> io::Result<()> {
    open(p, KEY_ALL_ACCESS)?.delete_value(name)
}

/// Overwrites a value in an existing key; never creates the key.
pub fn write_value(p: &RegPath, val: &RegVal) -> io::Result<()> {
    write_open(&open(p, KEY_SET_VALUE)?, val)
}

fn write_open(k: &RegKey, val: &RegVal) -> io::Result<()> {
    let Some(t) = to_regtype(val.kind) else { return Err(io::Error::other("unknown value type")) };
    k.set_raw_value(&val.name, &RegValue { bytes: Cow::Borrowed(&val.data), vtype: t })
}

/// Compare on the write handle so an edit cannot be routed to a different key after the read.
// shortcut: Windows has no compare-and-set registry value call. A concurrent edit between the last
// query and set can still race. Revisit if a measured case needs a coordinated writer.
pub(crate) fn edit_value(p: &RegPath, expected: &RegVal, new: &RegVal) -> io::Result<bool> {
    if expected.name != new.name || expected.kind != new.kind {
        return Ok(false);
    }
    let k = open(p, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    let live = match k.get_raw_value(&expected.name) {
        Ok(v) => to_val(expected.name.clone(), v),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if live != *expected {
        return Ok(false);
    }
    write_open(&k, new)?;
    Ok(true)
}

/// Kind and data only (the name is the lookup key).
pub fn same_data(a: &RegVal, b: &RegVal) -> bool {
    a.kind == b.kind && a.data == b.data
}

/// What `restore_value` found and did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueRestore {
    /// The value was absent and is written again.
    Written,
    /// The value is there with the backed-up kind and data; nothing was written.
    Equal,
    /// The value is there with other data; kept.
    Differs,
    /// Its key is gone: apply deletes values, never their key, so the key is not recreated.
    KeyGone,
}

/// Sets the value only if it is absent from an existing key (apply deletes a value, never its key, so a key that is gone is not recreated);
/// a value that is present is never written: equal or different.
pub fn restore_value(p: &RegPath, val: &RegVal) -> io::Result<ValueRestore> {
    let Some(t) = to_regtype(val.kind) else { return Err(io::Error::other("unknown value type in backup")) };
    guard_users(p, KEY_ALL_ACCESS)?;
    let k = match open(p, KEY_READ) {
        Ok(k) => k,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ValueRestore::KeyGone),
        Err(e) => return Err(e),
    };
    match k.get_raw_value(&val.name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            open(p, KEY_SET_VALUE)?.set_raw_value(&val.name, &RegValue { bytes: Cow::Borrowed(&val.data), vtype: t })?;
            Ok(ValueRestore::Written)
        }
        Err(e) => Err(e),
        Ok(cur) => Ok(if cur.vtype as u32 == val.kind && cur.bytes.as_ref() == val.data.as_slice() { ValueRestore::Equal } else { ValueRestore::Differs }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn test_key(tag: &str) -> RegPath {
        RegPath::new(Hive::Hkcu, View::V64, format!(r"Software\uniinstaller-tests\{tag}\unit"))
    }

    fn cleanup(p: &RegPath) {
        let _ = delete_key(&RegPath::new(p.hive, p.view, format!(r"Software\uniinstaller-tests\{}", p.path.split('\\').nth(2).unwrap())));
    }

    /// A registry link `name` below `parent` that points at the key named `target` (an object-manager name). Created in the user's hive only, by the test.
    fn make_link(parent: &RegKey, name: &str, target: &str) {
        use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyExW, RegSetValueExW, REG_LINK, REG_OPTION_CREATE_LINK, KEY_CREATE_LINK, KEY_ALL_ACCESS as ALL};
        let w = crate::wide(name);
        let mut h = HKEY::default();
        // SAFETY: `w` is NUL-terminated and `h` receives the handle, closed below.
        unsafe {
            let r = RegCreateKeyExW(HKEY(parent.raw_handle() as *mut _), PCWSTR(w.as_ptr()), None, PCWSTR::null(), REG_OPTION_CREATE_LINK, ALL | KEY_CREATE_LINK, None, &mut h, None);
            assert_eq!(r.0, 0, "create the link");
            let bytes: Vec<u8> = target.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
            let v = crate::wide("SymbolicLinkValue");
            let r = RegSetValueExW(h, PCWSTR(v.as_ptr()), None, REG_LINK, Some(&bytes));
            assert_eq!(r.0, 0, "set the link target");
            let _ = RegCloseKey(h);
        }
    }

    fn name_of(k: &RegKey) -> String {
        nt_name(HKEY(k.raw_handle() as *mut _)).unwrap()
    }

    /// Removes a link key itself (not its target): opened with REG_OPTION_OPEN_LINK and deleted through its handle, the only way that does not follow it.
    fn drop_link(parent: &RegKey, name: &str) {
        use windows::Wdk::System::Registry::NtDeleteKey;
        use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, REG_OPTION_OPEN_LINK, KEY_READ as READ};
        let w = crate::wide(name);
        let mut h = HKEY::default();
        // SAFETY: `w` is NUL-terminated and `h` receives the handle, closed below.
        unsafe {
            if RegOpenKeyExW(HKEY(parent.raw_handle() as *mut _), PCWSTR(w.as_ptr()), Some(REG_OPTION_OPEN_LINK.0), windows::Win32::System::Registry::REG_SAM_FLAGS(READ.0 | 0x10000), &mut h).0 == 0 {
                let _ = NtDeleteKey(HANDLE(h.0));
                let _ = RegCloseKey(h);
            }
        }
    }

    #[test]
    fn containment_table() {
        let me = r"\registry\user\s-1-5-21-1-2-3-1000";
        let ok = |h, n: &str| contained(h, n, me);
        assert!(ok(Hive::Hkcu, me));
        assert!(ok(Hive::Hkcu, &format!(r"{me}\software\x")));
        assert!(ok(Hive::Hkcu, &format!("{me}_classes")), "the user's classes root");
        assert!(ok(Hive::Hkcu, &format!(r"{me}_classes\clsid")));
        assert!(!ok(Hive::Hkcu, r"\registry\user\s-1-5-21-1-2-3-1001\software"), "another SID");
        assert!(!ok(Hive::Hkcu, r"\registry\user\s-1-5-21-1-2-3-10001\software"), "a SID that has ours as a prefix");
        assert!(!ok(Hive::Hkcu, &format!(r"{me}_classes_x\a")), "a name that has the classes root as a prefix");
        assert!(!ok(Hive::Hkcu, r"\registry\machine\software"));
        assert!(!ok(Hive::Hkcu, r"\registry\user\.default\software"));
        assert!(ok(Hive::Hklm, r"\registry\machine\software\wow6432node\x"));
        assert!(ok(Hive::Hklm, r"\registry\machine\system\controlset001\services"), "CurrentControlSet is ControlSet001");
        assert!(ok(Hive::Hklm, r"\registry\machine"));
        assert!(!ok(Hive::Hklm, r"\registry\machine2\x"));
        assert!(!ok(Hive::Hklm, &format!(r"{me}\software")));
        assert!(!ok(Hive::Hklm, ""));
    }

    #[test]
    fn writes_stay_in_their_hive() {
        let p = test_key(&format!("reg_hive_{}", std::process::id()));
        let k = create(&p, KEY_ALL_ACCESS).unwrap();
        // own hive, and its classes root through a link, are fine
        let classes = RegPath::new(Hive::Hkcu, View::V64, r"Software\Classes");
        assert!(open(&classes, KEY_READ).is_ok());
        assert!(stay_in_hive(Hive::Hkcu, &k).is_ok());
        assert!(stay_in_hive(Hive::Hkcu, &open(&classes, KEY_READ).unwrap()).is_ok(), "HKCU\\Software\\Classes is `<root>_Classes`");
        // the same handle asked to be in another hive is refused: this is what a link out of the hive looks like to the check
        let leaves = |e: io::Error| {
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(e.to_string(), LEAVES_HIVE);
        };
        leaves(stay_in_hive(Hive::Hklm, &k).unwrap_err());
        let machine = open(&RegPath::new(Hive::Hklm, View::V64, "SOFTWARE"), KEY_READ).unwrap();
        leaves(stay_in_hive(Hive::Hkcu, &machine).unwrap_err());
        // the wiring: a write open that lands outside the hive it was asked for is refused, a read open is not looked at
        leaves(open_as(&p, KEY_SET_VALUE, Hive::Hklm).unwrap_err());
        leaves(open_as(&p, KEY_ALL_ACCESS, Hive::Hklm).unwrap_err());
        assert!(open_as(&p, KEY_READ, Hive::Hklm).is_ok());
        cleanup(&p);
    }

    #[test]
    fn create_checks_its_ancestor_and_leaves_nothing_behind() {
        let p = test_key(&format!("reg_cr_{}", std::process::id()));
        let k = create(&p, KEY_ALL_ACCESS).unwrap();
        let deep = RegPath::new(p.hive, p.view, format!(r"{}\a\b\c", p.path));
        let made = create(&deep, KEY_ALL_ACCESS).unwrap();
        assert!(name_of(&made).ends_with(r"\a\b\c"));
        assert!(create(&deep, KEY_ALL_ACCESS).is_ok(), "an existing key is opened");
        // a link in the way to a key of the same hive is followed (nothing leaves the hive) and the tail is made behind it
        let target = create(&RegPath::new(p.hive, p.view, format!(r"{}\target", p.path)), KEY_ALL_ACCESS).unwrap();
        make_link(&k, "lnk", &name_of(&target));
        let via = RegPath::new(p.hive, p.view, format!(r"{}\lnk\new", p.path));
        create(&via, KEY_ALL_ACCESS).unwrap();
        assert!(target.open_subkey("new").is_ok());
        drop_link(&k, "lnk");
        cleanup(&p);
    }

    #[test]
    fn linked_sandbox_writes_stay_in_their_own_fixture() {
        let a = test_key(&format!("reg_guard_a_{}", std::process::id()));
        let b = test_key(&format!("reg_guard_b_{}", std::process::id()));
        let parent = create(&a, KEY_ALL_ACCESS).unwrap();
        let other = create(&b, KEY_ALL_ACCESS).unwrap();
        set_string(&other, "keep", "me", false).unwrap();
        make_link(&parent, "link", &name_of(&other));
        let via = a.child("link");
        assert!(read_value(&via, "keep").is_ok());
        assert!(!sandbox_record(&via, false, false));
        assert!(!sandbox_record(&a, true, true));
        assert!(delete_value(&via, "keep").is_err());
        assert!(create(&via.child("new"), KEY_ALL_ACCESS).is_err());
        assert!(read_value(&b, "keep").is_ok());
        assert!(!exists(&b.child("new")));
        drop_link(&parent, "link");
        cleanup(&a);
        cleanup(&b);
    }

    #[test]
    fn delete_key_refuses_links() {
        let p = test_key(&format!("reg_lk_{}", std::process::id()));
        let k = create(&p, KEY_ALL_ACCESS).unwrap();
        let at = |n: &str| RegPath::new(p.hive, p.view, format!(r"{}\{n}", p.path));
        let target = create(&at("target"), KEY_ALL_ACCESS).unwrap();
        set_string(&target, "keep", "me", false).unwrap();
        target.create_subkey("sub").unwrap().0.set_value("v", &"1").unwrap();
        let before = capture(&at("target")).unwrap();
        let refused = |e: io::Error| {
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(e.to_string(), LINK_IN_TREE);
        };
        // the link itself: `RegDeleteTreeW` would follow it and delete the target's whole tree
        make_link(&k, "lnk", &name_of(&target));
        refused(delete_key(&at("lnk")).unwrap_err());
        assert_eq!(capture(&at("target")).unwrap(), before, "the target of a link is untouched");
        // a link inside the tree
        let tree = create(&at(r"tree\deeper"), KEY_ALL_ACCESS).unwrap();
        make_link(&tree, "inner", &name_of(&target));
        refused(delete_key(&at("tree")).unwrap_err());
        refused(delete_key(&at(r"tree\deeper")).unwrap_err());
        assert_eq!(capture(&at("target")).unwrap(), before);
        // an ordinary tree is still deleted, a missing key is the same error as before
        assert!(delete_key(&at("target")).is_ok());
        assert_eq!(delete_key(&at("target")).unwrap_err().kind(), io::ErrorKind::NotFound);
        drop_link(&tree, "inner");
        drop_link(&k, "lnk");
        cleanup(&p);
        assert!(!exists(&p), "the test key is gone, links included");
    }

    #[test]
    fn capture_delete_restore_roundtrip_all_types() {
        let p = test_key(&format!("reg_rt_{}", std::process::id()));
        let k = create(&p, KEY_ALL_ACCESS).unwrap();
        set_string(&k, "", "default", false).unwrap();
        set_string(&k, "sz", "text", false).unwrap();
        set_string(&k, "exp", r"%SystemRoot%\x", true).unwrap();
        set_dword(&k, "dw", 7).unwrap();
        k.set_raw_value("multi", &RegValue { bytes: Cow::Owned(vec![97, 0, 0, 0, 98, 0, 0, 0, 0, 0]), vtype: RegType::REG_MULTI_SZ }).unwrap();
        k.set_raw_value("qw", &RegValue { bytes: Cow::Owned(vec![1, 2, 3, 4, 5, 6, 7, 8]), vtype: RegType::REG_QWORD }).unwrap();
        k.set_raw_value("bin", &RegValue { bytes: Cow::Owned(vec![0, 255, 1]), vtype: RegType::REG_BINARY }).unwrap();
        let (sub, _) = k.create_subkey("Sub\\Deeper").unwrap();
        set_string(&sub, "v", "1", false).unwrap();
        let before = capture(&p).unwrap();
        let text = |n: &str| before.values.iter().find(|v| v.name == n).and_then(val_text);
        assert_eq!(text("multi").as_deref(), Some("a\nb"));
        assert_eq!(text("exp"), Some(expand_env(r"%SystemRoot%\x")));
        assert_eq!(text("dw"), None);
        assert_eq!(before.values.len(), 7);
        assert_eq!(before.keys[0].keys[0].name, "Deeper");
        delete_key(&p).unwrap();
        assert!(!exists(&p));
        restore_node(&p, &before).unwrap();
        assert_eq!(capture(&p).unwrap(), before);
        // merge: an existing different value is not overwritten
        set_string(&open(&p, KEY_ALL_ACCESS).unwrap(), "sz", "changed", false).unwrap();
        restore_node(&p, &before).unwrap();
        assert_eq!(read_string(&open(&p, KEY_READ).unwrap(), "sz", false).unwrap(), "changed");
        // single value ops
        let v = read_value(&p, "dw").unwrap();
        delete_value(&p, "dw").unwrap();
        assert_eq!(restore_value(&p, &v).unwrap(), ValueRestore::Written);
        assert_eq!(restore_value(&p, &v).unwrap(), ValueRestore::Equal);
        let mut other = v.clone();
        other.data = vec![9, 0, 0, 0];
        assert_eq!(restore_value(&p, &other).unwrap(), ValueRestore::Differs);
        // a key that is gone is not recreated
        delete_key(&p).unwrap();
        assert_eq!(restore_value(&p, &v).unwrap(), ValueRestore::KeyGone);
        assert!(!exists(&p), "restore_value never creates the key");
        cleanup(&p);
    }

    #[test]
    fn write_value_never_creates_keys() {
        let p = test_key(&format!("reg_wv_{}", std::process::id()));
        let val = |data: &str| RegVal { name: "v".into(), kind: 1, data: data.encode_utf16().chain(std::iter::once(0)).flat_map(|c| c.to_le_bytes()).collect() };
        assert_eq!(write_value(&p, &val("x")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(!exists(&p), "a missing key is not created");
        let k = create(&p, KEY_ALL_ACCESS).unwrap();
        set_string(&k, "v", "old", false).unwrap();
        write_value(&p, &val("new")).unwrap();
        assert!(same_data(&read_value(&p, "v").unwrap(), &val("new")));
        assert!(!same_data(&read_value(&p, "v").unwrap(), &val("old")));
        write_value(&p, &RegVal { name: "fresh".into(), ..val("n") }).unwrap();
        assert!(read_value(&p, "fresh").is_ok(), "a missing value in an existing key is created");
        assert!(write_value(&p, &RegVal { kind: 99, ..val("n") }).is_err(), "an unknown type is refused");
        let mut other = val("new");
        other.kind = 2;
        assert!(!same_data(&other, &val("new")), "the kind counts");
        cleanup(&p);
    }

    #[test]
    fn users_hive_is_read_only() {
        let p = RegPath::new(Hive::Hku, View::V64, r"S-1-5-21-0-0-0-1000\Software\uniinstaller-never");
        let val = RegVal { name: "v".into(), kind: 1, data: vec![0, 0] };
        let node = RegNode { name: "n".into(), values: vec![], keys: vec![] };
        let denied = |e: io::Error| {
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
            assert_eq!(e.to_string(), USERS_READ_ONLY);
        };
        denied(open(&p, KEY_ALL_ACCESS).unwrap_err());
        denied(open(&p, KEY_SET_VALUE).unwrap_err());
        denied(create(&p, KEY_READ).unwrap_err());
        denied(delete_key(&p).unwrap_err());
        denied(delete_value(&p, "v").unwrap_err());
        denied(write_value(&p, &val).unwrap_err());
        denied(restore_node(&p, &node).unwrap_err());
        denied(restore_value(&p, &val).map(|_| ()).unwrap_err());
        assert!(guard_users(&p, KEY_READ).is_ok());
        assert!(guard_users(&RegPath::new(Hive::Hkcu, View::V64, "x"), KEY_ALL_ACCESS).is_ok());
    }

    #[test]
    fn expand_env_expands() {
        let sr = std::env::var("SystemRoot").unwrap();
        assert_eq!(expand_env(r"%SystemRoot%\x"), format!(r"{sr}\x"));
        assert_eq!(expand_env("plain"), "plain");
    }

    #[test]
    fn regtype_mapping() {
        for i in 0..=11u32 {
            assert_eq!(to_regtype(i).unwrap() as u32, i);
        }
        assert!(to_regtype(12).is_none());
    }
}
