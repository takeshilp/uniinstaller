//! The single-flight slot of the registry search (docs/mentions.md, "Tauri contract"). One walk runs at a time, keyed by `(operation id, plan time)`:
//! - the same key waits for the running walk and gets its report;
//! - another key sets the cancel flag, waits until the running walk stops, then runs its own (a waiter never gets another key's report);
//! - the single review reserves a ticket before dispatch. Cancel retires that request, even before its worker starts;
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
    ticket: u64,
    requested: Option<Key>,
    running: Option<Key>,
    last: Option<(Key, R)>,
}

impl<R> State<R> {
    fn current(&self, key: &Key, ticket: u64) -> bool {
        self.ticket == ticket && self.requested.as_ref() == Some(key)
    }

    fn shown(&self, key: &Key, matches: &impl Fn(&R) -> bool) -> Result<&R, String> {
        match &self.last {
            Some((k, r)) if self.requested.as_ref() == Some(key) && self.running.is_none() && k == key && matches(r) => Ok(r),
            _ => Err("registry report changed".into()),
        }
    }
}

pub struct Slot<R> {
    state: Mutex<State<R>>,
    done: Condvar,
    /// The flag the running walk reads.
    pub cancel: AtomicBool,
}

impl<R> Default for Slot<R> {
    fn default() -> Slot<R> {
        Slot { state: Mutex::new(State { ticket: 0, requested: None, running: None, last: None }), done: Condvar::new(), cancel: AtomicBool::new(false) }
    }
}

impl<R: Clone> Slot<R> {
    fn lock(&self) -> std::sync::MutexGuard<'_, State<R>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One review is visible at a time. Register it before dispatching the blocking worker.
    /// A later request supersedes a queued worker, even for the same operation and plan.
    pub fn reserve(&self, key: &Key, fresh: bool) -> u64 {
        let mut st = self.lock();
        st.ticket += 1;
        st.requested = Some(key.clone());
        if fresh && st.last.as_ref().is_some_and(|(k, _)| k == key) {
            st.last = None;
        }
        if st.running.as_ref().is_some_and(|k| k != key) {
            self.cancel.store(true, Ordering::SeqCst);
        }
        self.done.notify_all();
        st.ticket
    }

