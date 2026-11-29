//! Round 13 (Stable10): what each frame's time went to, frame by frame, and
//! trials that switch while the title runs.
//!
//! Per frame (`VICTORY_FRAME_TIMES=1`, with the present intervals): the
//! per-second lines (`queue::behind_line`, `submit_split_line`, the card's
//! clock) give means over a second, and a slow frame among fast ones does
//! not show in them. Here a few of their counters are kept as running
//! totals besides, and at each present the difference since the last one
//! is noted, so that each present interval stands beside the work that was
//! done for it: the submitting thread's time, its refreshes (and the
//! longest single flush of them), its copies to the card's memory, the
//! translating threads' time, the title's wait at its present, and the
//! card idle behind the submitting thread. One line a second, beside the
//! present intervals line, in tenths of a millisecond.
//!
//! Trials (`VICTORY_TRIAL=<seconds>,<name>[,<name>..]`, at most 4 names):
//! every so many seconds, at a present, the next phase begins; name number n
//! is on in the phases whose number has bit n, so all combinations come one
//! after another, again and again, in the same scene. Each phase's frames
//! are summed up in one line at its end (its first second left out). The
//! names are those that ask [`on`]; only how work is spread over threads
//! changes, never what is drawn. Without the variable nothing changes.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// The submitting thread's work in its line (`queue::behind`'s busy), us.
pub(crate) const SUB_US: usize = 0;
/// Its preparing of submissions, all parts (`host`'s split), ns.
pub(crate) const PREP_NS: usize = 1;
/// The refreshes of copies of title memory among them, ns.
pub(crate) const REFRESH_NS: usize = 2;
/// The copies in the card's memory, ns.
pub(crate) const CARD_NS: usize = 3;
/// Copies and fills, ns.
pub(crate) const FILLS_NS: usize = 4;
/// The title's threads waiting at presents, us.
pub(crate) const WAIT_US: usize = 5;
/// The translating threads' time, all of them, us.
pub(crate) const THIN_US: usize = 6;
/// The card idle while the submitting thread worked, us.
pub(crate) const IDLE_US: usize = 7;
/// The planning of steps done on the card, ns.
pub(crate) const PLAN_NS: usize = 8;
/// The write watch asked, ns.
pub(crate) const WATCH_NS: usize = 9;
const COUNTERS: usize = 10;

static TOTAL: [AtomicU64; COUNTERS] = [const { AtomicU64::new(0) }; COUNTERS];
/// The longest single flush of refreshes since the last present, ns.
static LONGEST_FLUSH: AtomicU64 = AtomicU64::new(0);

/// Adds to a running total.
pub(crate) fn add(counter: usize, amount: u64) {
    TOTAL[counter].fetch_add(amount, Relaxed);
}

/// The submitting thread's split (`host::SPLIT`, by its index) as it is
/// added to: the parts the frame line sums up, and some of them alone.
pub(crate) fn split(part: usize, ns: u64) {
    // The parts that make up the frame line's first number.
    if matches!(part, 0..=5 | 11..=15) {
        add(PREP_NS, ns);
    }
    match part {
        0 => add(WATCH_NS, ns),
        4 => add(CARD_NS, ns),
        6 => {
            add(REFRESH_NS, ns);
            LONGEST_FLUSH.fetch_max(ns, Relaxed);
        }
        7 => add(FILLS_NS, ns),
        12 => add(PLAN_NS, ns),
        _ => {}
    }
}

/// The columns of the per-frame line: name, counter, divisor to tenths of
/// a millisecond.
const COLUMNS: [(&str, usize, u64); 10] = [
    ("sub", SUB_US, 100),
    ("prep", PREP_NS, 100_000),
    ("refresh", REFRESH_NS, 100_000),
    ("card", CARD_NS, 100_000),
    ("fills", FILLS_NS, 100_000),
    ("plan", PLAN_NS, 100_000),
    ("watch", WATCH_NS, 100_000),
    ("wait", WAIT_US, 100),
    ("thin", THIN_US, 100),
    ("idle", IDLE_US, 100),
];

