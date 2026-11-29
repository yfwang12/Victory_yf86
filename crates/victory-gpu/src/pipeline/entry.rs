//! Statistics of the world's entry (round 11): what the prewarming
//! (`super::prewarm`) changes there, measured the same way with it on and
//! off. Counts and log lines only: nothing here decides anything.
//!
//! The world's first frame is the first frame that ran `VICTORY_WORLD_DRAWS`
//! draws or more on the host (1,000 if not given: menus run under 20, the
//! loading screens under 300, the world's first frames 2,800 and more in the
//! sessions of 2026-11-27/28). At it, one line: the process's age, the frame,
//! the pipelines still to be made, and of those queued how many have static
//! samplers (`library::kind`, as made in an earlier run: the first run of
//! this build knows none). Then a line 30 s and 120 s after it, and one when
//! no pipeline is left to make. Each line holds what happened since the
//! world's first frame (draws dropped, askings for a host pipeline that found
//! none made, by kind and by who queued it, first draws ready or not) and
//! the totals since the start (the library's ways and their times, the
//! prewarming's), so that runs can be laid side by side
//! (`SM86-4K\analyze-world-entry.py`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use super::make::{self, Pending};

/// The draws a frame runs on the host from which it is the world's.
fn threshold() -> u64 {
    static AT: OnceLock<u64> = OnceLock::new();
    *AT.get_or_init(|| std::env::var("VICTORY_WORLD_DRAWS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(1000))
}

/// The world's first frame: when, and its number.
static WORLD: OnceLock<(Instant, u64)> = OnceLock::new();

/// Seconds after the world's first frame of the two report lines.
const SPANS: [u64; 2] = [30, 120];
/// Reports written ([`SPANS`] by bit, and bit 2: nothing left to make).
static REPORTED: AtomicU64 = AtomicU64::new(0);

/// Since the world's first frame, within each of [`SPANS`]: askings for a
/// host pipeline that found it not made (and still not made after the
/// frame's wait), by kind (static samplers, none, not known) and by who
/// queued it (the prewarming, the title): index `kind * 2 + title`.
static NOT_MADE: [[AtomicU64; 6]; 2] = [const { [const { AtomicU64::new(0) }; 6] }; 2];
/// Distinct pipelines among [`NOT_MADE`]'s askings (each counted at its
/// first such asking in each span), same index.
static NOT_MADE_PIPELINES: [[AtomicU64; 6]; 2] = [const { [const { AtomicU64::new(0) }; 6] }; 2];

/// First draws of a pipeline (its first asking): `[before the world, within
/// SPANS[1] of it][prewarmed, title][made already, made within the frame's
/// wait, not made]`.
static FIRST: [[[AtomicU64; 3]; 2]; 2] = [const { [const { [const { AtomicU64::new(0) }; 3] }; 2] }; 2];

/// Whole makings (translation, root signature and the library's way) since
/// the start, by the library's way (`library::PATH_STATIC` and on; 0: none,
/// refused before it): count, microseconds.
static MADE: [[AtomicU64; 2]; 5] = [const { [const { AtomicU64::new(0) }; 2] }; 5];

/// The draws dropped (`crate::draw::dropped_total`) at the world's first
/// frame.
static DROPPED_AT_WORLD: AtomicU64 = AtomicU64::new(0);

/// A whole making done by a worker (or a draw's thread), of the library's
/// way `path`.
pub(super) fn made(path: usize, took: Duration) {
    let n = &MADE[path.min(4)];
    n[0].fetch_add(1, Ordering::Relaxed);
    n[1].fetch_add(took.as_micros() as u64, Ordering::Relaxed);
}

/// The time since the world's first frame, if there was one.
fn since_world() -> Option<Duration> {
    WORLD.get().map(|(at, _)| at.elapsed())
}

/// Of a pipeline's key: 0 static samplers, 1 none, 2 not known.
fn kind_of(key: &str) -> usize {
    match super::library::kind(key) {
        Some(true) => 0,
        Some(false) => 1,
        None => 2,
    }
}

/// A pipeline's first asking: whether it was made then, and after the
/// frame's wait.
pub(super) fn first_use(p: &Pending, made_before: bool, made_after: bool) {
    let when = match since_world() {
        None => 0,
        Some(t) if t < Duration::from_secs(SPANS[1]) => 1,
        Some(_) => return,
    };
    let who = usize::from(!p.prewarmed.load(Ordering::Relaxed));
    let how = if made_before {
        0
    } else if made_after {
        1
    } else {
        2
    };
    FIRST[when][who][how].fetch_add(1, Ordering::Relaxed);
}

/// An asking that found no host pipeline made (after the frame's wait).
pub(super) fn not_made(p: &Arc<Pending>) {
    let Some(t) = since_world() else { return };
    if t >= Duration::from_secs(SPANS[1]) {
        return;
    }
    // The kind, looked up once per pipeline (no lock after).
    let kind = match p.stat_kind.load(Ordering::Relaxed) {
        0 => {
            let kind = kind_of(p.key());
            p.stat_kind.store(kind as u8 + 1, Ordering::Relaxed);
            kind
        }
        k => usize::from(k - 1),
    };
    let at = kind * 2 + usize::from(!p.prewarmed.load(Ordering::Relaxed));
    for (span, &secs) in SPANS.iter().enumerate() {
        if t < Duration::from_secs(secs) {
            NOT_MADE[span][at].fetch_add(1, Ordering::Relaxed);
            // Distinct pipelines: the first time a span sees this one.
            let bit = 1u8 << span;
            if p.stat_seen.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                NOT_MADE_PIPELINES[span][at].fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// The process's age in milliseconds (from its creation, as the system
/// keeps it), or `None`.
fn process_age_ms() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user, mut now) = (zero, zero, zero, zero, zero);
    // SAFETY: plain queries into locals.
    let ok = unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) != 0
    };
    if !ok {
        return None;
    }
    // SAFETY: as above.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // (100 ns ticks.)
    Some(ticks(now).saturating_sub(ticks(created)) / 10_000)
}

/// Once a frame, at its present: `frame` and the draws run on the host so
/// far.
pub(crate) fn frame(frame: u64, drawn: u64) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let draws = drawn.saturating_sub(LAST.swap(drawn, Ordering::Relaxed));
    if WORLD.get().is_none() {
        if draws >= threshold() && WORLD.set((Instant::now(), frame)).is_ok() {
            at_world(frame, draws);
        }
        return;
    }
    let Some(t) = since_world() else { return };
    let done = REPORTED.load(Ordering::Relaxed);
    for (span, &secs) in SPANS.iter().enumerate() {
        let bit = 1 << span;
        if done & bit == 0 && t >= Duration::from_secs(secs) && REPORTED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            report(span, frame, t);
        }
    }
    if done & 4 == 0 && make::waiting() == 0 && REPORTED.fetch_or(4, Ordering::Relaxed) & 4 == 0 {
        tracing::info!(
            frame,
            after_world_ms = t.as_millis() as u64,
            "world entry: no host pipeline left to make"
        );
    }
}

