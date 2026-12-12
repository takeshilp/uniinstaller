//! The worker's side (docs/signatures.md): WinVerifyTrust on a file handle somebody else opened. Only the worker process and the in-process unit tests
//! call `verify_handle`; the GUI process never parses a file's signature.
// shortcut: only the primary signature is read; nested signatures are not listed; upgrade: `WSS_VERIFY_SPECIFIC` per index.
// shortcut: PE files only, through the in-box PE SIP; scripts, MSI, CAB and MSIX are not checked; upgrade: the in-box SIP GUID per extension after a measurement.
// shortcut: catalog member hashes are SHA-256 only (3,121 of 3,122 System32 files without an embedded signature were in a SHA-256 catalog, none only in a SHA-1
// one; the other was in no catalog); upgrade: SHA-1 (`catalog_with(h, "SHA1")`) when a measurement shows catalogs that need it.
use crate::model::{SigKind, SigState, SigWhy, Signer};
use std::ffi::c_void;
use windows::Win32::Foundation::{GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows::Win32::Security::Cryptography::Catalog::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::WinTrust::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessMitigationPolicy, ProcessChildProcessPolicy, ProcessDynamicCodePolicy, ProcessExtensionPointDisablePolicy, ProcessSignaturePolicy};
use windows::core::{GUID, PCWSTR};

const E_NOSIGNATURE: u32 = 0x800B_0100;
const E_PROVIDER_UNKNOWN: u32 = 0x800B_0001;
const E_SUBJECT_FORM_UNKNOWN: u32 = 0x800B_0003;
const E_BAD_DIGEST: u32 = 0x8009_6010;
const E_HASH_VALUE: u32 = 0x8009_1007;
const E_CERT_SIGNATURE: u32 = 0x8009_6004;
const E_TIME_STAMP: u32 = 0x8009_6005;
const E_EXPLICIT_DISTRUST: u32 = 0x800B_0111;
const E_REVOKED: u32 = 0x800B_010C;
const E_UNTRUSTEDROOT: u32 = 0x800B_0109;
const E_UNTRUSTEDTESTROOT: u32 = 0x800B_010D;
const E_CHAINING: u32 = 0x800B_010A;
const E_EXPIRED: u32 = 0x800B_0101;
const ERROR_NOT_FOUND: u32 = 0x490;
/// A path that cannot be opened: `<`, `>` and `|` are invalid in a name, so Win32 refuses it before any file system call. If WinTrust ever opened by
/// path instead of using the handle, it fails here instead of verifying another file.
const BOGUS: &str = "\\\\?\\C:\\<uni-sig>|.exe";
/// The in-box PE subject interface: no third-party SIP DLL is ever loaded.
const PE_SIP: GUID = GUID::from_u128(0xC689AAB8_8E78_11D0_8C47_00C04FC295EE);

/// The state of a WinVerifyTrust result (the table of docs/signatures.md); `0` is `valid`.
pub(crate) fn classify(hr: u32) -> (SigState, Option<SigWhy>) {
    match hr {
        0 => (SigState::Valid, None),
        E_BAD_DIGEST | E_HASH_VALUE => (SigState::Bad, Some(SigWhy::Digest)),
        E_CERT_SIGNATURE | 0x8009_3100..=0x8009_31FF => (SigState::Bad, Some(SigWhy::Malformed)),
        E_EXPLICIT_DISTRUST | E_REVOKED => (SigState::Untrusted, Some(SigWhy::Distrusted)),
        E_UNTRUSTEDROOT | E_UNTRUSTEDTESTROOT => (SigState::Untrusted, Some(SigWhy::Root)),
        E_CHAINING => (SigState::Untrusted, Some(SigWhy::Chain)),
        E_EXPIRED | E_TIME_STAMP => (SigState::Untrusted, Some(SigWhy::Expired)),
        _ => (SigState::Untrusted, Some(SigWhy::Other)),
    }
}

