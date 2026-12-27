//! Latest-only read operations. Never used by a writer, operation lock, helper or export.
use super::{Res, blocking};
use std::future::poll_fn;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

const CANCELLED: &str = "READ_CANCELLED";

/// Page numbers come from app_info. A reload may restart the JS counters and an older command may arrive late.
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Key {
    page: u64,
    seq: u64,
}

impl Key {
    pub(crate) fn parts(self) -> (u64, u64) {
        (self.page, self.seq)
    }
}

#[derive(Default)]
struct Current {
    key: Key,
    flag: Flag,
}

#[derive(Default)]
pub struct Lane(Mutex<Current>);

#[derive(Clone, Default)]
pub struct Flag(Arc<Stop>);

#[derive(Default)]
struct Stop {
    requested: AtomicBool,
    waiters: Notify,
}

impl Lane {
    fn new_page(&self, page: u64) {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if page > current.key.page {
            current.flag.cancel();
            current.key = Key { page, seq: 0 };
        }
    }

    pub fn begin(&self, key: Key) -> Res<Flag> {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if key.page == 0 || key.page != current.key.page || key.seq <= current.key.seq {
            return Err(CANCELLED.into());
        }
        current.flag.cancel();
        *current = Current { key, flag: Flag::default() };
        Ok(current.flag.clone())
    }

    /// Icons, markers and sizes use the exact same inventory generation. They cannot start one.
    pub fn follow(&self, key: Key) -> Res<Flag> {
        let current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if key != current.key || key.seq == 0 {
            return Err(CANCELLED.into());
        }
        current.flag.check()?;
        Ok(current.flag.clone())
    }

    pub fn cancel(&self, key: Key) {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if key.page == current.key.page && key.seq >= current.key.seq {
            // Reserve a cancelled key even if cancellation arrived before its asynchronous command.
            current.key = key;
            current.flag.cancel();
        }
    }
}

impl Flag {
    fn cancel(&self) {
        self.0.requested.store(true, Ordering::Release);
        self.0.waiters.notify_waiters();
    }

    pub fn check(&self) -> Res<()> {
        if self.0.requested.load(Ordering::Acquire) { Err(CANCELLED.into()) } else { Ok(()) }
    }

    // Drop obsolete waiters immediately, even when the previous Windows call has stalled. Register for
    // wakeup before checking the flag so an earlier cancellation or a concurrent one both take effect.
    async fn acquire(&self, permits: &Arc<Semaphore>) -> Res<OwnedSemaphorePermit> {
        let mut cancelled = pin!(self.0.waiters.notified());
        let mut slot = pin!(permits.clone().acquire_owned());
        poll_fn(|cx| {
            if cancelled.as_mut().poll(cx).is_ready() || self.0.requested.load(Ordering::Acquire) {
                return Poll::Ready(Err(CANCELLED.into()));
            }
            slot.as_mut().poll(cx).map_err(|_| CANCELLED.to_owned())
        }).await
    }

    // Wait outside the blocking pool. A superseded waiter never starts its read and an abandoned
    // future cannot release its permit while its native worker is still running.
    pub async fn run<T, F>(self, permits: &Arc<Semaphore>, read: F) -> Res<T>
    where
        T: Send + 'static,
        F: FnOnce(&AtomicBool) -> Res<T> + Send + 'static,
    {
        let permit = self.acquire(permits).await?;
        self.check()?;
        blocking(move || {
            let _permit = permit;
            self.check()?;
            let result = read(&self.0.requested);
            self.check()?;
            result
        }).await
    }
}

pub struct Reads {
    page: AtomicU64,
    pub list: Lane,
    pub preview: Lane,
    pub history: Lane,
    pub diagnostics: Lane,
    pub epic: Lane,
    pub updates: Lane,
    pub batch: Lane,
    pub inventories: Arc<Semaphore>,
    pub markers: Arc<Semaphore>,
    pub sizes: Arc<Semaphore>,
    pub previews: Arc<Semaphore>,
    pub histories: Arc<Semaphore>,
    pub epic_reports: Arc<Semaphore>,
}

impl Default for Reads {
    fn default() -> Self {
        Self {
            page: AtomicU64::default(),
            list: Lane::default(),
            preview: Lane::default(),
            history: Lane::default(),
            diagnostics: Lane::default(),
            epic: Lane::default(),
            updates: Lane::default(),
            batch: Lane::default(),
            // Leave room for one new inventory when an earlier Windows read is slow.
            inventories: Arc::new(Semaphore::new(2)),
            markers: Arc::new(Semaphore::new(1)),
            sizes: Arc::new(Semaphore::new(1)),
            previews: Arc::new(Semaphore::new(1)),
            histories: Arc::new(Semaphore::new(1)),
            // A stalled manifest read must not occupy either slot used by the program list.
            epic_reports: Arc::new(Semaphore::new(2)),
        }
    }
}