fn at_world(frame: u64, draws: u64) {
    DROPPED_AT_WORLD.store(crate::draw::dropped_total(), Ordering::Relaxed);
    let waiting = make::waiting();
    let queued = make::queued();
    // [kind][prewarmed, title]
    let mut by = [[0u64; 2]; 3];
    for (key, prewarmed) in &queued {
        by[kind_of(key)][usize::from(!prewarmed)] += 1;
    }
    let [uses_queued, adopted_made, adopted_pending, title_first, not_same] = super::prewarm::uses();
    tracing::info!(
        frame,
        draws,
        process_age_ms = process_age_ms().unwrap_or(0),
        waiting,
        queued = queued.len(),
        being_made = waiting.saturating_sub(queued.len() as u64),
        queued_static_prewarmed = by[0][0],
        queued_static_title = by[0][1],
        queued_plain_prewarmed = by[1][0],
        queued_plain_title = by[1][1],
        queued_unknown_prewarmed = by[2][0],
        queued_unknown_title = by[2][1],
        prewarm_queued = uses_queued,
        adopted_made,
        adopted_pending,
        title_first,
        not_same,
        "world entry: the world's first frame (VICTORY_WORLD_DRAWS draws or more)"
    );
}

fn report(span: usize, frame: u64, t: Duration) {
    let n = |a: &AtomicU64| a.load(Ordering::Relaxed);
    let nm = |i: usize| n(&NOT_MADE[span][i]);
    let np = |i: usize| n(&NOT_MADE_PIPELINES[span][i]);
    let first = |who: usize, how: usize| n(&FIRST[1][who][how]);
    let before = |who: usize, how: usize| n(&FIRST[0][who][how]);
    let path = |p: usize, i: usize| n(&super::library::PATHS[p][i]);
    let made = |p: usize, i: usize| n(&MADE[p][i]);
    let [prewarm_queued, adopted_made, adopted_pending, title_first, not_same] = super::prewarm::uses();
    tracing::info!(
        span_s = SPANS[span],
        frame,
        after_world_ms = t.as_millis() as u64,
        dropped = crate::draw::dropped_total().saturating_sub(n(&DROPPED_AT_WORLD)),
        waiting = make::waiting(),
        not_made_static_prewarmed = nm(0),
        not_made_static_title = nm(1),
        not_made_plain_prewarmed = nm(2),
        not_made_plain_title = nm(3),
        not_made_unknown_prewarmed = nm(4),
        not_made_unknown_title = nm(5),
        pipelines_static_prewarmed = np(0),
        pipelines_static_title = np(1),
        pipelines_plain_prewarmed = np(2),
        pipelines_plain_title = np(3),
        pipelines_unknown_prewarmed = np(4),
        pipelines_unknown_title = np(5),
        first_world_prewarmed_ready = first(0, 0),
        first_world_prewarmed_in_wait = first(0, 1),
        first_world_prewarmed_not_ready = first(0, 2),
        first_world_title_ready = first(1, 0),
        first_world_title_in_wait = first(1, 1),
        first_world_title_not_ready = first(1, 2),
        first_before_prewarmed_ready = before(0, 0),
        first_before_prewarmed_not_ready = before(0, 1) + before(0, 2),
        first_before_title_ready = before(1, 0),
        first_before_title_not_ready = before(1, 1) + before(1, 2),
        prewarm_queued,
        adopted_made,
        adopted_pending,
        title_first,
        not_same,
        "world entry: since the world's first frame (askings that found no host pipeline made, by kind and by who queued it; first draws)"
    );
    tracing::info!(
        span_s = SPANS[span],
        static_calls = path(1, 0),
        static_ms = path(1, 1) / 1000,
        static_max_ms = path(1, 2) / 1000,
        static_under_5ms = path(1, 3),
        static_under_50ms = path(1, 4),
        static_under_500ms = path(1, 5),
        static_500ms_up = path(1, 6),
        loaded_calls = path(2, 0),
        loaded_ms = path(2, 1) / 1000,
        loaded_max_ms = path(2, 2) / 1000,
        missed_calls = path(3, 0),
        missed_ms = path(3, 1) / 1000,
        missed_max_ms = path(3, 2) / 1000,
        missed_under_5ms = path(3, 3),
        missed_under_50ms = path(3, 4),
        missed_under_500ms = path(3, 5),
        missed_500ms_up = path(3, 6),
        no_library_calls = path(4, 0),
        no_library_ms = path(4, 1) / 1000,
        made_static = made(1, 0),
        made_static_ms = made(1, 1) / 1000,
        made_loaded = made(2, 0),
        made_loaded_ms = made(2, 1) / 1000,
        made_missed = made(3, 0),
        made_missed_ms = made(3, 1) / 1000,
        made_refused = made(0, 0),
        replay_on = super::library::sampler_replay_on(),
        replay_sets_replayed = n(&super::library::REPLAY_COUNTS[0]),
        replay_sets_new = n(&super::library::REPLAY_COUNTS[1]),
        replay_loaded = n(&super::library::REPLAY_COUNTS[2]),
        replay_stored = n(&super::library::REPLAY_COUNTS[3]),
        "world entry: host pipelines since the start by the library's way (the create or load call; whole makings with translation and root signature)"
    );
}