/// What a `TRUST_E_NOSIGNATURE` really means, from the thread's last error right after the call: unsigned, not a PE, a damaged signature, or nothing
/// we understand.
fn nosig_meaning(last: u32) -> Option<(SigState, Option<SigWhy>)> {
    match last {
        0 | E_NOSIGNATURE | E_PROVIDER_UNKNOWN => None,
        E_SUBJECT_FORM_UNKNOWN => Some((SigState::Unchecked, Some(SigWhy::NotPe))),
        l if l >> 16 == 0x8009 => Some((SigState::Bad, Some(SigWhy::Malformed))),
        _ => Some((SigState::Unchecked, Some(SigWhy::Failed))),
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

std::thread_local! {
    /// The SHA-1 thumbprints of the chain of the last verification on this thread (leaf first, at most `MAX_CHAIN`): the parent looks them up in the user's
    /// Disallowed store, which an AppContainer worker cannot read.
    static CHAIN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}
pub(crate) const MAX_CHAIN: usize = 10;

/// The chain of the last `verify_handle` of this thread (taken: the next call starts empty).
pub(crate) fn take_chain() -> Vec<String> {
    CHAIN.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

struct Details {
    name: String,
    signed_ms: Option<u64>,
    microsoft: bool,
}

fn filetime_ms(ft: windows::Win32::Foundation::FILETIME) -> Option<u64> {
    let t = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    (t / 10_000).checked_sub(11_644_473_600_000)
}

/// The signer of a finished `WTD_STATEACTION_VERIFY`: the leaf certificate's display name, the timestamp time (only when a counter signature exists) and
/// whether the chain passes the Microsoft root policy (only asked of a `valid` signature). Two runs, either passes: no flags (the Windows roots: every file of
/// System32) and the application-root flag (Microsoft Root Certificate Authority 2011: Edge, PowerToys and other Microsoft Corporation code; measured on build
/// 26300, each alone misses part of the Microsoft-signed files).
///
/// # Safety
/// `state` must be the `hWVTStateData` of a verify call that has not been closed.
unsafe fn details(state: HANDLE, valid: bool) -> Option<Details> {
    // SAFETY: the provider data and what it points to live until the CLOSE call; every pointer is checked before use.
    unsafe {
        let prov = WTHelperProvDataFromStateData(state);
        if prov.is_null() {
            return None;
        }
        let sgnr = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
        if sgnr.is_null() {
            return None;
        }
        let s = &*sgnr;
        let mut name = String::new();
        if s.csCertChain > 0 && !s.pasCertChain.is_null() {
            let cert = (*s.pasCertChain).pCert;
            if !cert.is_null() {
                let mut buf = [0u16; 512];
                let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf)) as usize;
                if n > 1 {
                    name = String::from_utf16_lossy(&buf[..(n - 1).min(buf.len())]);
                }
            }
        }
        let mut chain = vec![];
        if !s.pasCertChain.is_null() {
            for i in 0..(s.csCertChain as usize).min(MAX_CHAIN) {
                let cert = (*s.pasCertChain.add(i)).pCert;
                let mut buf = [0u8; 20];
                let mut len = 20u32;
                if !cert.is_null() && CertGetCertificateContextProperty(cert, CERT_SHA1_HASH_PROP_ID, Some(buf.as_mut_ptr() as *mut c_void), &mut len).is_ok() && len == 20 {
                    chain.push(buf.iter().map(|b| format!("{b:02X}")).collect());
                }
            }
        }
        CHAIN.with(|c| *c.borrow_mut() = chain);
        let signed_ms = if s.csCounterSigners > 0 { filetime_ms(s.sftVerifyAsOf) } else { None };
        let microsoft = valid && !s.pChainContext.is_null() && [0, MS_ROOT_APPLICATION].into_iter().any(|flags| {
            let para = CERT_CHAIN_POLICY_PARA { cbSize: std::mem::size_of::<CERT_CHAIN_POLICY_PARA>() as u32, dwFlags: CERT_CHAIN_POLICY_FLAGS(flags), pvExtraPolicyPara: std::ptr::null_mut() };
            let mut status = CERT_CHAIN_POLICY_STATUS { cbSize: std::mem::size_of::<CERT_CHAIN_POLICY_STATUS>() as u32, ..Default::default() };
            CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_MICROSOFT_ROOT, s.pChainContext, &para, &mut status).as_bool() && status.dwError == 0
        });
        Some(Details { name, signed_ms, microsoft })
    }
}

