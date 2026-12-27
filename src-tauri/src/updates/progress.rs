//! One consumed offer owns one sequence. The plugin alone downloads and verifies the bytes.
use crate::{Res, read_job::Key};
use serde::Serialize;
use std::time::{Duration, Instant};

pub(super) const CANCELLED: &str = "UPDATE_CANCELLED";
const SAFE: u64 = (1 << 53) - 1;
const PERIOD: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Checking,
    Download,
    Verifying,
    PreparingInstall,
    Installing,
    Blocked,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Event {
    page: u64,
    attempt: u64,
    seq: u64,
    phase: Phase,
    received: Option<u64>,
    total: Option<u64>,
    error_code: Option<&'static str>,
}

pub(super) struct Progress<F> {
    emit: F,
    event: Event,
    last: Option<Instant>,
    dirty: bool,
    invalid: bool,
    finished: bool,
    lost: bool,
}

impl<F: FnMut(Event) -> bool> Progress<F> {
    pub(super) fn start(read: Key, emit: F) -> Res<Self> {
        let (page, attempt) = read.parts();
        if !(1..=SAFE).contains(&page) || !(1..=SAFE).contains(&attempt) {
            return Err(CANCELLED.into());
        }
        let mut progress = Self {
            emit,
            event: Event {
                page,
                attempt,
                seq: 0,
                phase: Phase::Checking,
                received: None,
                total: None,
                error_code: None,
            },
            last: None,
            dirty: false,
            invalid: false,
            finished: false,
            lost: false,
        };
        progress.send(Phase::Checking)?;
        Ok(progress)
    }

    pub(super) fn connected(&self) -> bool {
        !self.lost
    }

    fn send(&mut self, phase: Phase) -> Res<()> {
        if self.lost || self.event.seq == SAFE {
            return Err(CANCELLED.into());
        }
        self.event.seq += 1;
        self.event.phase = phase;
        if !(self.emit)(self.event) {
            self.lost = true;
            return Err(CANCELLED.into());
        }
        Ok(())
    }

    // Only closed-vocabulary codes can cross either the event or the command boundary.
    pub(super) fn check<T>(&mut self, result: Res<T>) -> Res<T> {
        let Err(reason) = result else { return result };
        const BLOCKED: [&str; 7] = [
            "portable",
            "helper",
            "operation",
            "trace",
            "batch",
            "restorePoint",
            "otherInstance",
        ];
        const FAILED: [&str; 7] = [
            super::CHANGED,
            "UPDATE_WITHDRAWN",
            "UPDATE_CHECK",
            "UPDATE_DOWNLOAD",
            "UPDATE_VERIFY",
            "UPDATE_INSTALL",
            CANCELLED,
        ];
        let (phase, code) = if let Some(&code) = BLOCKED.iter().find(|&&code| reason == code) {
            (Phase::Blocked, code)
        } else {
            (
                Phase::Failed,
                FAILED
                    .into_iter()
                    .find(|&code| reason == code)
                    .unwrap_or("unknown"),
            )
        };
        self.event.error_code = Some(code);
        self.send(phase)?;
        Err(code.into())
    }

