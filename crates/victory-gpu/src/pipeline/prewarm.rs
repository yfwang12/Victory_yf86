//! Host pipelines made before the title creates their title pipelines
//! (`VICTORY_PREWARM`, on by default; `0`: off): those of the early list
//! (`library`, what earlier runs drew or dispatched with), from the
//! descriptions the book keeps (`known`, `known-pipelines.bin` and
//! `known-shaders.bin`), in the order frames first asked for them
//! (`super::order`).
//!
//! Why: the early list is started when the title creates a pipeline
//! (`make::early`), so nothing can start before then, and the early queue
//! runs in the order the title creates pipelines. In the Stable64 session of
//! 2026-11-27 the title created the world's pipelines 12 s before the world's
//! first frame (1,484 queued at 17:45:22), and that frame found 528 still
//! queued: 290 to 593 draws a frame were dropped for want of a host pipeline,
//! and some 140 a frame for two minutes after. Twenty seconds earlier, from
//! 17:44:56 to 17:45:17, about 230 pipelines known to take long were left,
//! which only a quarter of the 16 workers may take at once (`make::slow_limit`):
//! the others had nothing to do. Here the whole list is queued at the
//! title's first pipeline, from the book, and those workers make the world's
//! pipelines while the title is still in its menus.
//!
//! The pipeline queued here (`make::Pending`) is the title pipeline's own
//! once the title creates one that is the very same (`Pending::same`: the
//! same containers, the same graphics state): `adopt` hands it over, made or
//! queued, instead of a new one, so it is made once. A key the title created
//! first is left to the title's own (it was started at creation as before).
//! Nothing else changes: what a draw waits for and drops, the order of what
//! draws ask for (before any of these), the library, the driver's cache.
//!
//! shortcut: a pipeline made here and never created by the title this run is
//! kept to the run's end (at most the early list, `VICTORY_PREWARM_MAX`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::make::{self, Pending};

/// `VICTORY_PREWARM=0`: nothing is made before the title creates it.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PREWARM").is_none_or(|v| v != "0"))
}

/// At most this many (`VICTORY_PREWARM_MAX`, all of the early list if not
/// given).
fn most() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| std::env::var("VICTORY_PREWARM_MAX").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(usize::MAX))
}

/// The pipelines of the early list there are now, by key: queued here, or
/// created by the title first. Weak: a title pipeline let go lets its own go
/// as before; those queued here are held by [`HELD`].
static TABLE: Mutex<Option<HashMap<String, Weak<Pending>>>> = Mutex::new(None);
/// Those queued here, kept until the run ends (see the shortcut above).
static HELD: Mutex<Vec<Arc<Pending>>> = Mutex::new(Vec::new());

/// Since the start: queued here, handed to a title pipeline, keys the title
/// created first, keys the book does not hold whole, keys whose description
/// came back with another key, title pipelines whose key was here but which
/// were not the same.
static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const QUEUED: usize = 0;
const ADOPTED: usize = 1;
const TITLE_FIRST: usize = 2;
const NOT_IN_BOOK: usize = 3;
const OTHER_KEY: usize = 4;
const NOT_SAME: usize = 5;
/// Of [`ADOPTED`], those made already when the title created theirs (round
/// 11 statistics; the others were queued or being made).
const ADOPTED_MADE: usize = 6;

/// Queued here, and handed to title pipelines, since the start.
pub(super) fn counts() -> [u64; 2] {
    [COUNTS[QUEUED].load(Ordering::Relaxed), COUNTS[ADOPTED].load(Ordering::Relaxed)]
}

/// Since the start: queued here, handed over made, handed over queued or
/// being made, keys the title created first, title pipelines not the same.
pub(super) fn uses() -> [u64; 5] {
    let n = |i: usize| COUNTS[i].load(Ordering::Relaxed);
    let adopted = n(ADOPTED);
    let made = n(ADOPTED_MADE);
    [n(QUEUED), made, adopted.saturating_sub(made), n(TITLE_FIRST), n(NOT_SAME)]
}

fn table() -> std::sync::MutexGuard<'static, Option<HashMap<String, Weak<Pending>>>> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// At the title's creation of a pipeline, `p` made from what it passed: the
/// one to use, `p` or the very same one queued here earlier (or created
/// earlier by the title). The first call starts the prewarming.
pub(super) fn adopt(p: Arc<Pending>) -> Arc<Pending> {
    begin();
    if !on() || !p.makes() || !super::library::listed_early(p.key()) {
        return p;
    }
    let mut table = table();
    let table = table.get_or_insert_with(HashMap::new);
    if let Some(there) = table.get(p.key()).and_then(Weak::upgrade) {
        if there.same(&p) {
            COUNTS[ADOPTED].fetch_add(1, Ordering::Relaxed);
            if there.is_made() {
                COUNTS[ADOPTED_MADE].fetch_add(1, Ordering::Relaxed);
            }
            return there;
        }
        COUNTS[NOT_SAME].fetch_add(1, Ordering::Relaxed);
        return p;
    }
    table.insert(p.key().to_owned(), Arc::downgrade(&p));
    p
}

