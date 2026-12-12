//! The unelevated read (docs/windows-components.md, "Sources"): WMI `Win32_OptionalFeature` (features), WMI `Win32_QuickFixEngineering` (installed
//! updates) and the Windows Update history (titles). Documented sources only, read only, no rights. Each source runs on its own thread with a bounded
//! wait, and one that fails is reported in `errors` without failing the list. The DISM API list (`dism.rs`) replaces it when the helper runs.
// shortcut: the unelevated update list is the hot fix list (the monthly cumulative update, .NET and Defender updates appear when Windows records them
// as hot fixes); packages without a KB are not seen without rights; upgrade: none needed, the helper's DISM list is complete.
// shortcut: each WMI query waits 5 s per row batch and the whole source 30 s; a source that does not answer is listed as an error.
use super::{ComponentList, Feature, Source, State, Update, UpdateKind, kb_of};
use crate::shortcuts::ComGuard;
use crate::who::{wmi_err, wmi_text};
use std::io;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;
use windows::Win32::System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE};
use windows::Win32::System::UpdateAgent::{IUpdateSession, UpdateSession};
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, PCWSTR};

const SOURCE_WAIT: Duration = Duration::from_secs(30);
const MAX_ROWS: usize = 5000;
const MAX_HISTORY: i32 = 600;

/// One entry of the Windows Update history.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    pub title: String,
    pub at_ms: Option<u64>,
}

/// Runs `f` on a new thread and waits for it at most `SOURCE_WAIT`.
pub(super) fn bounded<T: Send + 'static>(what: &str, f: impl FnOnce() -> io::Result<T> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(SOURCE_WAIT) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{what}: {e}")),
        Err(RecvTimeoutError::Timeout) => Err(format!("{what}: no answer in {} s", SOURCE_WAIT.as_secs())),
        Err(RecvTimeoutError::Disconnected) => Err(format!("{what}: the reader stopped")),
    }
}

/// `SELECT <props> FROM <class>` in `ROOT\CIMV2`, every row's string properties. Local WMI, read only.
fn wmi_rows(class: &str, props: &[&str]) -> io::Result<Vec<Vec<String>>> {
    let _com = ComGuard::new();
    let q = format!("SELECT {} FROM {class}", props.join(", "));
    // SAFETY: COM calls on interfaces created here, on this thread's apartment; the blanket is set on the services proxy and on the enumerator.
    unsafe {
        let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(wmi_err)?;
        let svc = loc
            .ConnectServer(&BSTR::from(r"ROOT\CIMV2"), &BSTR::new(), &BSTR::new(), &BSTR::new(), WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &BSTR::new(), None::<&IWbemContext>)
            .map_err(wmi_err)?;
        CoSetProxyBlanket(&svc, 10 /* RPC_C_AUTHN_WINNT */, 0 /* RPC_C_AUTHZ_NONE */, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(wmi_err)?;
        let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
        let en = svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(q), flags, None::<&IWbemContext>).map_err(wmi_err)?;
        CoSetProxyBlanket(&en, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE).map_err(wmi_err)?;
        let mut out = Vec::new();
        while out.len() < MAX_ROWS {
            let (mut objs, mut n) = ([None::<IWbemClassObject>], 0u32);
            let hr = en.Next(5000, &mut objs, &mut n);
            if hr.0 == WBEM_S_TIMEDOUT.0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "WMI did not answer in 5 s"));
            }
            if hr.is_err() {
                return Err(wmi_err(windows::core::Error::from(hr)));
            }
            let Some(o) = objs[0].take().filter(|_| n > 0) else { break };
            out.push(props.iter().map(|p| wmi_text(&o, p)).collect());
        }
        Ok(out)
    }
}

/// `Win32_OptionalFeature.InstallState`: 1 enabled, 2 disabled, 3 absent, 4 unknown.
fn feature_state(install_state: &str) -> State {
    match install_state.trim() {
        "1" => State::Installed,
        "2" => State::Staged,
        "3" => State::Removed,
        _ => State::Unknown,
    }
}

pub(super) fn features_wmi() -> io::Result<Vec<Feature>> {
    let mut v: Vec<Feature> = wmi_rows("Win32_OptionalFeature", &["Name", "InstallState", "Caption"])?
        .into_iter()
        .filter(|r| !r[0].is_empty())
        .map(|r| Feature { name: r[0].clone(), caption: r[2].clone(), state: feature_state(&r[1]) })
        .collect();
    v.sort_by_key(|f| f.name.to_ascii_lowercase());
    Ok(v)
}

/// The hot fix ids `Win32_QuickFixEngineering` lists (`KB5132057`), with its description.
fn qfe_wmi() -> io::Result<Vec<(String, String)>> {
    Ok(wmi_rows("Win32_QuickFixEngineering", &["HotFixID", "Description"])?.into_iter().map(|r| (r[0].clone(), r[1].clone())).collect())
}

/// An OLE automation date (days since 1899-12-30) as Unix milliseconds.
fn ole_to_ms(d: f64) -> Option<u64> {
    let ms = (d - 25569.0) * 86_400_000.0;
    (ms.is_finite() && ms > 0.0).then_some(ms as u64)
}

