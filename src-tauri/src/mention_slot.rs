//! The single-flight slot of the registry search (docs/mentions.md, "Tauri contract"). One walk runs at a time, keyed by `(operation id, plan time)`:
//! - the same key waits for the running walk and gets its report;
//! - another key sets the cancel flag, waits until the running walk stops, then runs its own (a waiter never gets another key's report);
//! - a cancel for a key that is not running does nothing (Tauri does not order a sync command against an async one);
//! - only a complete report is kept, one per slot: a cancelled walk is not cached.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};

pub type Key = (String, u64);

pub enum Turn<R> {
    /// The report of this very key, already complete.
    Cached(R),
    /// The caller runs the walk and must call `end`.
    Run,
}

struct State<R> {
    running: Option<Key>,
    last: Option<(Key, R)>,
}

pub struct Slot<R> {
    state: Mutex<State<R>>,
    done: Condvar,
    /// The flag the running walk reads.
    pub cancel: AtomicBool,
}

impl<R> Default for Slot<R> {
    fn default() -> Slot<R> {
        Slot { state: Mutex::new(State { running: None, last: None }), done: Condvar::new(), cancel: AtomicBool::new(false) }
    }
}

impl<R: Clone> Slot<R> {
    fn lock(&self) -> std::sync::MutexGuard<'_, State<R>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks while a walk of another key stops or a walk of this key finishes.
    /// `fresh` forgets a kept report of this key first ("check again").
    pub fn begin(&self, key: &Key, fresh: bool) -> Result<Turn<R>, String> {
        let mut st = self.lock();
        if fresh && st.last.as_ref().is_some_and(|(k, _)| k == key) {
            st.last = None;
        }
        let mut waited_same = false;
        loop {
            if let Some((k, r)) = &st.last
                && k == key
            {
                return Ok(Turn::Cached(r.clone()));
            }
            match &st.running {
                None if waited_same => return Err("cancelled".into()),
                None => {
                    st.running = Some(key.clone());
                    self.cancel.store(false, Ordering::SeqCst);
                    return Ok(Turn::Run);
                }
                Some(k) if k == key => waited_same = true,
                Some(_) => self.cancel.store(true, Ordering::SeqCst),
            }
            st = self.done.wait(st).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The walk of `key` ended: `Some(report)` when it ran to the end (kept), None when it was cancelled.
    pub fn end(&self, key: &Key, report: Option<R>) {
        let mut st = self.lock();
        if st.running.as_ref() == Some(key) {
            st.running = None;
        }
        if let Some(r) = report {
            st.last = Some((key.clone(), r));
        }
        self.done.notify_all();
    }

    /// Cancels the walk of `key` if it is the one running.
    pub fn cancel_key(&self, key: &Key) {
        if self.lock().running.as_ref() == Some(key) {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    fn k(op: &str, ms: u64) -> Key {
        (op.to_string(), ms)
    }

    fn slot() -> Arc<Slot<u32>> {
        Arc::new(Slot::default())
    }

    #[test]
    fn the_same_key_waits_and_shares_the_report() {
        let s = slot();
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Run)));
        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.begin(&k("a", 1), false));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!s.cancel.load(Ordering::SeqCst), "the same key does not cancel");
        s.end(&k("a", 1), Some(7));
        assert!(matches!(t.join().unwrap(), Ok(Turn::Cached(7))));
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Cached(7))), "a complete report is kept");
    }

    #[test]
    fn another_key_cancels_and_waits_and_never_gets_the_other_report() {
        let s = slot();
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Run)));
        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.begin(&k("b", 2), false));
        let start = std::time::Instant::now();
        while !s.cancel.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(5), "the other key never set the cancel flag");
            std::thread::sleep(Duration::from_millis(10));
        }
        s.end(&k("a", 1), None);
        assert!(matches!(t.join().unwrap(), Ok(Turn::Run)));
        assert!(!s.cancel.load(Ordering::SeqCst), "the new walk starts with a clear flag");
        s.end(&k("b", 2), Some(9));
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Run)), "a cancelled report was not cached");
    }

    #[test]
    fn a_waiter_of_a_cancelled_walk_gets_cancelled() {
        let s = slot();
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Run)));
        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.begin(&k("a", 1), false));
        std::thread::sleep(Duration::from_millis(100));
        s.end(&k("a", 1), None);
        assert_eq!(t.join().unwrap().err().as_deref(), Some("cancelled"));
    }

    #[test]
    fn fresh_forgets_the_kept_report() {
        let s = slot();
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Run)));
        s.end(&k("a", 1), Some(5));
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Cached(5))));
        assert!(matches!(s.begin(&k("a", 1), true), Ok(Turn::Run)), "a fresh call runs again");
    }

    #[test]
    fn a_cancel_for_a_key_that_is_not_running_does_nothing() {
        let s = slot();
        s.cancel_key(&k("a", 1));
        assert!(!s.cancel.load(Ordering::SeqCst));
        assert!(matches!(s.begin(&k("a", 1), false), Ok(Turn::Run)));
        s.cancel_key(&k("a", 2));
        s.cancel_key(&k("b", 1));
        assert!(!s.cancel.load(Ordering::SeqCst), "another plan or operation is not the running walk");
        s.cancel_key(&k("a", 1));
        assert!(s.cancel.load(Ordering::SeqCst));
    }
}