    pub(super) fn chunk(&mut self, size: usize, total: Option<u64>, now: Instant) {
        if self.lost || self.invalid {
            return;
        }
        let next = self.event.received.unwrap_or(0).checked_add(size as u64);
        self.event.received = next.filter(|&n| n <= SAFE);
        self.invalid = self.finished
            || self.event.received.is_none()
            || self.last.is_some() && self.event.total != total
            || total.is_some_and(|n| n == 0 || n > SAFE || next.is_some_and(|count| count > n));
        self.event.total = if self.invalid { None } else { total };
        self.dirty = true;
        if self
            .last
            .is_none_or(|last| now.duration_since(last) >= PERIOD)
        {
            self.last = Some(now);
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.dirty {
            self.dirty = false;
            // The updater callbacks cannot return an error. A failed send permanently closes this attempt.
            let _ = self.send(Phase::Download);
        }
    }

    // Updater 2.14.1 calls this on clean EOF immediately before checking the signature.
    pub(super) fn eof(&mut self) {
        self.flush();
        self.invalid |= self.finished
            || self.event.received.unwrap_or(0) == 0
            || self.event.total.is_some() && self.event.total != self.event.received;
        self.finished = true;
        if !self.invalid {
            let _ = self.send(Phase::Verifying);
        }
    }

    // Consuming self and the install callback makes a second hand-off impossible.
    pub(super) fn handoff(
        mut self,
        verified: Option<Vec<u8>>,
        ready: impl Fn() -> Res<()>,
        live: impl FnOnce() -> bool,
        install: impl FnOnce(Vec<u8>) -> Res<()>,
    ) -> Res<()> {
        self.flush();
        if self.lost {
            return Err(CANCELLED.into());
        }
        if !self.finished || self.invalid {
            return self.check(Err("UPDATE_DOWNLOAD".into()));
        }
        let Some(bytes) = verified else {
            return self.check(Err("UPDATE_VERIFY".into()));
        };
        if self.event.received != Some(bytes.len() as u64) {
            return self.check(Err("UPDATE_DOWNLOAD".into()));
        }
        self.send(Phase::PreparingInstall)?;
        self.check(ready())?;
        self.send(Phase::Installing)?;
        // Emitting to the WebView can wait on its UI thread. Recheck activity even across that gap.
        self.check(ready())?;
        if !live() {
            return Err(CANCELLED.into());
        }
        self.check(install(bytes).map_err(|_| "UPDATE_INSTALL".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_job::Reads;
    use crate::updates::{CHANGED, Offers, Package, offer::Offer};
    use serde_json::json;

    fn key(page: u64, seq: u64) -> Key {
        serde_json::from_value(json!({"page":page,"seq":seq})).unwrap()
    }

    fn track(events: &mut Vec<Event>) -> Progress<impl FnMut(Event) -> bool> {
        Progress::start(key(4, 2), |e| {
            events.push(e);
            true
        })
        .unwrap()
    }

    #[test]
    fn known_and_missing_lengths_preserve_the_first_sample_and_flush_the_last() {
        for total in [Some(10), None] {
            let mut events = Vec::new();
            let mut progress = track(&mut events);
            let start = Instant::now();
            let mut installs = 0;
            for n in 0..10 {
                progress.chunk(1, total, start + Duration::from_millis(n * 20));
            }
            progress.eof();
            let bytes = vec![3; 10];
            progress
                .handoff(
                    Some(bytes.clone()),
                    || Ok(()),
                    || true,
                    |data| {
                        assert_eq!(data, bytes);
                        installs += 1;
                        Ok(())
                    },
                )
                .unwrap();
            assert_eq!(installs, 1);
            let expected = [
                ("checking", None),
                ("download", Some(1)),
                ("download", Some(6)),
                ("download", Some(10)),
                ("verifying", Some(10)),
                ("preparingInstall", Some(10)),
                ("installing", Some(10)),
            ];
            assert_eq!(events.len(), expected.len());
            for (i, (phase, received)) in expected.into_iter().enumerate() {
                let total = if i == 0 { None } else { total };
                assert_eq!(
                    serde_json::to_value(events[i]).unwrap(),
                    json!({
                        "page":4,"attempt":2,"seq":i+1,"phase":phase,
                        "received":received,"total":total,"errorCode":null
                    })
                );
            }
        }
    }

    #[test]
    fn interrupting_first_or_last_chunk_and_bad_signatures_never_install() {
        for (size, eof, code) in [
            (0, false, "UPDATE_DOWNLOAD"),
            (1, false, "UPDATE_DOWNLOAD"),
            (3, false, "UPDATE_DOWNLOAD"),
            (3, true, "UPDATE_VERIFY"),
        ] {
            let mut events = Vec::new();
            let mut progress = track(&mut events);
            let start = Instant::now();
            for _ in 0..size {
                progress.chunk(1, Some(3), start);
            }
            if eof {
                progress.eof();
            }
            let mut installs = 0;
            let result = progress.handoff(
                None,
                || Ok(()),
                || true,
                |_| {
                    installs += 1;
                    Ok(())
                },
            );
            assert_eq!(installs, 0);
            assert_eq!(result, Err(code.into()));
            let end = events.last().unwrap();
            assert_eq!(end.phase, Phase::Failed);
            assert_eq!(end.error_code, Some(code));
            assert_eq!(end.received.unwrap_or(0), size);
            assert_eq!(events.iter().any(|e| e.phase == Phase::Verifying), eof);
            assert!(!events.iter().any(|e| e.phase == Phase::PreparingInstall));
        }
    }

    #[test]
    fn zero_incomplete_inconsistent_or_overflowed_counts_stop_even_a_successful_callback() {
        for (sizes, len) in [
            (vec![], 0),
            (vec![(0, None)], 0),
            (vec![(1, Some(0))], 1),
            (vec![(1, Some(2))], 1),
            (vec![(2, Some(1))], 2),
            (vec![(1, None)], 2),
            (vec![(1, Some(2)), (1, None)], 2),
            (vec![(1, None), (1, Some(2))], 2),
            (vec![(1, Some(2)), (1, Some(3))], 2),
            (vec![(1, Some(SAFE + 1))], 1),
            (vec![(1, None), (usize::MAX, None)], 1),
        ] {
            let mut events = Vec::new();
            let mut progress = track(&mut events);
            let start = Instant::now();
            for (size, total) in sizes {
                progress.chunk(size, total, start);
            }
            progress.eof();
            let mut installs = 0;
            let result = progress.handoff(
                Some(vec![0; len]),
                || Ok(()),
                || true,
                |_| {
                    installs += 1;
                    Ok(())
                },
            );
            assert_eq!(installs, 0);
            assert_eq!(result, Err("UPDATE_DOWNLOAD".into()));
            assert!(events.iter().all(|e| {
                e.total
                    .is_none_or(|t| t > 0 && t <= SAFE && e.received.is_some_and(|n| n <= t))
            }));
            assert!(events.iter().all(|e| e.received.is_none_or(|n| n <= SAFE)));
            assert_eq!(events.last().unwrap().phase, Phase::Failed);
        }
        let mut events = Vec::new();
        {
            let mut progress = track(&mut events);
            progress.chunk(1, Some(2), Instant::now());
            progress.chunk(1, None, Instant::now());
            progress.eof();
        }
        let last = events.last().unwrap();
        assert_eq!((last.received, last.total), (Some(2), None));
    }

    #[test]
    fn a_new_blocker_during_download_or_lost_delivery_prevents_handoff() {
        for blocker in [
            "helper",
            "batch",
            "portable",
            "trace",
            "operation",
            "restorePoint",
            "otherInstance",
        ] {
            let mut events = Vec::new();
            let mut progress = track(&mut events);
            progress.chunk(1, None, Instant::now());
            progress.eof();
            let mut installs = 0;
            let result = progress.handoff(
                Some(vec![1]),
                || Err(blocker.into()),
                || true,
                |_| {
                    installs += 1;
                    Ok(())
                },
            );
            assert_eq!(installs, 0);
            assert_eq!(result, Err(blocker.into()));
            let end = events.last().unwrap();
            assert_eq!(end.phase, Phase::Blocked);
            assert_eq!(end.error_code, Some(blocker));
            assert!(!events.iter().any(|e| e.phase == Phase::Installing));
        }
        let mut events = Vec::new();
        let mut progress = track(&mut events);
        progress.chunk(1, None, Instant::now());
        progress.eof();
        let busy = std::cell::Cell::new(false);
        let mut installs = 0;
        let result = progress.handoff(
            Some(vec![1]),
            || {
                if busy.replace(true) {
                    Err("helper".into())
                } else {
                    Ok(())
                }
            },
            || true,
            |_| {
                installs += 1;
                Ok(())
            },
        );
        assert_eq!(result, Err("helper".into()));
        assert_eq!(installs, 0);
        for cut in 1..=6 {
            let mut delivered = 0;
            let mut installs = 0;
            let outcome = Progress::start(key(1, 1), |event| {
                delivered += 1;
                event.seq != cut
            })
            .and_then(|mut progress| {
                progress.chunk(1, None, Instant::now());
                progress.eof();
                progress.handoff(
                    Some(vec![1]),
                    || Ok(()),
                    || cut != 6,
                    |_| {
                        installs += 1;
                        Ok(())
                    },
                )
            });
            assert_eq!(outcome, Err(CANCELLED.into()));
            assert_eq!(installs, 0);
            assert_eq!(delivered, cut.min(5));
        }
    }

    #[test]
    fn a_consumed_offer_cannot_be_retried_after_a_change_cancellation_or_handoff() {
        for action in ["changed", "cancel", "reload", "install"] {
            let reads = Reads::default();
            let offers = Offers::default();
            let read = key(reads.new_page(), 1);
            let flag = reads.updates.begin(read).unwrap();
            let package = || Package {
                owner: 1,
                offer: Offer::new("1.0", "2.0", None),
                url: "fixture".into(),
                signature: "fixture".into(),
            };
            offers.show(read, &flag, Some(package())).unwrap();
            let mut installs = 0;
            let mut events = Vec::new();
            let mut request = |owner| -> Res<()> {
                let _exclusive = offers.installing.try_lock().map_err(|_| "operation")?;
                let flag = reads.updates.follow(read).map_err(|_| CHANGED)?;
                let shown = offers.take(read, &flag, "2.0", owner)?;
                let live = || flag.check().is_ok();
                let mut progress = Progress::start(read, |e| {
                    events.push(e);
                    live()
                })?;
                let mut fresh = package();
                if action == "changed" {
                    fresh.signature = "changed".into();
                }
                progress.check(shown.confirm(&fresh))?;
                progress.chunk(1, None, Instant::now());
                progress.eof();
                progress.handoff(
                    Some(vec![1]),
                    || {
                        match action {
                            "cancel" => offers.cancel(&reads, read),
                            "reload" => {
                                reads.new_page();
                            }
                            _ => (),
                        }
                        Ok(())
                    },
                    live,
                    |_| {
                        installs += 1;
                        Ok(())
                    },
                )
            };
            assert!(request(2).is_err());
            let first = request(1);
            assert!(request(1).is_err());
            let expected = match action {
                "changed" => Err("UPDATE_CHANGED".into()),
                "install" => Ok(()),
                _ => Err(CANCELLED.into()),
            };
            assert_eq!(first, expected);
            assert_eq!(installs, usize::from(action == "install"));
            assert_eq!(
                events.iter().filter(|e| e.phase == Phase::Checking).count(),
                1
            );
        }
    }

    #[test]
    fn raw_failures_and_unsafe_keys_never_cross_the_event_boundary() {
        for read in [key(0, 1), key(1, 0), key(SAFE + 1, 1), key(1, SAFE + 1)] {
            assert!(Progress::start(read, |_| panic!("invalid key")).is_err());
        }
        let mut events = Vec::new();
        for (error, expected) in [
            ("private fixture path", "unknown"),
            ("UPDATE_CHECK", "UPDATE_CHECK"),
            ("UPDATE_WITHDRAWN", "UPDATE_WITHDRAWN"),
        ] {
            let mut progress = track(&mut events);
            assert_eq!(
                progress.check::<()>(Err(error.into())),
                Err(expected.into())
            );
        }
        let mut progress = track(&mut events);
        progress.chunk(1, None, Instant::now());
        progress.eof();
        let result = progress.handoff(
            Some(vec![1]),
            || Ok(()),
            || true,
            |_| Err("private fixture path".into()),
        );
        assert_eq!(result, Err("UPDATE_INSTALL".into()));
        assert_eq!(events.last().unwrap().error_code, Some("UPDATE_INSTALL"));
        assert!(!serde_json::to_string(&events).unwrap().contains("private"));
    }
}