/// One `WinVerifyTrust` verify-and-close. Returns the result code, the thread's last error right after it and the signer details.
///
/// # Safety
/// `data` must be a fully set up `WINTRUST_DATA` whose union points at live structures.
unsafe fn trust(data: &mut WINTRUST_DATA) -> (u32, u32, Option<Details>) {
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let hwnd = HWND(INVALID_HANDLE_VALUE.0); // no UI, ever
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    // SAFETY: `data` is valid by the caller's promise; the state is closed below on every path.
    unsafe {
        let r = WinVerifyTrust(hwnd, &mut action, data as *mut _ as *mut c_void) as u32;
        let last = GetLastError().0;
        let d = (!data.hWVTStateData.is_invalid()).then(|| details(data.hWVTStateData, r == 0)).flatten();
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(hwnd, &mut action, data as *mut _ as *mut c_void);
        (r, last, d)
    }
}

/// `MICROSOFT_ROOT_CERT_CHAIN_POLICY_CHECK_APPLICATION_ROOT_FLAG`: the Microsoft application roots (Microsoft Root Certificate Authority 2011, the code-signing root).
const MS_ROOT_APPLICATION: u32 = 0x0002_0000;

/// The flags of every call: no UI, no revocation, URL retrieval from the cache only (never the network), weak hashes refused.
fn base_data() -> WINTRUST_DATA {
    WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE | WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        dwUIContext: WTD_UICONTEXT_EXECUTE,
        ..Default::default()
    }
}

fn signer(kind: SigKind, hr: u32, d: Option<Details>) -> Signer {
    let (state, why) = classify(hr);
    let (name, signed_ms, microsoft) = d.map(|d| (d.name, d.signed_ms, d.microsoft)).unwrap_or_default();
    Signer { name, microsoft: microsoft && state == SigState::Valid, state, kind: Some(kind), signed_ms, why, code: (hr != 0).then_some(hr), isolated: None }
}

/// The embedded signature of the file behind `h`. `Err` carries the answer when there is none (and says whether the catalog is worth asking).
fn embedded(h: HANDLE) -> std::result::Result<Signer, Option<Signer>> {
    let path = wide(BOGUS);
    let mut subject = PE_SIP;
    let mut info = WINTRUST_FILE_INFO { cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(path.as_ptr()), hFile: h, pgKnownSubject: &mut subject };
    let mut data = base_data();
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.Anonymous.pFile = &mut info;
    // SAFETY: `info` and `path` outlive the call; the handle is the caller's.
    let (r, last, d) = unsafe { trust(&mut data) };
    if r == E_NOSIGNATURE {
        return match nosig_meaning(last) {
            None => Err(None),
            Some((state, why)) => Err(Some(Signer { code: Some(r), ..Signer::bare(state, why) })),
        };
    }
    if r == E_SUBJECT_FORM_UNKNOWN {
        return Err(Some(Signer { code: Some(r), ..Signer::bare(SigState::Unchecked, Some(SigWhy::NotPe)) }));
    }
    Ok(signer(SigKind::Embedded, r, d))
}

struct Admin(isize);
impl Drop for Admin {
    fn drop(&mut self) {
        // SAFETY: the context came from CryptCATAdminAcquireContext2 and is released once.
        unsafe {
            let _ = CryptCATAdminReleaseContext(self.0, 0);
        }
    }
}

/// The catalog service failed; the Win32 error that says why goes into `code` (call it right after the failing call).
fn unavailable(step: u32) -> Signer {
    // SAFETY: no arguments.
    let err = unsafe { GetLastError() }.0;
    Signer { code: Some(err | step << 24), ..Signer::bare(SigState::Unchecked, Some(SigWhy::CatalogUnavailable)) }
}