/// What a present interval's frame did, frame by frame.
pub(crate) struct Frames {
    last: [u64; COUNTERS],
    rows: Vec<[u32; COLUMNS.len() + 1]>,
}

impl Frames {
    pub(crate) fn new() -> Self {
        Frames { last: std::array::from_fn(|i| TOTAL[i].load(Relaxed)), rows: Vec::with_capacity(128) }
    }

    /// A present: the work since the last one (`noted`: its interval was
    /// noted too, so it gets a row).
    pub(crate) fn present(&mut self, noted: bool) {
        let now: [u64; COUNTERS] = std::array::from_fn(|i| TOTAL[i].load(Relaxed));
        let longest = LONGEST_FLUSH.swap(0, Relaxed);
        if noted {
            let mut row = [0u32; COLUMNS.len() + 1];
            for (n, &(_, counter, unit)) in COLUMNS.iter().enumerate() {
                row[n] = (now[counter].saturating_sub(self.last[counter]) / unit).min(u32::MAX as u64) as u32;
            }
            row[COLUMNS.len()] = (longest / 100_000).min(u32::MAX as u64) as u32;
            self.rows.push(row);
        }
        self.last = now;
    }

    /// The line for the frames since the last one, beside the present
    /// intervals line of the same frames.
    pub(crate) fn line(&mut self, frame: u64) {
        if self.rows.is_empty() {
            return;
        }
        let column = |n: usize| self.rows.iter().map(|r| r[n]).collect::<Vec<u32>>();
        tracing::info!(
            frame,
            sub = ?column(0),
            prep = ?column(1),
            refresh = ?column(2),
            longest_flush = ?column(COLUMNS.len()),
            card = ?column(3),
            fills = ?column(4),
            plan = ?column(5),
            watch = ?column(6),
            wait = ?column(7),
            thin = ?column(8),
            idle = ?column(9),
            "per-frame split, tenths of a ms (round 13)"
        );
        self.rows.clear();
    }
}

struct Asked {
    seconds: f64,
    names: Vec<String>,
}

fn parse(text: &str) -> Option<Asked> {
    let mut parts = text.split(',').map(str::trim);
    let seconds = parts.next()?.parse::<f64>().ok().filter(|s| *s >= 2.0)?;
    let names: Vec<String> = parts.filter(|s| !s.is_empty()).map(str::to_string).collect();
    (!names.is_empty() && names.len() <= 4).then_some(Asked { seconds, names })
}

fn asked() -> Option<&'static Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    ASKED
        .get_or_init(|| {
            let asked = parse(&std::env::var("VICTORY_TRIAL").ok()?);
            if let Some(a) = &asked {
                tracing::info!(seconds = a.seconds, names = ?a.names, "trials switch while the title runs (VICTORY_TRIAL)");
            }
            asked
        })
        .as_ref()
}

/// The names on now, a bit each.
static BITS: AtomicU32 = AtomicU32::new(0);

/// Whether trial `name` is on now; `None` if no trial names it.
pub(crate) fn on(name: &str) -> Option<bool> {
    let bit = asked()?.names.iter().position(|n| n == name)?;
    Some(BITS.load(Relaxed) >> bit & 1 != 0)
}

/// Whether any trial names `name` (it may come on later).
pub(crate) fn named(name: &str) -> bool {
    asked().is_some_and(|a| a.names.iter().any(|n| n == name))
}

struct Phase {
    started: std::time::Instant,
    number: u64,
    began: std::time::Instant,
    last: std::time::Instant,
    frames: Vec<f32>,
    drawn: u64,
    draws: u64,
}

/// The frames' sum-up: mean, 99th percentile, 1% low (fps), over 33.3 ms, over 50 ms.
fn summary(frames: &mut [f32]) -> (f32, f32, f32, usize, usize) {
    if frames.is_empty() {
        return (0.0, 0.0, 0.0, 0, 0);
    }
    let n = frames.len();
    let mean = frames.iter().sum::<f32>() / n as f32;
    frames.sort_by(f32::total_cmp);
    let p99 = frames[(n * 99).div_ceil(100) - 1];
    let tail = &frames[n - n.div_ceil(100)..];
    let low = 1000.0 * tail.len() as f32 / tail.iter().sum::<f32>().max(0.001);
    let over = |ms: f32| n - frames.partition_point(|&f| f <= ms);
    (mean, p99, low, over(33.4), over(50.0))
}

