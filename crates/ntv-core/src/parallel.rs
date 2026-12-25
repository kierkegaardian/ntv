//! Bounded, order-preserving parallel work for whole-tree reading and
//! content installation (standard library only).
//!
//! Items are claimed strictly in order by at most `workers()` threads. Once an
//! item fails, no later item is started; every earlier item has already been
//! claimed and finishes. The reported error is therefore the first one in item
//! order, exactly what a sequential loop would stop at, whichever thread
//! finished first. Callers bound how many items (and so how many open files
//! and results) are in flight at once.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::{Error, Result};

/// Upper bound on worker threads, whatever the machine reports. The work is
/// mostly waiting on fsync, which overlaps well beyond the core count, but
/// each worker holds a few open files and one 64 KiB read buffer.
pub(crate) const MAX_WORKERS: usize = 16;
/// Diagnostic override of the worker count (1 = sequential).
const WORKERS_VARIABLE: &str = "NTV_HASH_WORKERS";

/// The worker count: `NTV_HASH_WORKERS` when set (1 to `MAX_WORKERS`; any
/// other value fails), otherwise the available parallelism, capped. A failed
/// parallelism query fails too.
pub(crate) fn workers() -> Result<usize> {
    workers_from(
        std::env::var_os(WORKERS_VARIABLE),
        std::thread::available_parallelism,
    )
}

fn workers_from(
    value: Option<std::ffi::OsString>,
    available: impl FnOnce() -> std::io::Result<std::num::NonZeroUsize>,
) -> Result<usize> {
    match value {
        Some(value) => value
            .to_str()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (1..=MAX_WORKERS).contains(n))
            .ok_or_else(|| {
                Error::Message(format!(
                    "{WORKERS_VARIABLE} must be a whole number from 1 to {MAX_WORKERS}"
                ))
            }),
        None => Ok(available()?.get().min(MAX_WORKERS)),
    }
}

/// The outcome of `ordered`: results before the first failure (in item
/// order), that failure, and results of later items that had already
/// started. Callers must release `after` the way a sequential loop that
/// stopped at the failure would never have produced it. `failed_at` is the
/// index of the item whose failure is reported (none when no thread could be
/// started).
pub(crate) struct Ordered<R> {
    pub done: Vec<R>,
    pub error: Option<Error>,
    pub failed_at: Option<usize>,
    pub after: Vec<R>,
}