/// The catalog signature of the file behind `h` for one hash algorithm. `Ok(None)`: no catalog lists this hash (`ERROR_NOT_FOUND`); `Err`: the catalog
/// service failed, which is never "no signature".
fn catalog_with(h: HANDLE, alg: &str) -> std::result::Result<Option<Signer>, Signer> {
    let alg_w = wide(alg);
    let mut raw = 0isize;
    // SAFETY: every out parameter is ours and every buffer outlives its call; the context and catalog handles are released on every path.
    unsafe {
        CryptCATAdminAcquireContext2(&mut raw, None, PCWSTR(alg_w.as_ptr()), None, None).map_err(|_| unavailable(1))?;
        let admin = Admin(raw);
        let mut len = 0u32;
        let _ = CryptCATAdminCalcHashFromFileHandle2(admin.0, h, &mut len, None, None);
        if len == 0 || len > 64 {
            return Err(unavailable(2));
        }
        let mut hash = vec![0u8; len as usize];
        CryptCATAdminCalcHashFromFileHandle2(admin.0, h, &mut len, Some(hash.as_mut_ptr()), None).map_err(|_| unavailable(3))?;
        hash.truncate(len as usize);
        let cat = CryptCATAdminEnumCatalogFromHash(admin.0, &hash, None, None);
        if cat == 0 {
            return if GetLastError().0 == ERROR_NOT_FOUND { Ok(None) } else { Err(unavailable(4)) };
        }
        let mut cat_info = CATALOG_INFO { cbStruct: std::mem::size_of::<CATALOG_INFO>() as u32, ..Default::default() };
        let got = CryptCATCatalogInfoFromContext(cat, &mut cat_info, 0);
        let result = match got {
            Err(_) => Err(unavailable(5)),
            Ok(()) => {
                let tag = wide(&hash.iter().map(|b| format!("{b:02X}")).collect::<String>());
                let member = wide(BOGUS);
                let mut ci = WINTRUST_CATALOG_INFO {
                    cbStruct: std::mem::size_of::<WINTRUST_CATALOG_INFO>() as u32,
                    pcwszCatalogFilePath: PCWSTR(cat_info.wszCatalogFile.as_ptr()),
                    pcwszMemberTag: PCWSTR(tag.as_ptr()),
                    pcwszMemberFilePath: PCWSTR(member.as_ptr()),
                    hMemberFile: h,
                    pbCalculatedFileHash: hash.as_mut_ptr(),
                    cbCalculatedFileHash: hash.len() as u32,
                    hCatAdmin: admin.0,
                    ..Default::default()
                };
                let mut data = base_data();
                data.dwUnionChoice = WTD_CHOICE_CATALOG;
                data.Anonymous.pCatalog = &mut ci;
                let (r, _, d) = trust(&mut data);
                Ok(Some(signer(SigKind::Catalog, r, d)))
            }
        };
        let _ = CryptCATAdminReleaseCatalogContext(admin.0, cat, 0);
        result
    }
}

fn rewind(h: HANDLE) {
    use windows::Win32::Storage::FileSystem::{FILE_BEGIN, SetFilePointerEx};
    // SAFETY: the handle is the caller's; a duplicate shares the file position with the original, so the position is set again here.
    unsafe {
        let _ = SetFilePointerEx(h, 0, None, FILE_BEGIN);
    }
}

/// The signature of the file behind `h` (opened for reading by somebody else): embedded first, then the catalog.
pub(crate) fn verify_handle(h: HANDLE) -> Signer {
    let _ = take_chain();
    rewind(h);
    let none = match embedded(h) {
        Ok(s) => return s,
        Err(Some(s)) => return s,
        Err(None) => Signer { code: Some(E_NOSIGNATURE), ..Signer::bare(SigState::None, None) },
    };
    rewind(h);
    match catalog_with(h, "SHA256") {
        Ok(Some(s)) => s,
        Ok(None) => none,
        Err(s) => s,
    }
}