/// A present of the title's, on the thread that presents.
pub(crate) fn presented() {
    let Some(asked) = asked() else {
        return;
    };
    static PHASE: Mutex<Option<Phase>> = Mutex::new(None);
    let now = std::time::Instant::now();
    let drawn = crate::draw::drawn();
    let mut phase = PHASE.lock().unwrap_or_else(|e| e.into_inner());
    let p = phase.get_or_insert_with(|| Phase { started: now, number: 0, began: now, last: now, frames: Vec::new(), drawn, draws: 0 });
    if (now - p.began).as_secs_f64() > 1.0 {
        p.frames.push((now - p.last).as_secs_f32() * 1000.0);
        p.draws += drawn.saturating_sub(p.drawn);
    }
    (p.last, p.drawn) = (now, drawn);
    let number = ((now - p.started).as_secs_f64() / asked.seconds) as u64;
    if number == p.number {
        return;
    }
    let bits = |number: u64| (number % (1 << asked.names.len())) as u32;
    let (was, will) = (bits(p.number), bits(number));
    let frames = p.frames.len();
    let (mean, p99, low, over33, over50) = summary(&mut p.frames);
    let on: Vec<&str> = asked.names.iter().enumerate().filter(|(n, _)| was >> n & 1 != 0).map(|(_, s)| s.as_str()).collect();
    tracing::info!(
        phase = p.number,
        bits = was,
        frames,
        mean_ms = mean,
        p99_ms = p99,
        low_1pct_fps = low,
        over_33ms = over33,
        over_50ms = over50,
        draws = p.draws / frames.max(1) as u64,
        "trial phase ended, on: [{}]",
        on.join(" ")
    );
    BITS.store(will, Relaxed);
    (p.number, p.began, p.draws) = (number, now, 0);
    p.frames.clear();
}

/// Waits while a trial's extra thread is not wanted: true once it is.
pub(crate) fn wanted(name: &str) -> bool {
    on(name).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trials_are_read_and_frames_summed_up() {
        let a = parse("8, THIN_MORE,WIDE_MORE").unwrap();
        assert_eq!((a.seconds, a.names), (8.0, vec!["THIN_MORE".to_string(), "WIDE_MORE".to_string()]));
        assert!(parse("8").is_none());
        assert!(parse("1,A").is_none());
        assert!(parse("x,A").is_none());
        assert!(parse("8,A,B,C,D,E").is_none());
        let mut frames: Vec<f32> = (0..100).map(|i| if i < 98 { 20.0 } else { 60.0 }).collect();
        let (mean, p99, low, over33, over50) = summary(&mut frames);
        assert!((mean - 20.8).abs() < 1e-3);
        assert_eq!((p99, over33, over50), (60.0, 2, 2));
        assert!((low - 1000.0 / 60.0).abs() < 1e-3);
        assert_eq!(summary(&mut []), (0.0, 0.0, 0.0, 0, 0));
    }

    #[test]
    fn a_frame_row_is_the_work_since_the_last_present() {
        let mut f = Frames::new();
        add(SUB_US, 25_000);
        split(6, 7_000_000);
        split(6, 3_000_000);
        split(4, 2_000_000);
        f.present(true);
        let row = f.rows[0];
        assert_eq!(row[0], 250); // 25 ms
        assert_eq!(row[2], 100); // refresh 10 ms
        assert_eq!(row[1], 20); // prep: card copies only (refresh is inside the steps)
        assert_eq!(row[3], 20);
        assert_eq!(row[COLUMNS.len()], 70); // the longest flush, 7 ms
        f.present(false);
        assert_eq!(f.rows.len(), 1);
    }
}