    /// Check again on each wake. Reopening a review after cancellation waits for the old
    /// worker to stop, but must never join it or inherit its cancellation.
    pub fn begin(&self, key: &Key, ticket: u64) -> Result<Turn<R>, String> {
        let mut st = self.lock();
        let mut waited_same = false;
        loop {
            if !st.current(key, ticket) {
                return Err("cancelled".into());
            }
            if st.running.is_none() && let Some((k, r)) = &st.last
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
                Some(k) if k == key && !self.cancel.load(Ordering::SeqCst) => waited_same = true,
                Some(_) => (),
            }
            st = self.done.wait(st).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Publication and cancellation take the same lock. A late cancellation can still
    /// win after the core returned but before the report reached this slot.
    pub fn end(&self, key: &Key, report: Option<R>) -> bool {
        let mut st = self.lock();
        if st.running.as_ref() != Some(key) {
            return false;
        }
        st.running = None;
        self.done.notify_all();
        if let Some(r) = report && !self.cancel.load(Ordering::SeqCst) {
            st.last = Some((key.clone(), r));
            return true;
        }
        false
    }

    /// Recheck the exact completed walk after the native picker closes. Never hold the slot
    /// lock across a dialog or allow a later search of the same plan to stand in for this one.
    pub fn pick_for<T>(&self, key: &Key, matches: impl Fn(&R) -> bool, pick: impl FnOnce() -> Option<T>) -> Result<Option<(R, T)>, String> {
        self.lock().shown(key, &matches)?;
        let Some(dest) = pick() else { return Ok(None) };
        let report = self.lock().shown(key, &matches)?.clone();
        Ok(Some((report, dest)))
    }

    /// An old cancel must not affect a subsequent search of the very same plan.
    pub fn cancel_key(&self, key: &Key, ticket: u64) {
        let mut st = self.lock();
        if st.current(key, ticket) {
            st.requested = None;
            if st.running.as_ref() == Some(key) {
                self.cancel.store(true, Ordering::SeqCst);
            }
            self.done.notify_all();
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

    fn request_turn(s: &Slot<u32>, key: &Key, fresh: bool) -> Result<Turn<u32>, String> {
        s.begin(key, s.reserve(key, fresh))
    }

    #[test]
    fn the_same_key_waits_and_shares_the_report() {
        let s = slot();
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Run)));
        let s2 = s.clone();
        let t = std::thread::spawn(move || request_turn(&s2, &k("a", 1), false));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!s.cancel.load(Ordering::SeqCst), "the same key does not cancel");
        s.end(&k("a", 1), Some(7));
        assert!(matches!(t.join().unwrap(), Ok(Turn::Cached(7))));
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Cached(7))), "a complete report is kept");
    }

    #[test]
    fn another_key_cancels_and_waits_and_never_gets_the_other_report() {
        let s = slot();
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Run)));
        let s2 = s.clone();
        let t = std::thread::spawn(move || request_turn(&s2, &k("b", 2), false));
        let start = std::time::Instant::now();
        while !s.cancel.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(5), "the other key never set the cancel flag");
            std::thread::sleep(Duration::from_millis(10));
        }
        s.end(&k("a", 1), None);
        assert!(matches!(t.join().unwrap(), Ok(Turn::Run)));
        assert!(!s.cancel.load(Ordering::SeqCst), "the new walk starts with a clear flag");
        s.end(&k("b", 2), Some(9));
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Run)), "a cancelled report was not cached");
    }

    #[test]
    fn a_waiter_of_a_cancelled_walk_gets_cancelled() {
        let s = slot();
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Run)));
        let s2 = s.clone();
        let t = std::thread::spawn(move || request_turn(&s2, &k("a", 1), false));
        std::thread::sleep(Duration::from_millis(100));
        s.end(&k("a", 1), None);
        assert_eq!(t.join().unwrap().err().as_deref(), Some("cancelled"));
    }

    #[test]
    fn only_the_shown_report_can_be_saved_even_after_the_picker() {
        let s = slot();
        let key = k("a", 9);
        let save = |op: &Key, id| s.pick_for(op, |r| *r == id, || Some("folder"));
        let stale = Err("registry report changed".to_string());
        assert_eq!(save(&key, 1), stale);
        assert!(matches!(request_turn(&s, &key, false), Ok(Turn::Run)));
        assert_eq!(save(&key, 1), stale);
        s.end(&key, Some(1));
        assert_eq!(save(&k("b", 9), 1), stale);
        assert_eq!(save(&k("a", 8), 1), stale);
        assert_eq!(s.pick_for(&key, |r| *r == 1, || None::<&str>), Ok(None));
        assert_eq!(save(&key, 1), Ok(Some((1, "folder"))));
        let result = s.pick_for(&key, |r| *r == 1, || {
            assert!(matches!(request_turn(&s, &key, true), Ok(Turn::Run)));
            s.end(&key, Some(2));
            Some("folder")
        });
        assert_eq!(result, stale, "the plan is unchanged but the search is new");
        assert_eq!(save(&key, 2), Ok(Some((2, "folder"))));
        assert!(matches!(request_turn(&s, &key, true), Ok(Turn::Run)));
        s.end(&key, None);
        assert_eq!(save(&key, 2), stale);
    }

    #[test]
    fn fresh_forgets_the_kept_report() {
        let s = slot();
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Run)));
        s.end(&k("a", 1), Some(5));
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Cached(5))));
        assert!(matches!(request_turn(&s, &k("a", 1), true), Ok(Turn::Run)), "a fresh call runs again");
    }

    #[test]
    fn cancellation_before_dispatch_skips_the_worker_and_never_cancels_the_next_request() {
        let s = slot();
        let key = k("a", 1);
        let old = s.reserve(&key, false);
        s.cancel_key(&key, old);
        assert_eq!(s.begin(&key, old).err().as_deref(), Some("cancelled"));
        let next = s.reserve(&key, false);
        assert_ne!(old, next);
        assert!(matches!(s.begin(&key, next), Ok(Turn::Run)));
        s.cancel_key(&key, old);
        assert!(!s.cancel.load(Ordering::SeqCst));
        assert!(s.end(&key, Some(1)));
    }

    #[test]
    fn superseded_and_cancelled_requests_never_touch_the_running_walk_or_the_cache() {
        let s = slot();
        let a = k("a", 1);
        let b = k("b", 1);
        let late = s.reserve(&a, true);
        assert!(matches!(request_turn(&s, &b, false), Ok(Turn::Run)));
        assert_eq!(s.begin(&a, late).err().as_deref(), Some("cancelled"));
        assert!(!s.cancel.load(Ordering::SeqCst));
        let queued = s.reserve(&a, true);
        assert!(s.cancel.load(Ordering::SeqCst));
        s.cancel_key(&a, queued);
        assert!(!s.end(&b, Some(7)), "cancelled at publication");
        assert_eq!(s.begin(&a, queued).err().as_deref(), Some("cancelled"));
        assert!(matches!(request_turn(&s, &b, false), Ok(Turn::Run)), "no cancelled report was cached");
    }

    #[test]
    fn a_cancel_for_a_key_that_is_not_running_does_nothing() {
        let s = slot();
        s.cancel_key(&k("a", 1), 0);
        assert!(!s.cancel.load(Ordering::SeqCst));
        assert!(matches!(request_turn(&s, &k("a", 1), false), Ok(Turn::Run)));
        let ticket = s.lock().ticket;
        s.cancel_key(&k("a", 2), ticket);
        s.cancel_key(&k("b", 1), ticket);
        assert!(!s.cancel.load(Ordering::SeqCst), "another plan or operation is not the running walk");
        s.cancel_key(&k("a", 1), ticket);
        assert!(s.cancel.load(Ordering::SeqCst));
    }
}