/// The mitigations this process runs under, read back for the hello: signed images only, no dynamic code, no extension points, no child process.
pub(crate) fn policies() -> [bool; 4] {
    let read = |p| {
        let mut flags = 0u32;
        // SAFETY: every policy structure is one DWORD of flags; the buffer is that size.
        let ok = unsafe { GetProcessMitigationPolicy(GetCurrentProcess(), p, &mut flags as *mut u32 as *mut c_void, 4) }.is_ok();
        ok && flags & 1 == 1
    };
    [read(ProcessSignaturePolicy), read(ProcessDynamicCodePolicy), read(ProcessExtensionPointDisablePolicy), read(ProcessChildProcessPolicy)]
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom};
    use std::os::windows::io::AsRawHandle;

    fn sys(p: &str) -> std::path::PathBuf {
        std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join(p)
    }

    fn check(p: &std::path::Path) -> Signer {
        let f = std::fs::File::open(p).unwrap();
        verify_handle(HANDLE(f.as_raw_handle()))
    }

    /// The signature comes from the handle, never from a path: WinTrust is given a path that cannot be opened (`BOGUS`), and both branches still verify,
    /// while an unsigned file's handle gives that file's answer.
    #[test]
    fn handle_is_what_is_verified_in_both_branches() {
        let (e, c) = (check(&sys(r"System32\ntdll.dll")), check(&sys(r"System32\cmd.exe")));
        assert_eq!((e.state, e.kind), (SigState::Valid, Some(SigKind::Embedded)), "{e:?}");
        assert_eq!((c.state, c.kind), (SigState::Valid, Some(SigKind::Catalog)), "{c:?}");
        assert!(e.microsoft && c.microsoft && e.name == "Microsoft Windows", "{e:?} {c:?}");
        let me = check(&std::env::current_exe().unwrap());
        assert_eq!(me.state, SigState::None, "an unsigned file's handle is never valid: {me:?}");
    }

    #[test]
    fn a_handle_left_at_the_end_still_verifies() {
        for name in [r"System32\ntdll.dll", r"System32\cmd.exe"] {
            let mut f = std::fs::File::open(sys(name)).unwrap();
            f.seek(SeekFrom::End(0)).unwrap();
            assert_eq!(verify_handle(HANDLE(f.as_raw_handle())).state, SigState::Valid, "{name}");
        }
    }

    #[test]
    fn the_hresult_table() {
        use SigState as S;
        use SigWhy as W;
        let table: [(u32, SigState, Option<SigWhy>); 14] = [
            (0, S::Valid, None),
            (0x8009_6010, S::Bad, Some(W::Digest)),
            (0x8009_1007, S::Bad, Some(W::Digest)),
            (0x8009_6004, S::Bad, Some(W::Malformed)),
            (0x8009_3102, S::Bad, Some(W::Malformed)),
            (0x800B_0111, S::Untrusted, Some(W::Distrusted)),
            (0x800B_010C, S::Untrusted, Some(W::Distrusted)),
            (0x800B_0109, S::Untrusted, Some(W::Root)),
            (0x800B_010D, S::Untrusted, Some(W::Root)),
            (0x800B_010A, S::Untrusted, Some(W::Chain)),
            (0x800B_0101, S::Untrusted, Some(W::Expired)),
            (0x8009_6005, S::Untrusted, Some(W::Expired)),
            (0x800B_0004, S::Untrusted, Some(W::Other)),
            (0x1234_5678, S::Untrusted, Some(W::Other)),
        ];
        for (hr, state, why) in table {
            assert_eq!(classify(hr), (state, why), "{hr:#x}");
        }
        assert_eq!(nosig_meaning(0x800B_0100), None);
        assert_eq!(nosig_meaning(0), None);
        assert_eq!(nosig_meaning(0x800B_0003), Some((S::Unchecked, Some(W::NotPe))));
        assert_eq!(nosig_meaning(0x8009_2002), Some((S::Bad, Some(W::Malformed))));
        assert_eq!(nosig_meaning(2), Some((S::Unchecked, Some(W::Failed))));
    }

    /// Measurement (docs/signatures.md): of the files of System32 without an embedded signature, how many does a catalog list under SHA-256 and how many
    /// only under SHA-1. `cargo test -p uni-core --lib sha1_fallback -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads System32"]
    fn sha1_fallback_measurement() {
        let (mut none_embedded, mut sha256, mut sha1_only, mut neither, mut total) = (0, 0, 0, 0, 0);
        for e in std::fs::read_dir(sys("System32")).unwrap().flatten() {
            let p = e.path();
            if !matches!(p.extension().and_then(|x| x.to_str()), Some("exe" | "dll" | "sys")) {
                continue;
            }
            let Ok(f) = std::fs::File::open(&p) else { continue };
            total += 1;
            let h = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&f));
            if embedded(h).is_ok() {
                continue;
            }
            none_embedded += 1;
            match catalog_with(h, "SHA256") {
                Ok(Some(_)) => sha256 += 1,
                _ => match catalog_with(h, "SHA1") {
                    Ok(Some(_)) => sha1_only += 1,
                    _ => neither += 1,
                },
            }
        }
        println!("{total} files, {none_embedded} without an embedded answer: {sha256} in a SHA-256 catalog, {sha1_only} only in a SHA-1 catalog, {neither} in none");
    }
}