impl Reads {
    pub fn new_page(&self) -> u64 {
        let page = self.page.fetch_add(1, Ordering::Relaxed) + 1;
        for lane in [&self.list, &self.preview, &self.history, &self.diagnostics, &self.epic, &self.updates, &self.batch] {
            lane.new_page(page);
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supersession_is_scoped_to_one_page_and_lane() {
        let reads = Reads::default();
        let k = Key { page: reads.new_page(), seq: 1 };
        let first = reads.list.begin(k).unwrap();
        let unknown = Key { page: k.page + 1, ..k };
        assert!(reads.list.begin(unknown).is_err());
        reads.list.cancel(unknown);
        let extra = reads.list.follow(k).unwrap();
        let preview = reads.preview.begin(k).unwrap();
        let second = reads.list.begin(Key { seq: 2, ..k }).unwrap();
        assert!(first.check().is_err() && extra.check().is_err());
        assert!(reads.list.follow(k).is_err() && reads.list.begin(k).is_err());
        assert!(preview.check().is_ok() && second.check().is_ok());
        let next = Key { page: reads.new_page(), ..k };
        assert!(preview.check().is_err() && second.check().is_err());
        let active = reads.list.begin(next).unwrap();
        assert!(reads.list.begin(Key { seq: 100, ..k }).is_err());
        reads.list.cancel(k);
        assert!(active.check().is_ok());
    }

    #[test]
    fn epic_cancellation_and_page_changes_do_not_cross_lanes() {
        let reads = Reads::default();
        let key = Key { page: reads.new_page(), seq: 1 };
        let list = reads.list.begin(key).unwrap();
        let update = reads.updates.begin(key).unwrap();
        let diagnostics = reads.diagnostics.begin(key).unwrap();
        let batch = reads.batch.begin(key).unwrap();
        let first = reads.epic.begin(key).unwrap();
        let next = Key { seq: 2, ..key };
        let second = reads.epic.begin(next).unwrap();
        assert_eq!(first.check().unwrap_err(), CANCELLED);
        reads.epic.cancel(key);
        assert!(second.check().is_ok());
        reads.epic.cancel(next);
        assert_eq!(second.check().unwrap_err(), CANCELLED);
        assert!(reads.epic.begin(next).is_err());
        assert!([list, update, diagnostics, batch].iter().all(|f| f.check().is_ok()));
        assert!(!Arc::ptr_eq(&reads.inventories, &reads.epic_reports));
        let pending = reads.epic.begin(Key { seq: 3, ..key }).unwrap();
        let current = Key { page: reads.new_page(), seq: 1 };
        let active = reads.epic.begin(current).unwrap();
        assert_eq!(pending.check().unwrap_err(), CANCELLED);
        reads.epic.cancel(Key { seq: 99, ..key });
        assert!(reads.epic.begin(Key { seq: 100, ..key }).is_err());
        assert!(active.check().is_ok());
    }

    #[test]
    fn cancellation_before_work_and_a_late_cancel_never_revive_or_stop_the_wrong_preview() {
        let reads = Reads::default();
        let key = Key { page: reads.new_page(), seq: 3 };
        reads.preview.cancel(key);
        assert!(reads.preview.begin(key).is_err());
        let next = reads.preview.begin(Key { seq: 4, ..key }).unwrap();
        reads.preview.cancel(key);
        assert!(next.check().is_ok());
    }

    #[test]
    fn abandoning_a_reply_cannot_reuse_a_slot_while_its_worker_is_running() {
        tauri::async_runtime::block_on(async {
            let reads = Reads::default();
            let key = Key { page: reads.new_page(), seq: 1 };
            let flag = reads.preview.begin(key).unwrap();
            let (started, active) = tokio::sync::oneshot::channel();
            let (finish, wait) = std::sync::mpsc::channel();
            let mut work = Box::pin(flag.run(&reads.previews, move |_| {
                started.send(()).unwrap();
                wait.recv().unwrap();
                Ok(())
            }));
            poll_fn(|cx| {
                assert!(work.as_mut().poll(cx).is_pending());
                Poll::Ready(())
            }).await;
            active.await.unwrap();
            drop(work);
            reads.preview.cancel(key);
            assert!(reads.previews.try_acquire().is_err());
            assert!(reads.histories.try_acquire().is_ok());
            finish.send(()).unwrap();
            let _slot = reads.previews.acquire().await.unwrap();
        });
    }

    #[test]
    fn a_cancelled_waiter_never_walks_and_a_running_reader_cannot_publish_after_it_is_replaced() {
        tauri::async_runtime::block_on(async {
            let lane = Arc::new(Lane::default());
            lane.new_page(1);
            let permits = Arc::new(Semaphore::new(1));
            let key = Key { page: 1, seq: 1 };
            let first = lane.begin(key).unwrap();
            let l = lane.clone();
            let result = first.run(&permits, move |flag| {
                l.begin(Key { seq: 2, ..key })?;
                assert!(flag.load(Ordering::Relaxed));
                Ok(42)
            }).await;
            assert_eq!(result.unwrap_err(), CANCELLED);
            let held = permits.acquire().await.unwrap();
            let waiting = lane.begin(Key { seq: 3, ..key }).unwrap();
            let mut work = Box::pin(waiting.run(&permits, |_| -> Res<()> { panic!("stale waiter started") }));
            poll_fn(|cx| {
                assert!(work.as_mut().poll(cx).is_pending());
                Poll::Ready(())
            }).await;
            let latest = lane.begin(Key { seq: 4, ..key }).unwrap();
            poll_fn(|cx| {
                assert!(matches!(work.as_mut().poll(cx), Poll::Ready(Err(e)) if e == CANCELLED));
                Poll::Ready(())
            }).await;
            assert_eq!(permits.available_permits(), 0);
            drop(held);
            assert_eq!(latest.run(&permits, |_| Ok(12)).await.unwrap(), 12);
        });
    }
}