/// Starts the prewarming on a thread of its own, once.
static BOOK_FINISHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn begin() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if !on() {
            return;
        }
        let spawned = std::thread::Builder::new().name("victory-prewarm".into()).spawn(|| {
            // (Reading the book; the making is the workers'.)
            // SAFETY: a plain call on our own thread.
            unsafe {
                use windows::Win32::System::Threading::*;
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            run();
            BOOK_FINISHED.store(true, Ordering::Release);
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no pipeline prewarming");
            BOOK_FINISHED.store(true, Ordering::Release);
        }
    });
}

/// Retain the actual host PSOs in this process for the title to adopt.
/// Without a first-use book, the title starts collecting entries immediately.
pub(super) fn before_title() {
    let Some(seconds) = std::env::var("VICTORY_STARTUP_PSO_SECONDS").ok()
        .and_then(|s| s.parse::<u64>().ok()).filter(|v| *v > 0) else { return };
    if !on() || !super::library::folder().is_some_and(|d|
        ["early-pipelines.txt", "known-pipelines.bin", "known-shaders.bin"].iter()
            .all(|f| d.join(f).is_file())) { return }
    if crate::host::host().is_none() { return }
    let started = std::time::Instant::now();
    let budget = std::time::Duration::from_secs(seconds.min(600));
    println!("Preparing previously used pipelines for this session...");
    let mut report = started;
    begin();
    while started.elapsed() < budget {
        if BOOK_FINISHED.load(Ordering::Acquire) && make::waiting() == 0 { break }
        if report.elapsed().as_secs() >= 10 {
            let queued = COUNTS[QUEUED].load(Ordering::Relaxed);
            let remaining = make::waiting();
            println!("Pipelines processed: {} of {queued} ({remaining} pending)", queued.saturating_sub(remaining));
            report = std::time::Instant::now();
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    tracing::info!(elapsed_ms = started.elapsed().as_millis() as u64,
        book_finished = BOOK_FINISHED.load(Ordering::Acquire),
        queued = COUNTS[QUEUED].load(Ordering::Relaxed), remaining = make::waiting(),
        "in-process pipeline preparation before title entry");
}

/// Queues the early list's pipelines from the book, in the list's order.
fn run() {
    let began = std::time::Instant::now();
    let Some(dir) = super::library::folder() else { return };
    let mut keys = super::library::early_in_order();
    let wanted = keys.len();
    keys.truncate(most());
    super::known::described(&dir, &keys, |key, found| {
        let Some((shaders, graphics)) = found else {
            COUNTS[NOT_IN_BOOK].fetch_add(1, Ordering::Relaxed);
            return;
        };
        let p = Arc::new(Pending::new(shaders, graphics));
        if p.key() != key {
            // (A book of another form of the key: left to the title.)
            COUNTS[OTHER_KEY].fetch_add(1, Ordering::Relaxed);
            return;
        }
        {
            let mut table = table();
            let table = table.get_or_insert_with(HashMap::new);
            if table.get(key).and_then(Weak::upgrade).is_some() {
                COUNTS[TITLE_FIRST].fetch_add(1, Ordering::Relaxed);
                return;
            }
            table.insert(key.to_owned(), Arc::downgrade(&p));
        }
        if make::prewarm(&p) {
            COUNTS[QUEUED].fetch_add(1, Ordering::Relaxed);
        }
        HELD.lock().unwrap_or_else(|e| e.into_inner()).push(p);
    });
    let n = |i: usize| COUNTS[i].load(Ordering::Relaxed);
    tracing::info!(
        wanted,
        looked_at = keys.len(),
        queued = n(QUEUED),
        title_first = n(TITLE_FIRST),
        not_in_book = n(NOT_IN_BOOK),
        other_key = n(OTHER_KEY),
        adopted_so_far = n(ADOPTED),
        ms = began.elapsed().as_millis() as u64,
        "pipelines prewarmed from the book (VICTORY_PREWARM=0: none)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A title pipeline that is one queued here gets that one; another title
    /// pipeline with another state keeps its own; one off the early list is
    /// never put in the table.
    #[test]
    fn the_title_gets_the_very_same_pending_once_listed() {
        let shader = super::super::shader("compute", b"prewarm adoption test container");
        let first = Arc::new(Pending::new(vec![shader.clone()], None));
        let key = first.key().to_owned();
        // Not on the early list yet: left alone.
        let alone = adopt(first.clone());
        assert!(Arc::ptr_eq(&alone, &first));
        super::super::library::note_used(&key);
        assert!(Arc::ptr_eq(&adopt(first.clone()), &first));
        let again = Arc::new(Pending::new(vec![shader], None));
        assert!(again.same(&first));
        let adopted = adopt(again.clone());
        assert!(Arc::ptr_eq(&adopted, &first));
        assert!(!Arc::ptr_eq(&adopted, &again));
        assert!(counts()[1] >= 1);
        // Let go by the title: the next one is its own again.
        drop((alone, adopted, first));
        let later = Arc::new(Pending::new(vec![super::super::shader("compute", b"prewarm adoption test container")], None));
        assert!(Arc::ptr_eq(&adopt(later.clone()), &later));
    }

    #[test]
    fn other_containers_are_not_the_same() {
        let a = Pending::new(vec![super::super::shader("compute", b"prewarm same test a")], None);
        let b = Pending::new(vec![super::super::shader("compute", b"prewarm same test b")], None);
        assert!(!a.same(&b));
        assert!(a.same(&Pending::new(vec![super::super::shader("compute", b"prewarm same test a")], None)));
    }
}