/// Runs `work` on every item with up to `threads` threads (1 runs inline).
pub(crate) fn ordered<T, R, F>(items: &[T], threads: usize, work: F) -> Ordered<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> Result<R> + Sync,
{
    let mut outcome = Ordered {
        done: Vec::with_capacity(items.len()),
        error: None,
        failed_at: None,
        after: Vec::new(),
    };
    let threads = threads.clamp(1, MAX_WORKERS).min(items.len().max(1));
    if threads == 1 {
        for (index, item) in items.iter().enumerate() {
            match work(item) {
                Ok(result) => outcome.done.push(result),
                Err(error) => {
                    outcome.error = Some(error);
                    outcome.failed_at = Some(index);
                    break;
                }
            }
        }
        return outcome;
    }
    let next = AtomicUsize::new(0);
    // Exclusive bound: no item at or after it is started. A failed item
    // lowers it to its own index; a failed thread start lowers it to 0.
    let stop = AtomicUsize::new(usize::MAX);
    // Workers start claiming only once every thread has been started.
    let started = AtomicBool::new(false);
    let mut slots: Vec<Option<Result<R>>> = (0..items.len()).map(|_| None).collect();
    let mut spawn_error = None;
    std::thread::scope(|scope| {
        let run = || {
            while !started.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            let mut produced = Vec::new();
            loop {
                let index = next.fetch_add(1, Ordering::SeqCst);
                if index >= items.len() || index >= stop.load(Ordering::SeqCst) {
                    return (produced, None);
                }
                // A panic stops later items as a failure does; it is raised
                // again once every worker has finished.
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&items[index])));
                if !matches!(result, Ok(Ok(_))) {
                    stop.fetch_min(index, Ordering::SeqCst);
                }
                #[cfg(test)]
                if result.is_err() {
                    tests::PANIC_STOPPED.store(true, Ordering::SeqCst);
                }
                match result {
                    Ok(result) => produced.push((index, result)),
                    Err(panic) => return (produced, Some((index, panic))),
                }
            }
        };
        let mut handles = Vec::with_capacity(threads);
        for _number in 0..threads {
            #[cfg(test)]
            let spawned = tests::spawn(_number, scope, run);
            #[cfg(not(test))]
            let spawned = std::thread::Builder::new().spawn_scoped(scope, run);
            match spawned {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    // Fail closed: start nothing at all.
                    stop.store(0, Ordering::SeqCst);
                    spawn_error = Some(Error::from(error));
                    break;
                }
            }
        }
        started.store(true, Ordering::SeqCst);
        let mut panics = Vec::new();
        for handle in handles {
            // Workers catch their panics, so joining cannot fail.
            if let Ok((produced, panic)) = handle.join() {
                for (index, result) in produced {
                    slots[index] = Some(result);
                }
                panics.extend(panic);
            }
        }
        if let Some((_, panic)) = panics.into_iter().min_by_key(|(index, _)| *index) {
            std::panic::resume_unwind(panic);
        }
    });
    if let Some(error) = spawn_error {
        outcome.error = Some(error);
        outcome.after = slots.into_iter().flatten().filter_map(Result::ok).collect();
        return outcome;
    }
    for (index, slot) in slots.into_iter().enumerate() {
        match (slot, outcome.error.is_some()) {
            (Some(Ok(result)), false) => outcome.done.push(result),
            (Some(Err(error)), false) => {
                outcome.error = Some(error);
                outcome.failed_at = Some(index);
            }
            (Some(Ok(result)), true) => outcome.after.push(result),
            (Some(Err(_)) | None, true) => {}
            // Every item before the first failure is always claimed.
            (None, false) => {
                outcome.error = Some(Error::Message("parallel work was incomplete".into()));
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// Thread start number that fails, on this (calling) thread only.
        static FAIL_SPAWN: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub(super) fn spawn<'scope, 'env, F, T>(
        number: usize,
        scope: &'scope std::thread::Scope<'scope, 'env>,
        run: F,
    ) -> std::io::Result<std::thread::ScopedJoinHandle<'scope, T>>
    where
        F: FnOnce() -> T + Send + 'scope,
        T: Send + 'scope,
    {
        if FAIL_SPAWN.with(Cell::get) == Some(number) {
            return Err(std::io::Error::other("injected thread start failure"));
        }
        std::thread::Builder::new().spawn_scoped(scope, run)
    }

    /// Set once a worker's panic has lowered the stop bound.
    pub(super) static PANIC_STOPPED: AtomicBool = AtomicBool::new(false);

    #[test]
    fn a_panic_stops_later_items_and_is_raised_again() {
        let items: Vec<usize> = (0..256).collect();
        let (entered, late) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let panicked = std::panic::catch_unwind(|| {
            ordered(&items, 8, |&i| {
                if i == 0 {
                    // Items 1 to 7 (one per other worker) are running.
                    while entered.load(Ordering::SeqCst) < 7 {
                        std::thread::yield_now();
                    }
                    panic!("item 0");
                }
                if i >= 8 {
                    late.fetch_add(1, Ordering::SeqCst);
                    return Ok(i);
                }
                entered.fetch_add(1, Ordering::SeqCst);
                // Held until the panic has stopped later items (or 10 s).
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while !PANIC_STOPPED.load(Ordering::SeqCst) && std::time::Instant::now() < deadline
                {
                    std::thread::yield_now();
                }
                Ok(i)
            })
        });
        let Err(payload) = panicked else {
            panic!("the panic must be raised again");
        };
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"item 0"));
        assert!(PANIC_STOPPED.load(Ordering::SeqCst));
        assert_eq!(
            late.load(Ordering::SeqCst),
            0,
            "no item starts after the panic"
        );
    }

    #[test]
    fn a_failed_thread_start_starts_no_work() {
        let items: Vec<usize> = (0..64).collect();
        let entered = AtomicUsize::new(0);
        FAIL_SPAWN.with(|f| f.set(Some(1)));
        let outcome = ordered(&items, 4, |&i| {
            entered.fetch_add(1, Ordering::SeqCst);
            Ok(i)
        });
        FAIL_SPAWN.with(|f| f.set(None));
        assert_eq!(entered.load(Ordering::SeqCst), 0, "no item may start");
        assert!(matches!(outcome.error, Some(Error::Io(_))));
        assert!(outcome.failed_at.is_none() && outcome.done.is_empty());
        assert!(outcome.after.is_empty());
    }

    #[test]
    fn results_keep_item_order_and_the_first_error_wins() {
        let items: Vec<usize> = (0..500).collect();
        for threads in [1, 2, 8] {
            let all = ordered(&items, threads, |&i| Ok(i * 2));
            assert!(all.error.is_none());
            assert_eq!(all.done, items.iter().map(|i| i * 2).collect::<Vec<_>>());
            // Later failures finish first; the earliest is still reported.
            let failed = ordered(&items, threads, |&i| {
                if i == 300 || i == 301 || i == 450 {
                    if i != 300 {
                        return Err(Error::Message(format!("item {i}")));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    return Err(Error::Message("item 300".into()));
                }
                Ok(i)
            });
            assert!(matches!(&failed.error, Some(Error::Message(m)) if m == "item 300"));
            assert_eq!(failed.failed_at, Some(300));
            assert_eq!(failed.done, (0..300).collect::<Vec<_>>());
            // Only items already started when the failure was recorded
            // (how many depends on scheduling) finish after it.
            assert!(failed.after.iter().all(|&i| i > 300) && failed.after.is_sorted());
        }
    }

    #[test]
    fn worker_count_is_bounded_and_overrides_fail_closed() {
        let n = workers().unwrap();
        assert!((1..=MAX_WORKERS).contains(&n));
        let cores = |n: usize| move || Ok(std::num::NonZeroUsize::new(n).unwrap());
        assert_eq!(workers_from(None, cores(64)).unwrap(), MAX_WORKERS);
        assert_eq!(workers_from(None, cores(3)).unwrap(), 3);
        assert_eq!(workers_from(Some("1".into()), cores(64)).unwrap(), 1);
        for bad in ["0", "17", "x", ""] {
            assert!(workers_from(Some(bad.into()), cores(4)).is_err(), "{bad}");
        }
        // A failed query fails; it is never taken as one worker.
        let failed = || Err(std::io::Error::other("no cpu count"));
        assert!(matches!(workers_from(None, failed), Err(Error::Io(_))));
        assert_eq!(
            ordered::<usize, usize, _>(&[], 8, |&i| Ok(i)).done,
            Vec::<usize>::new()
        );
    }
}