/// The newest history entries, as Windows Update records them (installs, uninstalls and failures alike).
pub(super) fn history_wua() -> io::Result<Vec<History>> {
    let _com = ComGuard::new();
    // SAFETY: COM calls on interfaces created here, on this thread's apartment.
    unsafe {
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL).map_err(wmi_err)?;
        let searcher = session.CreateUpdateSearcher().map_err(wmi_err)?;
        let total = searcher.GetTotalHistoryCount().map_err(wmi_err)?;
        if total <= 0 {
            return Ok(vec![]);
        }
        let coll = searcher.QueryHistory(0, total.min(MAX_HISTORY)).map_err(wmi_err)?;
        let n = coll.Count().map_err(wmi_err)?;
        let mut out = Vec::with_capacity(n.max(0) as usize);
        for i in 0..n {
            let Ok(e) = coll.get_Item(i) else { continue };
            let title = e.Title().map(|b| b.to_string()).unwrap_or_default();
            out.push(History { title, at_ms: e.Date().ok().and_then(ole_to_ms) });
        }
        Ok(out)
    }
}

/// The installed updates of the hot fix list, each with the newest history title that carries its KB.
pub fn join_updates(qfe: &[(String, String)], history: &[History]) -> Vec<Update> {
    let mut out: Vec<Update> = vec![];
    for (id, description) in qfe {
        let Some(kb) = kb_of(id) else { continue };
        if out.iter().any(|u| u.kb.as_deref() == Some(kb.as_str())) {
            continue;
        }
        let newest = history.iter().filter(|h| kb_of(&h.title).as_deref() == Some(kb.as_str())).max_by_key(|h| h.at_ms.unwrap_or(0));
        // the description ("Update", "Security Update") is localized by Windows and kept only when no history title exists
        let title = newest.map_or_else(|| description.clone(), |h| h.title.clone());
        out.push(Update { package: String::new(), kb: Some(kb), title, kind: UpdateKind::Other, state: State::Installed, installed_ms: newest.and_then(|h| h.at_ms) });
    }
    out.sort_by(|a, b| b.installed_ms.cmp(&a.installed_ms).then_with(|| a.kb.cmp(&b.kb)));
    out
}

/// The three documented sources, each bounded; whatever failed is in `errors`.
pub fn list() -> ComponentList {
    let f = std::thread::spawn(|| bounded("features (WMI)", features_wmi));
    let q = std::thread::spawn(|| bounded("updates (WMI)", qfe_wmi));
    let h = std::thread::spawn(|| bounded("update history", history_wua));
    let mut errors = vec![];
    fn take<T>(r: std::thread::Result<Result<T, String>>, errors: &mut Vec<String>) -> Option<T> {
        match r {
            Ok(Ok(v)) => Some(v),
            Ok(Err(e)) => {
                errors.push(e);
                None
            }
            Err(_) => {
                errors.push("a reader panicked".into());
                None
            }
        }
    }
    let features: Option<Vec<Feature>> = take(f.join(), &mut errors);
    let qfe: Option<Vec<(String, String)>> = take(q.join(), &mut errors);
    let history: Option<Vec<History>> = take(h.join(), &mut errors);
    let updates = join_updates(&qfe.unwrap_or_default(), &history.unwrap_or_default());
    ComponentList::new(Source::Unelevated, features.unwrap_or_default(), updates, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_takes_the_newest_title_and_skips_what_is_not_a_kb() {
        let qfe = vec![
            ("KB5132057".to_string(), "Update".to_string()),
            ("KB5121794".to_string(), "Security Update".to_string()),
            ("KB5132057".to_string(), "Update".to_string()),
            ("not a kb".to_string(), "x".to_string()),
        ];
        let history = vec![
            History { title: "Old title (KB5132057)".into(), at_ms: Some(1_000) },
            History { title: "2026-11 Cumulative Update (KB5132057)".into(), at_ms: Some(9_000) },
            History { title: "Unrelated (KB1111111)".into(), at_ms: Some(5_000) },
        ];
        let u = join_updates(&qfe, &history);
        assert_eq!(u.len(), 2);
        assert_eq!(u[0].kb.as_deref(), Some("KB5132057"));
        assert_eq!(u[0].title, "2026-11 Cumulative Update (KB5132057)");
        assert_eq!(u[0].installed_ms, Some(9_000));
        // no history entry: the hot fix description stands in, no date
        assert_eq!(u[1].title, "Security Update");
        assert_eq!(u[1].installed_ms, None);
    }

    #[test]
    fn states_and_dates() {
        assert_eq!(feature_state("1"), State::Installed);
        assert_eq!(feature_state("2"), State::Staged);
        assert_eq!(feature_state("3"), State::Removed);
        assert_eq!(feature_state(""), State::Unknown);
        assert_eq!(ole_to_ms(25569.0 + 1.0), Some(86_400_000));
        assert_eq!(ole_to_ms(0.0), None);
    }
}
