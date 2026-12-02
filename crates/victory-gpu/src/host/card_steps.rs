//! Steps of a submission that read title memory flights in the air may
//! still write, done on the card in the flights' order instead of on the
//! CPU after a wait for them (`VICTORY_CARD_STEPS`, see [`stage`]).

use std::sync::Arc;

use super::*;
use crate::shadow::Shadow;

/// The stage (`VICTORY_CARD_STEPS`; off by default): `1` constant buffers
/// of descriptor tables (`Step::Fill` with a slot of its own), `2` the
/// title's buffer copies (`Step::Copy`) too, with the steps of the same
/// submission that depend on them. Only with the relay's second stage
/// (`relay_exact`).
///
/// Why: eleven dispatches a frame (the skinning passes, in two early
/// submissions) write through a view of the title's whole 174 MB heap, at
/// places they read out of job records in buffers: no bound of what they
/// write is known before they ran (frame capture replay2: 17af15c4015cb4b6,
/// 55679a0547649d0b, 89d08e561897d4e5, fdd56d97a806bcca and three more,
/// all through one view at offset 5920 of the title's bindless table). The
/// title's ring of constants lies in the same heap. One constant buffer of
/// 480 bytes and one copy of 20 KiB a frame, at a new place of the ring
/// each time, waited for these passes to land: 25-30 ms of a 105 ms frame,
/// the submitting thread standing (run record-1; with `VICTORY_FILL_TITLE=1`
/// in run relaycopy-1 the copy alone took over the wait).
///
/// What is done: a list of ours goes to the card in front of the
/// submission's lists, in the same call. It copies the bytes read from the
/// host copy that the flights write into a buffer of ours, and from there
/// to the destination's host copy (a copy), or the fill's descriptor slot
/// is pointed at that buffer (a fill; the slot is the fill's alone, the
/// root signatures say such descriptors are volatile, and the list that
/// names it has not gone to the card).
///
/// Why that is the value the CPU would have read after the wait. After the
/// wait title memory holds, for every byte read, what the title wrote, or
/// what the last of the flights that wrote it wrote (the landings put it
/// there, in order). The host copy on the card holds the same when our list
/// runs: every flight that may write one of these bytes writes this same
/// host copy ([`holder`]: a write through another host copy, a read-back
/// or a value written behind a flight there, and the old wait is taken),
/// they are all ahead of our list on the queue, and the title's own bytes
/// are brought up to date by a refresh step of our list, which is prepared
/// like any other list's (also under flights' declared writes:
/// `stale_under_flights`, which settles if it cannot). Nothing of this
/// submission writes these bytes earlier than our list: the steps are done
/// in front of all its lists in either case, and among themselves in the
/// order they stand in wherever one depends on another: [`plan`] takes
/// every copy and fill of the submission that writes what a taken one
/// reads or writes, or reads what a taken one writes. Every draw that
/// reads a buffer view of the heap relies on the same refresh and the same
/// order; what is new is only that a constant buffer and a copy do too.
/// Where a page is not mapped the host copy may hold other bytes than the
/// CPU's copy would have left: refused.
///
/// For a copy's destination our list declares a shader write, exactly the
/// bytes copied, after a refresh of them: from there on it is what any
/// shader's write is. The relay compares, and puts what changed into title
/// memory before the title is told anything of this flight (its
/// bottom-of-pipe writes and fences come after, in order); CPU steps of
/// later submissions that read it find it declared and wait, or are done
/// here. Refused: a step of the submission that cannot be taken (a texture,
/// vertices expanded, a fill of memory of another kind) reads the
/// destination behind the copy, or a refresh brings another host copy of it
/// up to date ([`plan`], [`elsewhere`]). While such a copy is in the air a
/// submission that refreshes another host copy of its destination, or
/// reads it in a step that is not checked otherwise, waits for it
/// ([`copied_read`]); with the copy done on the CPU it was there at once.
///
/// What stage 2 does not see: code of ours that reads title memory away
/// from a submission's steps (the pass over textures picked by index, while
/// a list is recorded). With the CPU's copy such a read of the destination
/// found the bytes at once; now it finds them when the flight has landed.
/// The landing tells the guards (`crate::watch::landing`), so a texture
/// made from older bytes is made again. This is why stage 2 is its own.
pub(super) fn stage() -> u32 {
    static STAGE: OnceLock<u32> = OnceLock::new();
    *STAGE.get_or_init(|| match std::env::var("VICTORY_CARD_STEPS").ok().as_deref() {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    })
}

/// Whether a copy at its place in a list ([`place`]) is only in the way of
/// what is done on the card in front of the lists if that stands behind it in
/// them (`VICTORY_PLACED_ORDER=0` restores checking anywhere in the submission),
/// and a submission where it does is cut behind the copy's list ([`cut_for`]).
///
/// The fills of constant buffers read the title's ring (7,500 a frame in the
/// opening), and one copy of a few hundred bytes a frame writes into it at its
/// place in a list. The whole submission was refused for it, and stood 40 to
/// 60 ms until the flights had landed (run n19).
fn placed_order() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_PLACED_ORDER") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLACED_ORDER").is_none_or(|v| v != "0"))
}

/// Why [`plan`] refuses for [`place`].
const BEHIND_PLACED: &str = "a copy at its place in a list writes what it reads, or reads or writes what it writes";

/// The bytes of our buffer between reading and writing: what one submission
/// may do this way (each place read once, however many fills take it).
const BETWEEN: u64 = 8 << 20;

/// The most steps of a submission done this way (sized to absorb heavy
/// 12,000+ draw coalesced submissions without triggering GPU flight stalls).
const MOST: usize = 32768;

/// How a fill's bytes get where its list reads them, if the card brings
/// them.
#[derive(Clone)]
pub(super) enum FillTo {
    /// A descriptor slot that shows the fill's memory, and nothing else does
    /// (title heap, slot): it is made to show our buffer instead.
    Slot(usize, u32),
    /// A buffer the card can write, filled from its beginning.
    Buffer(ID3D12Resource),
}

/// Title memory something in the air writes: the host copy it goes through
/// (`None`: none, the bytes reach title memory when the flight lands), from,
/// to, and whether it is the destination of a copy done here.
pub(super) struct Writer {
    shadow: Option<Arc<Shadow>>,
    from: usize,
    to: usize,
    copy: bool,
}

/// What `items` of the line write.
pub(super) fn writers(items: &[Late]) -> Vec<Writer> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Late::Run(flight) => {
                for (shadow, ranges) in &flight.back {
                    out.extend(ranges.iter().map(|&(from, to)| Writer {
                        shadow: Some(shadow.clone()),
                        from,
                        to,
                        copy: false,
                    }));
                }
                for &i in &flight.order {
                    for &(_, at, [row, rows, pitch]) in &flight.lists[i].host().deferred().backs {
                        out.push(Writer {
                            shadow: None,
                            from: at,
                            to: at + rows.saturating_sub(1) * pitch + row,
                            copy: false,
                        });
                    }
                }
                out.extend(flight.own.iter().flat_map(Taken::copied));
            }
            Late::Write(at, _, bytes) => out.push(Writer {
                shadow: None,
                from: *at,
                to: *at + *bytes,
                copy: false,
            }),
            Late::Signal(..) => {}
        }
    }
    out
}

/// The destinations of copies done here that have not landed.
pub(super) fn copies(line: &Line) -> Vec<Writer> {
    if stage() < 2 {
        return Vec::new();
    }
    let flying = line.line.iter().filter_map(|l| match l {
        Late::Run(flight) => flight.own.as_ref(),
        _ => None,
    });
    let landing = line.landing.iter().filter(|w| w.copy).map(|w| Writer {
        shadow: w.shadow.clone(),
        ..*w
    });
    flying.flat_map(Taken::copied).chain(landing).collect()
}

/// Whether `runs` refresh another host copy of a destination in `copies`,
/// or read it in a step that flights are not waited for otherwise
/// (`Step::Host`): that reads title memory, where the copy is not yet.
pub(super) fn copied_read(copies: &[Writer], runs: &[&HostList]) -> bool {
    if copies.is_empty() {
        return false;
    }
    runs.iter().any(|list| {
        list.deferred().copies.iter().any(|step| match step {
            Step::Refresh(shadow, at, len) => copies
                .iter()
                .any(|w| w.from < *at + *len && *at < w.to && w.shadow.as_ref().is_none_or(|s| !Arc::ptr_eq(s, shadow))),
            Step::Host(_, (from, to)) => copies.iter().any(|w| w.from < *to && *from < w.to),
            Step::Plane((at, len), _) => copies.iter().any(|w| w.from < at.saturating_add(*len) && *at < w.to),
            _ => false,
        })
    })
}

/// What a step of a submission does to title memory, as the plan sees it.
/// `asked`: flights in the air stop it from being done on the CPU now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Copy { dst: usize, src: usize, len: usize, asked: bool },
    /// `to`: its memory can be given the bytes on the card.
    Fill { src: usize, len: usize, asked: bool, to: bool },
    /// Another read on the CPU (a texture, vertices expanded).
    Read { from: usize, to: usize, asked: bool },
    /// A copy that its list does on the card ([`place`]).
    Placed { dst: usize, src: usize, len: usize },
    /// Anything, anywhere.
    Run,
}

fn meet(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// The bytes `d` reads and writes as a copy or a fill (empty ranges for
/// what it does not).
fn reads_writes(d: &Does) -> Option<((usize, usize), (usize, usize))> {
    match *d {
        Does::Copy { dst, src, len, .. } => Some(((src, src + len), (dst, dst + len))),
        Does::Fill { src, len, .. } => Some(((src, src + len), (0, 0))),
        _ => None,
    }
}

fn touched(ranges: &[(usize, usize)], r: (usize, usize)) -> bool {
    touches(ranges, r.0, r.1)
}

/// The steps of `does` (by place) to be done on the card, in order, each
/// with its level; or why not. All that are asked for, and every copy and
/// fill that is in the way of one that is done there: it writes what that
/// one reads or writes, or reads what it writes, whichever comes first. So
/// what is left on the CPU writes none of their bytes, and reads of them
/// only what a taken copy has not been told to write yet: bytes a step
/// ahead of it reads, in title memory as it is.
///
/// `behind`: for [`BEHIND_PLACED`], the copy at its place and the first step
/// behind it that is in its way.
///
/// Steps of a level are done together, every read before every write; a
/// step that writes what an earlier one reads or writes, or reads what it
/// writes, is of a higher level. Our list does them level by level.
fn plan(does: &[Does], stage: u32, by_order: bool, behind: &mut Option<(usize, usize)>) -> Result<Vec<(usize, u32)>, &'static str> {
    let takes = |d: &Does| match *d {
        Does::Copy { .. } if stage < 2 => Err("a buffer copy (VICTORY_CARD_STEPS=2 does it on the card)"),
        Does::Fill { to: false, .. } => Err("a fill of memory the card cannot be given the bytes of"),
        _ => Ok(()),
    };
    let mut more = Vec::new();
    let mut actionable = Vec::new();
    let mut has_copy = false;
    for (i, d) in does.iter().enumerate() {
        match *d {
            Does::Run => return Err("a step of ours runs"),
            Does::Read { asked: true, .. } => return Err("a texture reads it"),
            Does::Copy { asked, .. } | Does::Fill { asked, .. } => {
                has_copy |= matches!(d, Does::Copy { .. });
                actionable.push(i);
                if asked { more.push(i); }
            },
            Does::Placed { .. } => has_copy = true,
            _ => {}
        }
    }
    if more.is_empty() { return Ok(Vec::new()); }
    // Fills only read guest memory. Without a copy (including a placed
    // copy), one fill cannot make another step depend on it.
    if !has_copy {
        for &i in &more { takes(&does[i])?; }
        if more.len() > MOST { return Err("too many steps depend on it"); }
        return Ok(more.into_iter().map(|i| (i, 0)).collect());
    }
    let mut taken = vec![false; does.len()];
    let (mut read, mut written) = (Vec::new(), Vec::new());
    let mut taken_count = 0;
    while !more.is_empty() {
        // (Joined once for the round: one by one the 2,800 fills of a frame
        // sorted the ranges each time, 16 ms of the submitting thread.)
        let (mut reads, mut writes) = (Vec::new(), Vec::new());
        for i in std::mem::take(&mut more) {
            takes(&does[i])?;
            taken[i] = true;
            taken_count += 1;
            if let Some((r, w)) = reads_writes(&does[i]) {
                if w.0 < w.1 && meet(r, w) {
                    return Err("a copy onto itself");
                }
                reads.push(r);
                writes.push(w);
            }
        }
        join_ranges(&mut read, reads);
        if writes.iter().any(|w| w.0 < w.1) {
            join_ranges(&mut written, writes);
        }
        if taken_count > MOST {
            return Err("too many steps depend on it");
        }
        let has_written = !written.is_empty();
        for &i in &actionable {
            let d = &does[i];
            // A fill that cannot be taken is looked at below.
            if taken[i] || matches!(d, Does::Fill { to: false, .. }) {
                continue;
            }
            // Without any written range yet, a fill (which writes nothing)
            // cannot depend on or be depended on by what is taken so far.
            if !has_written && matches!(d, Does::Fill { .. }) {
                continue;
            }
            if let Some((r, w)) = reads_writes(d)
                && ((has_written && (touched(&written, r) || (w.0 < w.1 && touched(&written, w))))
                    || (w.0 < w.1 && touched(&read, w)))
            {
                more.push(i);
            }
        }
    }
    // A copy at its place in a list comes after what is done in front of all
    // of them: as it should after the steps ahead of it, but not after those
    // behind it that read or write its bytes.
    for (p, d) in does.iter().enumerate() {
        if let Does::Placed { dst, src, len } = *d
            && (touched(&read, (dst, dst + len)) || touched(&written, (dst, dst + len)) || touched(&written, (src, src + len)))
        {
            let (to, from) = ((dst, dst + len), (src, src + len));
            let in_the_way = |i: usize| {
                reads_writes(&does[i]).is_some_and(|(r, w)| meet(r, to) || w.0 < w.1 && (meet(w, to) || meet(w, from)))
            };
            let found = (p + 1..does.len()).find(|&i| taken[i] && in_the_way(i));
            *behind = found.map(|i| (p, i));
            if !by_order || found.is_some() {
                return Err(BEHIND_PLACED);
            }
        }
    }
    let order: Vec<usize> = actionable.into_iter().filter(|&i| taken[i]).collect();
    // What stays on the CPU and reads what an earlier taken copy writes
    // would read it too early.
    let mut behind: Vec<(usize, usize)> = Vec::new();
    for (i, d) in does.iter().enumerate() {
        if taken[i] {
            if let Some((_, w)) = reads_writes(d)
                && w.0 < w.1
            {
                join_one(&mut behind, w);
            }
            continue;
        }
        match *d {
            Does::Read { from, to, .. } if touched(&behind, (from, to)) => {
                return Err("a texture or expanded vertices read what it writes");
            }
            Does::Fill { src, len, .. } if touched(&behind, (src, src + len)) => {
                return Err("a fill of memory the card cannot be given the bytes of reads what it writes");
            }
            _ => {}
        }
    }
    let mut out: Vec<(usize, u32)> = Vec::with_capacity(order.len());
    // Cached (read, write) ranges parallel to `out` to avoid recomputing in
    // the inner dependency loop, plus indices of writes (`copies`).
    let mut out_rw: Vec<((usize, usize), (usize, usize))> = Vec::with_capacity(order.len());
    let mut copies: Vec<usize> = Vec::new();
    for &i in &order {
        let Some((r, w)) = reads_writes(&does[i]) else {
            continue;
        };
        let writes = w.0 < w.1;
        let mut level = 0;
        // Behind what writes what this reads or writes, and, if this
        // writes, behind what reads it.
        if writes {
            for (k, &(_, at)) in out.iter().enumerate() {
                if at >= level {
                    let (jr, jw) = out_rw[k];
                    if (jw.0 < jw.1 && (meet(jw, r) || meet(jw, w))) || meet(jr, w) {
                        level = at + 1;
                    }
                }
            }
            copies.push(out.len());
        } else {
            for &k in &copies {
                let at = out[k].1;
                if at >= level {
                    let (_, jw) = out_rw[k];
                    if meet(jw, r) {
                        level = at + 1;
                    }
                }
            }
        }
        out.push((i, level));
        out_rw.push((r, w));
    }
    Ok(out)
}

/// Whether a refresh brings a host copy other than `shadow` up to
/// date in `[from, to)`.
fn elsewhere(refreshes: &[(usize, usize, usize)], shadow: usize, from: usize, to: usize) -> bool {
    refreshes.iter().any(|&(s, a, b)| s != shadow && meet((a, b), (from, to)))
}

/// The host copy that holds `[from, to)` on the card once what `writers`
/// write is there: the one they all write it through, or without any the
/// one shaders would be given.
fn holder(writers: &[Writer], from: usize, to: usize) -> Result<Arc<Shadow>, &'static str> {
    let mut found: Option<&Arc<Shadow>> = None;
    for w in writers.iter().filter(|w| meet((w.from, w.to), (from, to))) {
        match (&w.shadow, found) {
            (None, _) => return Err("a read-back or a value behind a flight is written there"),
            (Some(s), Some(f)) if !Arc::ptr_eq(s, f) => return Err("flights write it through two host copies"),
            (Some(s), _) => found = Some(s),
        }
    }
    let shadow = match found {
        Some(s) => s.clone(),
        None => crate::shadow::find(from as u64, (to - from) as u64).ok_or("no host copy of it")?,
    };
    let (start, len) = shadow.span();
    if shadow.in_place() || (from as u64) < start || to as u64 > start + len {
        return Err("no host copy holds all of it");
    }
    Ok(shadow)
}

/// What the steps of `runs` do, and which step each is (its list by address,
/// its place in it). `written`: what flights may write.
fn does_of(written: &[(usize, usize)], runs: &[&HostList], mut refreshes: Option<&mut Vec<(usize, usize, usize)>>) -> (Vec<Does>, Vec<(usize, usize)>) {
    let mut does = Vec::new();
    // Which step each is. One list's lock at a time: a submission may
    // name a list twice.
    let mut steps = Vec::new();
    for list in runs {
        for (i, step) in list.deferred().copies.iter().enumerate() {
            does.push(match step {
                &Step::Copy(dst, src, len) => Does::Copy {
                    dst,
                    src,
                    len,
                    asked: copy_blocked(written, dst, src, len).is_some(),
                },
                Step::Fill(_, src, len, to) => Does::Fill {
                    src: *src,
                    len: *len,
                    asked: read_blocked(written, *src, *len),
                    to: to.is_some(),
                },
                Step::Texture(staging) => {
                    let (at, len) = staging.memory();
                    Does::Read {
                        from: at,
                        to: at + len,
                        asked: touches(written, at, at + len),
                    }
                }
                &Step::Plane((at, len), _) => Does::Read {
                    from: at,
                    to: at.saturating_add(len),
                    asked: touches(written, at, at.saturating_add(len)),
                },
                &Step::Host(_, (from, to)) if from < to => Does::Read { from, to, asked: false },
                Step::Refresh(shadow, at, len) => {
                    // Only the destination-alias check needs refreshes. Keep
                    // them out of the dependency scans and the step map.
                    if let Some(out) = refreshes.as_mut() {
                        out.push((Arc::as_ptr(shadow) as usize, *at, *at + *len));
                    }
                    continue;
                },
                Step::Run(_) => Does::Run,
                Step::Placed(p) => Does::Placed { dst: p.dst, src: p.src, len: p.len },
                Step::GpuWrite(..) | Step::Host(..) => continue,
            });
            steps.push((std::ptr::from_ref::<HostList>(list) as usize, i));
        }
    }
    (does, steps)
}

/// With flights in the air: before which of `runs` the submission is cut so
/// that what reads or writes the bytes of a copy at its place in an earlier
/// list ([`BEHIND_PLACED`]) is done on the card in front of a submission of
/// its own, behind that copy.
pub(super) fn cut_for(runs: &[&HostList]) -> Option<usize> {
    if stage() == 0 || !relay_exact() || !placed_order() || runs.len() < 2 {
        return None;
    }
    // (Most submissions have none.)
    let first = runs.iter().position(|l| l.deferred().copies.iter().any(|s| matches!(s, Step::Placed(_))))?;
    if first + 1 == runs.len() {
        return None;
    }
    let written = line().written.clone();
    blocked_by(&written, runs, false)?;
    let (does, steps) = does_of(&written, runs, None);
    let mut behind = None;
    if plan(&does, stage(), true, &mut behind) != Err(BEHIND_PLACED) {
        return None;
    }
    let (placed, reader) = behind?;
    let place = |i: usize| runs.iter().position(|l| std::ptr::from_ref::<HostList>(l) as usize == steps[i].0);
    let cut = place(placed)? + 1;
    (place(reader)? >= cut).then_some(cut)
}

/// Whether every page of `[from, to)` can be read (through the kernel:
/// asking Windows walks the page tables, milliseconds in the title's heap).
/// `known`: pages that could be, of the same submission: its fills' places
/// lie eight to a page, and each was read whole to find out.
fn mapped(from: usize, to: usize, known: &mut HashMap<usize, ()>, last_page: &mut usize) -> bool {
    const PAGE: usize = 4096;
    (from / PAGE..to.div_ceil(PAGE)).all(|page| {
        if page == *last_page {
            return true;
        }
        if known.contains_key(&page) {
            *last_page = page;
            return true;
        }
        let there = read_into((page * PAGE).max(from) as *const u8, &mut [0]);
        if there {
            known.insert(page, ());
            *last_page = page;
        }
        there
    })
}

/// A table by addresses and numbers of ours.
type HashMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<AddressHash>>;

/// Snapshot each chosen fill's destination by consecutive list, holding only
/// one list lock at a time. A list can appear twice in the submission.
fn fill_targets(runs: &[&HostList], does: &[Does], steps: &[(usize, usize)], chosen: &[(usize, u32)]) -> Vec<Option<FillTo>> {
    let mut targets = vec![None; chosen.len()];
    let mut first = 0;
    while first < chosen.len() {
        let address = steps[chosen[first].0].0;
        let mut end = first + 1;
        while end < chosen.len() && steps[chosen[end].0].0 == address { end += 1; }
        if chosen[first..end].iter().any(|&(i, _)| matches!(does[i], Does::Fill { .. })) {
            if let Some(list) = runs.iter().find(|l| std::ptr::from_ref::<HostList>(l) as usize == address) {
                let deferred = list.deferred();
                for position in first..end {
                    let i = chosen[position].0;
                    if matches!(does[i], Does::Fill { .. }) {
                        if let Some(Step::Fill(_, _, _, to)) = deferred.copies.get(steps[i].1) {
                            targets[position] = to.clone();
                        }
                    }
                }
            }
        }
        first = end;
    }
    targets
}

/// A step done on the card.
struct Op {
    from: (Arc<Shadow>, usize),
    len: usize,
    /// Its place in the buffer between.
    at: u64,
    level: u32,
    /// True for the first op in `level` reading this `(shadow, src, len)` slice.
    first_read: bool,
    to: To,
}

enum To {
    /// A host copy, and the title address.
    Copy(Arc<Shadow>, usize),
    /// A descriptor slot (title heap, slot).
    Slot(usize, u32),
    /// A buffer's beginning.
    Buffer(ID3D12Resource),
}

/// Whether card-step reads from the same source buffer are gathered by a
/// single compute shader dispatch instead of thousands of individual
/// `CopyBufferRegion` commands (`VICTORY_CARD_GATHER=0` disables it).
fn gather_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_GATHER").is_none_or(|v| v != "0"))
}

/// Minimum number of aligned reads from one source buffer before dispatching
/// the compute gather shader instead of `CopyBufferRegion`.
const GATHER_MIN: usize = 8;

/// Maximum number of gather descriptors in one `Own` upload buffer (512 KiB).
const MAX_GATHER_JOBS: usize = 32768;

const GATHER_HLSL: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), SRV(t0), SRV(t1), UAV(u0)"
cbuffer Part : register(b0) { uint job_byte_offset; uint job_count; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer jobs : register(t1);
RWByteAddressBuffer dst : register(u0);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID) {
    uint idx = gid.x;
    if (idx >= job_count) return;
    uint3 job = jobs.Load3(job_byte_offset + idx * 16u);
    uint src_off = job.x;
    uint dst_off = job.y;
    uint dwords = job.z;
    uint tid = gtid.x;
    if (((src_off | dst_off) & 15u) == 0u) {
        uint quads = dwords >> 2;
        for (uint q = tid; q < quads; q += 64u) {
            uint off = q << 4;
            dst.Store4(dst_off + off, src.Load4(src_off + off));
        }
        uint rem = quads << 2;
        for (uint i = rem + tid; i < dwords; i += 64u) {
            uint off = i << 2;
            dst.Store(dst_off + off, src.Load(src_off + off));
        }
    } else {
        for (uint i = tid; i < dwords; i += 64u) {
            uint off = i << 2;
            dst.Store(dst_off + off, src.Load(src_off + off));
        }
    }
}
"#;

struct GatherPass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}
// SAFETY: D3D12 root signature and PSO COM pointers are free-threaded.
unsafe impl Send for GatherPass {}
unsafe impl Sync for GatherPass {}

fn gather_pass(host: &Host) -> Option<&'static GatherPass> {
    if !gather_on() {
        return None;
    }
    static PASS: OnceLock<Option<GatherPass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let code = compile(GATHER_HLSL, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        // SAFETY: compiled root signature + compute bytecode live through calls.
        unsafe {
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code).ok()?;
            let pso: ID3D12PipelineState = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .ok()?;
            name(&pso, || "victory: card-steps compute gather".into());
            Some(GatherPass { root, pso })
        }
    })
    .as_ref()
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GatherJob {
    src_off: u32,
    dst_off: u32,
    dwords: u32,
    _pad: u32,
}

/// Records a level of what [`stage`] describes into `list` (open): `reads`
/// are copied into `between` (source, offset in it, offset in `between`,
/// bytes), then `writes` out of it (destination, offset in it, offset in
/// `between`, bytes). `between` is left readable as constants (and must be
/// so, unless this is the `first` level), the others in the common state,
/// as the submission's lists expect them.
///
/// When `gather` is provided (compute pass + mapped upload job buffer + cursor),
/// source buffers with at least [`GATHER_MIN`] 4-byte-aligned reads are copied
/// via a single `Dispatch` instead of thousands of `CopyBufferRegion` calls.
fn record(
    first: bool,
    list: &ID3D12GraphicsCommandList,
    between: &ID3D12Resource,
    reads: &[(&ID3D12Resource, u64, u64, u64)],
    writes: &[(&ID3D12Resource, u64, u64, u64)],
    gather: Option<(&GatherPass, &ID3D12Resource, usize, &mut usize)>,
) {
    let common = D3D12_RESOURCE_STATE_COMMON;
    let (source, dest) = (D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
    let srv = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let constants = source | D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;

    let mut dests: Vec<&ID3D12Resource> = Vec::new();
    for &(buffer, ..) in writes {
        if !dests.iter().any(|b| b.as_raw() == buffer.as_raw()) {
            dests.push(buffer);
        }
    }
    let both = |b: &ID3D12Resource| dests.iter().any(|d| d.as_raw() == b.as_raw());
    let done: Vec<D3D12_RESOURCE_BARRIER> = dests.iter().map(|b| transition(b, dest, common)).collect();

    // Partition reads into compute-gather groups (per source buffer with >= GATHER_MIN aligned reads)
    // and fallback CopyBufferRegion reads.
    let mut gather_batches: Vec<(&ID3D12Resource, u32, u32)> = Vec::new();
    let mut copy_reads: Vec<(&ID3D12Resource, u64, u64, u64)> = Vec::new();
    let mut gather_ctx: Option<(&GatherPass, &ID3D12Resource)> = None;

    if let Some((pass, jobs_buf, jobs_ptr, cursor)) = gather
        && reads.len() >= GATHER_MIN
    {
        // Group aligned reads by source buffer pointer.
        let mut by_src: Vec<(&ID3D12Resource, Vec<GatherJob>)> = Vec::new();
        for &(buffer, offset, at, len) in reads {
            let aligned = len > 0
                && (offset | at | len) & 3 == 0
                && offset.checked_add(len).is_some_and(|e| e <= u32::MAX as u64)
                && at.checked_add(len).is_some_and(|e| e <= u32::MAX as u64);
            if aligned {
                let job = GatherJob { src_off: offset as u32, dst_off: at as u32, dwords: (len / 4) as u32, _pad: 0 };
                if let Some(entry) = by_src.iter_mut().find(|(b, _)| b.as_raw() == buffer.as_raw()) {
                    entry.1.push(job);
                } else {
                    by_src.push((buffer, vec![job]));
                }
            } else {
                copy_reads.push((buffer, offset, at, len));
            }
        }
        for (buffer, jobs) in by_src {
            if jobs.len() >= GATHER_MIN && *cursor + jobs.len() <= MAX_GATHER_JOBS {
                let start_slot = *cursor;
                // SAFETY: `jobs_ptr` is mapped for `MAX_GATHER_JOBS * size_of::<GatherJob>()` bytes,
                // and `[start_slot, start_slot + jobs.len())` is disjoint from earlier levels.
                unsafe {
                    let dst_ptr = (jobs_ptr as *mut GatherJob).add(start_slot);
                    std::ptr::copy_nonoverlapping(jobs.as_ptr(), dst_ptr, jobs.len());
                }
                *cursor += jobs.len();
                gather_batches.push((buffer, (start_slot * size_of::<GatherJob>()) as u32, jobs.len() as u32));
            } else {
                for job in jobs {
                    copy_reads.push((buffer, u64::from(job.src_off), u64::from(job.dst_off), u64::from(job.dwords) * 4));
                }
            }
        }
        if !gather_batches.is_empty() {
            gather_ctx = Some((pass, jobs_buf));
        }
    }

    // SAFETY: an open list; live buffers, and the callers' ranges lie in
    // them. Buffers start in `COMMON` (except `between`, which is in `constants` when `!first`).
    unsafe {
        if let Some((pass, jobs_buf)) = gather_ctx {
            let mut copy_sources: Vec<&ID3D12Resource> = Vec::new();
            for &(buffer, ..) in &copy_reads {
                if !copy_sources.iter().any(|b| b.as_raw() == buffer.as_raw()) {
                    copy_sources.push(buffer);
                }
            }
            // Prepare `between` for UAV writes and gather sources for SRV reads.
            let mut pre = Vec::with_capacity(gather_batches.len() + 2);
            if first {
                pre.push(D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                            pResource: std::mem::ManuallyDrop::new(None),
                        }),
                    },
                });
                pre.push(transition(between, common, uav));
            } else {
                pre.push(transition(between, constants, uav));
            }
            for &(src_buf, ..) in &gather_batches {
                pre.push(transition(src_buf, common, srv));
            }
            list.ResourceBarrier(&pre);

            list.SetComputeRootSignature(&pass.root);
            list.SetPipelineState(&pass.pso);
            list.SetComputeRootShaderResourceView(2, jobs_buf.GetGPUVirtualAddress());
            list.SetComputeRootUnorderedAccessView(3, between.GetGPUVirtualAddress());
            for &(src_buf, byte_off, count) in &gather_batches {
                list.SetComputeRootShaderResourceView(1, src_buf.GetGPUVirtualAddress());
                let c = [byte_off, count];
                list.SetComputeRoot32BitConstants(0, 2, c.as_ptr().cast(), 0);
                list.Dispatch(count, 1, 1);
            }

            if copy_reads.is_empty() {
                let mut post = Vec::with_capacity(gather_batches.len() + 1);
                post.push(transition(between, uav, constants));
                for &(src_buf, ..) in &gather_batches {
                    post.push(transition(src_buf, srv, if both(src_buf) { dest } else { common }));
                }
                list.ResourceBarrier(&post);
            } else {
                let mut mid = Vec::with_capacity(gather_batches.len() + 1);
                mid.push(transition(between, uav, dest));
                for &(src_buf, ..) in &gather_batches {
                    if copy_sources.iter().any(|b| b.as_raw() == src_buf.as_raw()) {
                        mid.push(transition(src_buf, srv, source));
                    }
                }
                list.ResourceBarrier(&mid);
                for &(buffer, offset, at, len) in &copy_reads {
                    list.CopyBufferRegion(between, at, buffer, offset, len);
                }
                let mut post = Vec::with_capacity(copy_sources.len() + gather_batches.len() + 1);
                post.push(transition(between, dest, constants));
                for &b in &copy_sources {
                    post.push(transition(b, source, if both(b) { dest } else { common }));
                }
                for &(src_buf, ..) in &gather_batches {
                    if !copy_sources.iter().any(|b| b.as_raw() == src_buf.as_raw()) {
                        post.push(transition(src_buf, srv, if both(src_buf) { dest } else { common }));
                    }
                }
                list.ResourceBarrier(&post);
            }
        } else {
            let mut sources: Vec<&ID3D12Resource> = Vec::new();
            for &(buffer, ..) in reads {
                if !sources.iter().any(|b| b.as_raw() == buffer.as_raw()) {
                    sources.push(buffer);
                }
            }
            let mut barriers = vec![transition(between, dest, constants)];
            barriers.extend(sources.iter().map(|b| transition(b, source, if both(b) { dest } else { common })));
            if first {
                // What earlier lists' shaders wrote, first.
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    Anonymous: D3D12_RESOURCE_BARRIER_0 {
                        UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                            pResource: std::mem::ManuallyDrop::new(None),
                        }),
                    },
                }]);
            } else {
                list.ResourceBarrier(&[transition(between, constants, dest)]);
            }
            for &(buffer, offset, at, len) in reads {
                list.CopyBufferRegion(between, at, buffer, offset, len);
            }
            list.ResourceBarrier(&barriers);
        }

        for &(buffer, offset, at, len) in writes {
            list.CopyBufferRegion(buffer, offset, between, at, len);
        }
        if !done.is_empty() {
            list.ResourceBarrier(&done);
        }
    }
}

/// The list in front of a submission's, its buffer ([`BETWEEN`] bytes), and an
/// optional mapped upload buffer for compute-gather job descriptors.
struct Own {
    list: HostList,
    between: ID3D12Resource,
    jobs: Option<(ID3D12Resource, usize)>,
    /// Whether `list` has already been reset off the submitting thread.
    reset: bool,
}

// SAFETY: D3D12 objects are free-threaded, and the list is touched by one
// thread at a time (the submitting one until it is sent, then the one that
// lands it, then nobody until it is taken out of `POOL`).
unsafe impl Send for Own {}

/// Those that have landed: closed, their steps dropped.
static POOL: Mutex<Vec<Own>> = Mutex::new(Vec::new());

/// Since the last frame-rate line: fills and copies done on the card, their
/// bytes, and submissions that waited instead, refused by a check.
static DONE: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];
static STEP_PHASE: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];
struct StepPhase(usize, std::time::Instant);
impl StepPhase {
    fn begin(phase: usize) -> Self { Self(phase, std::time::Instant::now()) }
}
impl Drop for StepPhase {
    fn drop(&mut self) { STEP_PHASE[self.0].fetch_add(self.1.elapsed().as_nanos() as u64, Ordering::Relaxed); }
}

/// Wrappers for sending D3D12 COM handles and planned `Op` lists to a
/// background `victory-wide` worker (D3D12 resources and command lists are
/// free-threaded when touched by one thread at a time).
struct SendResource(ID3D12Resource);
// SAFETY: `ID3D12Resource` COM pointers are free-threaded in D3D12.
unsafe impl Send for SendResource {}

struct SendList(ID3D12GraphicsCommandList);
// SAFETY: `ID3D12GraphicsCommandList` is owned exclusively by the worker task
// until joined in `Taken::finish_slots()` before `ExecuteCommandLists`.
unsafe impl Send for SendList {}

struct SendJobs(Option<(ID3D12Resource, usize)>);
// SAFETY: the mapped upload buffer belongs to `Own` and is exclusively written
// by the recording task until joined before `ExecuteCommandLists`.
unsafe impl Send for SendJobs {}

struct SendOps(Vec<Op>);
// SAFETY: `Op` contains `Arc<Shadow>` (`Send + Sync`) and `ID3D12Resource`
// (free-threaded COM handle).
unsafe impl Send for SendOps {}

/// What [`Host::card_steps`] took off a submission: the list that does it,
/// for the submission to run first, and the steps the CPU leaves out (their
/// list by address, their place in it).
pub(super) struct Taken {
    own: Own,
    /// Per `HostList` pointer, sorted ascending step indices handled on the card.
    by_list: Vec<(usize, Vec<usize>)>,
    copied: Vec<(Arc<Shadow>, usize, usize)>,
    /// Background descriptor-slot updates overlapped with submission preparation.
    slot_tasks: Mutex<Vec<crate::shadow::WideTask<()>>>,
}

impl Taken {
    pub(super) fn list(&self) -> &HostList {
        &self.own.list
    }

    /// Waits for any overlapped descriptor-slot batch writes to complete before
    /// the submission's command lists are executed on the GPU.
    pub(super) fn finish_slots(&self) {
        let tasks = std::mem::take(&mut *self.slot_tasks.lock().unwrap_or_else(|e| e.into_inner()));
        if tasks.is_empty() {
            return;
        }
        let _wait = StepPhase::begin(4);
        for task in tasks {
            task.join();
        }
    }

    /// Sorted ascending step indices of `list` handled on the card.
    pub(super) fn for_list(&self, list: &HostList) -> &[usize] {
        let ptr = std::ptr::from_ref(list) as usize;
        self.by_list.iter().find(|(p, _)| *p == ptr).map_or(&[], |(_, s)| s.as_slice())
    }

    /// Whether step `i` of `list` is done by this.
    pub(super) fn takes(&self, list: &HostList, i: usize) -> bool {
        self.for_list(list).binary_search(&i).is_ok()
    }

    fn copied(&self) -> impl Iterator<Item = Writer> {
        self.copied.iter().map(|(shadow, from, to)| Writer {
            shadow: Some(shadow.clone()),
            from: *from,
            to: *to,
            copy: true,
        })
    }

    /// The submission has run and landed: the list and its buffer are free.
    pub(super) fn landed(self) {
        self.finish_slots();
        let mut this = std::mem::ManuallyDrop::new(self);
        // SAFETY: extracting `own` once while preventing `Drop` from re-dropping it.
        let mut own = unsafe { std::ptr::read(&this.own) };
        unsafe { std::ptr::drop_in_place(&mut this.by_list) };
        unsafe { std::ptr::drop_in_place(&mut this.copied) };
        unsafe { std::ptr::drop_in_place(&mut this.slot_tasks) };
        // Pre-reset the allocator and command list on the background landing
        // thread so `victory-submit` does not stall in `own_list()`.
        own.list.reset();
        own.reset = true;
        POOL.lock().unwrap_or_else(|e| e.into_inner()).push(own);
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.finish_slots();
    }
}

impl Host {
    /// With flights in the air: if what keeps `runs` from being prepared
    /// now is reads of title memory that can all be done on the card
    /// ([`stage`]), the list that does them. `None` if nothing is in the
    /// way or the old wait is due. Under the submission lock.
    pub(super) fn card_steps(&self, runs: &[&HostList]) -> Option<Taken> {
        if stage() == 0 || !relay_exact() {
            return None;
        }
        let precheck = StepPhase::begin(0);
        let (written, copies) = {
            let line = line();
            if line.written.is_empty() {
                return None;
            }
            (line.written.clone(), copies(&line))
        };
        blocked_by(&written, runs, false)?;
        let copied = copied_read(&copies, runs);
        drop(precheck);
        let taken = if copied {
            Err("a copy done on the card is read through another host copy")
        } else {
            self.take_steps(&written, runs)
        };
        match taken {
            Ok(taken) => taken,
            Err(why) => {
                DONE[3].fetch_add(1, Ordering::Relaxed);
                #[cfg(feature = "diagnostics")]
                refused(why);
                let _ = why;
                None
            }
        }
    }

    fn take_steps(&self, written: &[(usize, usize)], runs: &[&HostList]) -> Result<Option<Taken>, &'static str> {
        let choose_phase = StepPhase::begin(1);
        let mut spent = crate::timeline::span("steps on the card: chosen");
        // Skip collecting ~20,000 `Step::Refresh` tuples unless at least one
        // chosen step is a `Does::Copy` that needs destination-alias checking.
        let (does, steps) = does_of(written, runs, None);
        let chosen = plan(&does, stage(), placed_order(), &mut None)?;
        if chosen.is_empty() {
            return Ok(None);
        }
        let mut refreshes = Vec::new();
        if chosen.iter().any(|&(i, _)| matches!(does[i], Does::Copy { .. })) {
            for list in runs {
                for step in &list.deferred().copies {
                    if let Step::Refresh(shadow, at, len) = step {
                        refreshes.push((Arc::as_ptr(shadow) as usize, *at, *at + *len));
                    }
                }
            }
        }
        drop(choose_phase);
        let hold_phase = StepPhase::begin(2);
        spent.next("steps on the card: what holds their bytes");
        let mut writers = {
            let line = line();
            let mut all = writers(&line.line);
            all.extend(line.landing.iter().map(|w| Writer {
                shadow: w.shadow.clone(),
                ..*w
            }));
            // Coalesce identical/overlapping writer ranges for the same host copy
            // (with relay on, dozens of flights declare the exact same heap buffer).
            all.sort_unstable_by_key(|w| (w.shadow.as_ref().map_or(0, |s| Arc::as_ptr(s) as usize), w.from, w.to));
            let mut merged: Vec<Writer> = Vec::with_capacity(all.len());
            for w in all {
                let same_shadow = |a: &Option<Arc<Shadow>>, b: &Option<Arc<Shadow>>| match (a, b) {
                    (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                    (None, None) => true,
                    _ => false,
                };
                if let Some(last) = merged.last_mut()
                    && same_shadow(&last.shadow, &w.shadow)
                    && w.from <= last.to
                {
                    last.to = last.to.max(w.to);
                    last.copy |= w.copy;
                } else {
                    merged.push(w);
                }
            }
            merged
        };
        let mut targets = fill_targets(runs, &does, &steps, &chosen);
        let mut ops: Vec<Op> = Vec::with_capacity(chosen.len());
        // The places read (host copy, address, bytes, level): where in the
        // buffer between their bytes are.
        let mut places: HashMap<(usize, usize, usize, u32), u64> = HashMap::default();
        places.reserve(chosen.len());
        // Some 2,800 fills a frame, of a few hundred places: what holds each
        // is looked for once, as long as no copy is added to the writers.
        let mut held: HashMap<(usize, usize), Arc<Shadow>> = HashMap::default();
        held.reserve(chosen.len().min(256));
        // Precompute disjoint covering writer spans: 99%+ of fills read from
        // the single 174 MiB heap writer, so a 2-comparison fast path avoids
        // thousands of `held` HashMap lookups and `holder()` linear scans.
        let mut disjoint_writers: Vec<(usize, usize, Arc<Shadow>)> = Vec::with_capacity(writers.len());
        for (wi, w) in writers.iter().enumerate() {
            if let Some(s) = &w.shadow
                && !s.in_place()
            {
                let (s_start, s_len) = s.span();
                if (w.from as u64) >= s_start
                    && (w.to as u64) <= s_start + s_len
                    && writers
                        .iter()
                        .enumerate()
                        .all(|(oj, ow)| oj == wi || !meet((ow.from, ow.to), (w.from, w.to)))
                {
                    disjoint_writers.push((w.from, w.to, s.clone()));
                }
            }
        }
        let mut last_writer: Option<(usize, usize, Arc<Shadow>)> = None;
        thread_local! {
            // Reuses verified mapped 4 KiB pages across submissions on the
            // submitting thread, invalidating on any remap/unmap/VirtualFree
            // (`watch::changes()`) or every 8 frames.
            static MAPPED_CACHE: std::cell::RefCell<(u64, u64, HashMap<usize, ()>)> =
                std::cell::RefCell::new((u64::MAX, u64::MAX, HashMap::default()));
        }
        let map_gen = crate::watch::changes();
        let frame_bucket = crate::frame::current() >> 3;
        let room = MAPPED_CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.0 != map_gen || c.1 != frame_bucket || c.2.len() > 32768 {
                c.0 = map_gen;
                c.1 = frame_bucket;
                c.2.clear();
            }
            std::mem::take(&mut c.2)
        });
        struct ReturnRoom(HashMap<usize, ()>);
        impl Drop for ReturnRoom {
            fn drop(&mut self) {
                let map = std::mem::take(&mut self.0);
                MAPPED_CACHE.with(|c| {
                    c.borrow_mut().2 = map;
                });
            }
        }
        let mut room_guard = ReturnRoom(room);
        let room = &mut room_guard.0;
        let mut last_mapped_page = usize::MAX;
        let mut end = 0u64;
        for (position, &(i, level)) in chosen.iter().enumerate() {
            let Some(((src, _), (dst, _))) = reads_writes(&does[i]) else {
                continue;
            };
            let (Does::Copy { len, .. } | Does::Fill { len, .. }) = does[i] else {
                continue;
            };
            if len == 0 {
                return Err("nothing to read");
            }
            let src_end = src + len;
            let from = if let Some((lo, hi, ref s)) = last_writer
                && lo <= src
                && src_end <= hi
            {
                s.clone()
            } else if let Some((lo, hi, s)) = disjoint_writers.iter().find(|&&(lo, hi, _)| lo <= src && src_end <= hi) {
                last_writer = Some((*lo, *hi, s.clone()));
                s.clone()
            } else {
                match held.get(&(src, len)) {
                    Some(from) => from.clone(),
                    None => {
                        let from = holder(&writers, src, src_end)?;
                        held.insert((src, len), from.clone());
                        from
                    }
                }
            };
            let place = (Arc::as_ptr(&from) as usize, src, len, level);
            let (at, first_read) = match places.get(&place) {
                Some(&at) => (at, false),
                None => {
                    if end + len as u64 > BETWEEN {
                        return Err("too much at once");
                    }
                    if !mapped(src, src_end, room, &mut last_mapped_page) {
                        return Err("not all of what it reads is mapped");
                    }
                    let at = end;
                    end = (end + len as u64).next_multiple_of(256);
                    places.insert(place, at);
                    (at, true)
                }
            };
            let to = match does[i] {
                Does::Copy { .. } => {
                    let to = holder(&writers, dst, dst + len)?;
                    if elsewhere(&refreshes, Arc::as_ptr(&to) as usize, dst, dst + len) {
                        return Err("another host copy of what it writes is read");
                    }
                    if !mapped(dst, dst + len, room, &mut last_mapped_page) {
                        return Err("not all of what it writes is mapped");
                    }
                    // What the steps behind it read of it is in that host
                    // copy, or nowhere. Only invalidate cached holders whose
                    // span overlaps what this copy just wrote.
                    writers.push(Writer {
                        shadow: Some(to.clone()),
                        from: dst,
                        to: dst + len,
                        copy: true,
                    });
                    last_writer = None;
                    disjoint_writers.clear();
                    held.retain(|&(s, l), _| !meet((s, s + l), (dst, dst + len)));
                    To::Copy(to, dst)
                }
                _ => match targets[position].take() {
                    Some(FillTo::Slot(heap, index)) => To::Slot(heap, index),
                    Some(FillTo::Buffer(buffer)) => To::Buffer(buffer),
                    None => continue,
                },
            };
            ops.push(Op {
                from: (from, src),
                len,
                at,
                level,
                first_read,
                to,
            });
        }
        drop(hold_phase);
        let _record_phase = StepPhase::begin(3);
        spent.next("steps on the card: the list");
        let Some(own) = self.own_list() else {
            return Err("no host list or buffer for it");
        };
        // First every refresh, then the writes: the bytes compared with are
        // the title's. (One step for each host copy, over all that is read of
        // it: a flush brings a copy up to date from the first range asked for
        // to the last, whatever the steps.)
        let mut spans: Vec<(usize, Arc<Shadow>, usize, usize)> = Vec::with_capacity(4);
        let mut last_span: (usize, usize) = (0, 0);
        let mut note_span = |shadow: &Arc<Shadow>, at: usize, len: usize| {
            let key = Arc::as_ptr(shadow) as usize;
            let idx = if last_span.0 == key && key != 0 {
                last_span.1
            } else if let Some(pos) = spans.iter().position(|(k, ..)| *k == key) {
                last_span = (key, pos);
                pos
            } else {
                let pos = spans.len();
                spans.push((key, shadow.clone(), at, at + len));
                last_span = (key, pos);
                return;
            };
            let span = &mut spans[idx];
            span.2 = span.2.min(at);
            span.3 = span.3.max(at + len);
        };
        for op in &ops {
            note_span(&op.from.0, op.from.1, op.len);
            if let To::Copy(to, dst) = &op.to {
                note_span(to, *dst, op.len);
            }
        }
        for (_, shadow, from, to) in spans {
            shadow.refresh(&own.list, from as u64, (to - from) as u64);
        }
        let mut copied = Vec::new();
        for op in &ops {
            if let To::Copy(to, dst) = &op.to {
                to.gpu_writes(&own.list, *dst as u64, op.len as u64);
                copied.push((to.clone(), *dst, *dst + op.len));
            }
        }
        #[cfg(feature = "diagnostics")]
        own.list.note_op(|| format!("{} copies of title memory done on the card, {end} bytes (VICTORY_CARD_STEPS)", ops.len()));
        let levels = ops.iter().map(|op| op.level).max().unwrap_or(0);
        let gather = gather_pass(self);
        // SAFETY: a live buffer.
        let gpu = unsafe { own.between.GetGPUVirtualAddress() };
        spent.next("steps on the card: the slots");
        // (11,000 slots a frame in a street, two descriptors each: batched under
        // one SHADER_HEAPS read lock, sharded by `(index / 4) % parts` so each
        // thread touches only its own slots in step order.)
        let slots: Vec<(usize, u32, u64, u32)> = ops
            .iter()
            .filter_map(|op| match op.to {
                To::Slot(heap, index) => Some((heap, index, gpu + op.at, op.len as u32)),
                _ => None,
            })
            .collect();
        let copies = ops.iter().filter(|op| matches!(op.to, To::Copy(..))).count();
        DONE[0].fetch_add((ops.len() - copies) as u64, Ordering::Relaxed);
        DONE[1].fetch_add(copies as u64, Ordering::Relaxed);
        DONE[2].fetch_add(ops.iter().map(|op| op.len as u64).sum(), Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        noted(&ops);
        // Overlap both `own.list` D3D12 command recording + close and large dynamic
        // CBV slot updates on `victory-wide` behind `ask_once_with_views` +
        // `refresh_front` + `run_deferred`. Joined in `Host::submit` right before
        // `ExecuteCommandLists`.
        let mut slot_tasks: Vec<crate::shadow::WideTask<()>> = Vec::new();
        let async_record = {
            #[cfg(feature = "diagnostics")]
            {
                !dred_on() && !timing()
            }
            #[cfg(not(feature = "diagnostics"))]
            {
                true
            }
        };
        if async_record {
            own.list.left_open[0].store(0, Ordering::Release);
            let list_handle = SendList(own.list.list.clone());
            let between_handle = SendResource(own.between.clone());
            let jobs_handle = SendJobs(own.jobs.as_ref().map(|(buf, ptr)| (buf.clone(), *ptr)));
            let ops_owned = SendOps(ops);
            slot_tasks.push(crate::shadow::spawn_wide(move || {
                let mut jobs_cursor = 0usize;
                for level in 0..=levels {
                    let mut reads = Vec::new();
                    let mut writes = Vec::new();
                    for op in ops_owned.0.iter().filter(|op| op.level == level) {
                        let len = op.len as u64;
                        if op.first_read {
                            reads.push((&op.from.0.buffer, op.from.0.offset(op.from.1 as u64), op.at, len));
                        }
                        match &op.to {
                            To::Copy(to, dst) => writes.push((&to.buffer, to.offset(*dst as u64), op.at, len)),
                            To::Buffer(buffer) => writes.push((buffer, 0, op.at, len)),
                            To::Slot(..) => {}
                        }
                    }
                    let gather_arg = gather.and_then(|p| jobs_handle.0.as_ref().map(|(buf, ptr)| (p, buf, *ptr, &mut jobs_cursor)));
                    record(level == 0, &list_handle.0, &between_handle.0, &reads, &writes, gather_arg);
                }
                // SAFETY: `list_handle.0` is an open list exclusively owned by this task
                // until `Taken::finish_slots()` joins before `ExecuteCommandLists`.
                if let Err(e) = unsafe { list_handle.0.Close() } {
                    fail(format_args!("a card-step command list did not close ({e})"));
                }
            }));
        } else {
            let mut jobs_cursor = 0usize;
            for level in 0..=levels {
                let mut reads = Vec::new();
                let mut writes = Vec::new();
                for op in ops.iter().filter(|op| op.level == level) {
                    let len = op.len as u64;
                    if op.first_read {
                        reads.push((&op.from.0.buffer, op.from.0.offset(op.from.1 as u64), op.at, len));
                    }
                    match &op.to {
                        To::Copy(to, dst) => writes.push((&to.buffer, to.offset(*dst as u64), op.at, len)),
                        To::Buffer(buffer) => writes.push((buffer, 0, op.at, len)),
                        To::Slot(..) => {}
                    }
                }
                let gather_arg = gather.and_then(|p| own.jobs.as_ref().map(|(buf, ptr)| (p, buf, *ptr, &mut jobs_cursor)));
                record(level == 0, &own.list.list, &own.between, &reads, &writes, gather_arg);
            }
            own.list.close();
        }
        if slots.len() >= 64 {
            let parts = if slots.len() >= 512 {
                4usize
            } else if slots.len() >= 256 {
                2usize
            } else {
                1usize
            };
            if parts == 1 {
                let res = SendResource(own.between.clone());
                slot_tasks.push(crate::shadow::spawn_wide(move || {
                    crate::descriptor::constant_slots_batch_serial(&slots, &res.0);
                }));
            } else {
                let mut shards: Vec<Vec<(usize, u32, u64, u32)>> =
                    (0..parts).map(|_| Vec::with_capacity(slots.len() / parts + 16)).collect();
                for item in slots {
                    shards[(item.1 as usize / 4) % parts].push(item);
                }
                for shard in shards {
                    if !shard.is_empty() {
                        let res = SendResource(own.between.clone());
                        slot_tasks.push(crate::shadow::spawn_wide(move || {
                            crate::descriptor::constant_slots_batch_serial(&shard, &res.0);
                        }));
                    }
                }
            }
        } else {
            crate::descriptor::constant_slots_batch(&slots, &own.between);
        }
        spent.end();
        let mut by_list: Vec<(usize, Vec<usize>)> = Vec::new();
        for &(i, _) in &chosen {
            let (list_ptr, step_idx) = steps[i];
            if let Some((_, list_steps)) = by_list.iter_mut().find(|(p, _)| *p == list_ptr) {
                list_steps.push(step_idx);
            } else {
                by_list.push((list_ptr, vec![step_idx]));
            }
        }
        for (_, list_steps) in &mut by_list {
            list_steps.sort_unstable();
            list_steps.dedup();
        }
        Ok(Some(Taken {
            own,
            by_list,
            copied,
            slot_tasks: Mutex::new(slot_tasks),
        }))
    }

    /// A list of ours open for recording, and its buffer.
    fn own_list(&self) -> Option<Own> {
        let pooled = POOL.lock().unwrap_or_else(|e| e.into_inner()).pop();
        if let Some(mut own) = pooled {
            if !own.reset {
                own.list.reset();
            }
            own.reset = false;
            return Some(own);
        }
        let between = self.uav_buffer(BETWEEN)?;
        name(&between, || "copies of title memory on the card".into());
        let jobs = self
            .upload_buffer((MAX_GATHER_JOBS * size_of::<GatherJob>()) as u64)
            .map(|(buf, ptr)| {
                name(&buf, || "card-steps gather jobs".into());
                (buf, ptr as usize)
            });
        let list = self.new_list().ok()?;
        Some(Own { list, between, jobs, reset: false })
    }
}

/// Diagnostics: the copies and fills done on the card since the last
/// frame-rate line, by bytes, host copy read and host copy written (start
/// and length; zeros for a fill): how many, and the last title addresses.
#[cfg(feature = "diagnostics")]
type Noted = std::collections::HashMap<(usize, (u64, u64), (u64, u64)), (u64, usize, usize)>;
#[cfg(feature = "diagnostics")]
static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

#[cfg(feature = "diagnostics")]
fn noted(ops: &[Op]) {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Default::default);
    let mut last_key: Option<(usize, (u64, u64), (u64, u64))> = None;
    let mut last_val: (u64, usize, usize) = (0, 0, 0);
    for op in ops {
        let (to, dst) = match &op.to {
            To::Copy(to, dst) => (to.span(), *dst),
            To::Slot(..) | To::Buffer(_) => ((0, 0), 0),
        };
        let key = (op.len, op.from.0.span(), to);
        if last_key == Some(key) {
            last_val = (last_val.0 + 1, op.from.1, dst);
        } else {
            if let Some(prev) = last_key {
                let e = noted.entry(prev).or_default();
                *e = (e.0 + last_val.0, last_val.1, last_val.2);
            }
            last_key = Some(key);
            last_val = (1, op.from.1, dst);
        }
    }
    if let Some(prev) = last_key {
        let e = noted.entry(prev).or_default();
        *e = (e.0 + last_val.0, last_val.1, last_val.2);
    }
}

/// For the frame-rate line.
pub(super) fn log(frames: f64) {
    if stage() == 0 {
        return;
    }
    let d: Vec<f64> = DONE.iter().map(|d| d.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    let [precheck, choose, holders, record, wait_slots] = [0, 1, 2, 3, 4].map(|i| STEP_PHASE[i].swap(0, Ordering::Relaxed) as f64 / frames / 1e6);
    tracing::info!("card-step phase timing precheck_ms={precheck:.3} choose_ms={choose:.3} holders_ms={holders:.3} record_ms={record:.3} wait_slots_ms={wait_slots:.3}");
    tracing::info!(
        "steps done on the card instead of waiting for flights, per frame (VICTORY_CARD_STEPS={}): {:.2} fills, {:.2} buffer \
         copies, {:.1} KB; {:.2} submissions refused and waited",
        stage(),
        d[0],
        d[1],
        d[2] / 1024.0,
        d[3],
    );
    #[cfg(feature = "diagnostics")]
    {
        let noted = NOTED.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let mut noted: Vec<_> = noted.into_iter().collect();
        noted.sort_unstable_by_key(|(_, e)| std::cmp::Reverse(e.0));
        for ((len, from, to), (n, src, dst)) in noted.into_iter().take(5) {
            let n = n as f64 / frames;
            if to.1 == 0 {
                tracing::info!("done on the card, per frame: {n:.2} fills of {len:#x} bytes from the host copy of {:#x}+{:#x} (last {src:#x})", from.0, from.1);
            } else {
                tracing::info!(
                    "done on the card, per frame: {n:.2} copies of {len:#x} bytes from the host copy of {:#x}+{:#x} (last {src:#x}) \
                     to that of {:#x}+{:#x} (last {dst:#x})",
                    from.0,
                    from.1,
                    to.0,
                    to.1
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(dst: usize, src: usize, len: usize, asked: bool) -> Does {
        Does::Copy { dst, src, len, asked }
    }

    fn fill(src: usize, len: usize, asked: bool) -> Does {
        Does::Fill { src, len, asked, to: true }
    }

    fn stuck(src: usize, len: usize) -> Does {
        Does::Fill { src, len, asked: false, to: false }
    }

    /// What is done on the card, as (place, level), in stage 2.
    fn planned(does: &[Does]) -> Vec<(usize, u32)> {
        plan(does, 2, true, &mut None).unwrap()
    }

    /// Only what is asked for is taken, all of it, and a step that stands
    /// in none of their ways stays where it is.
    #[test]
    fn steps_apart_from_one_another_are_taken() {
        let does = [
            copy(1000, 5000, 100, false),
            fill(2000, 64, true),
            Does::Read { from: 0, to: 9000, asked: false },
            copy(3000, 6000, 100, true),
            fill(1000, 64, false),
            Does::Read { from: 3100, to: 4000, asked: false },
            stuck(3100, 5),
        ];
        assert_eq!(planned(&does), [(1, 0), (3, 0)]);
        // Two fills of the same bytes.
        assert_eq!(plan(&[fill(0, 64, true), fill(32, 64, true)], 1, true, &mut None), Ok(vec![(0, 0), (1, 0)]));
        assert_eq!(plan(&[fill(0, 64, false)], 1, true, &mut None), Ok(vec![]));
        // Ends that touch are apart.
        let does = [
            copy(1000, 5000, 100, true),
            copy(900, 9000, 100, false),
            copy(1100, 9000, 5, false),
            copy(4900, 9000, 100, false),
        ];
        assert_eq!(planned(&does), [(0, 0)]);
    }

    /// What depends on a taken step, or it on it, is taken too, on the level
    /// the order of the steps asks for.
    #[test]
    fn steps_that_depend_on_one_another_are_taken_in_order() {
        let taken = copy(1000, 5000, 100, true);
        // Reads what it writes, behind and ahead of it.
        assert_eq!(planned(&[taken, fill(1099, 64, false)]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[fill(1099, 64, false), taken]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[taken, copy(7000, 1050, 10, false)]), [(0, 0), (1, 1)]);
        // Writes what it reads, and what it writes.
        assert_eq!(planned(&[copy(5099, 9000, 1, false), taken]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[taken, copy(5099, 9000, 1, false)]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[taken, copy(999, 9000, 2, false)]), [(0, 0), (1, 1)]);
        // The same list twice.
        assert_eq!(planned(&[taken, taken]), [(0, 0), (1, 1)]);
        // A chain, with steps apart from it in between, and two fills of one
        // copy on one level.
        let does = [
            copy(8000, 7000, 50, false),
            taken,
            copy(2000, 1010, 20, false),
            fill(90_000, 10, false),
            fill(2000, 20, false),
            fill(2010, 20, true),
            copy(1000, 2005, 5, false),
            fill(1000, 100, false),
        ];
        assert_eq!(planned(&does), [(1, 0), (2, 1), (4, 2), (5, 2), (6, 2), (7, 3)]);
        // A fill is in nobody's way.
        assert_eq!(planned(&[taken, fill(5000, 100, false)]), [(0, 0)]);
        // A copy ahead that a taken one only shares its source with.
        assert_eq!(planned(&[copy(7000, 5000, 10, false), taken]), [(1, 0)]);
    }

    /// A copy at its place in a list is in the way of what reads or writes its
    /// bytes behind it, not of what did ahead of it.
    #[test]
    fn copies_at_their_place_stand_in_the_way_of_what_is_behind_them() {
        let placed = Does::Placed { dst: 2000, src: 3000, len: 64 };
        let behind = |does: &[Does]| {
            let mut found = None;
            let refused = plan(does, 2, true, &mut found);
            assert!(refused.is_ok() || found.is_some() && refused == Err(BEHIND_PLACED));
            assert_eq!(plan(does, 2, false, &mut None).is_err(), does.len() > 1 && !matches!(does, [_, Does::Fill { src: 5000, .. }]));
            found
        };
        assert_eq!(behind(&[fill(2032, 64, true), placed]), None);
        assert_eq!(behind(&[placed, fill(2032, 64, true)]), Some((0, 1)));
        assert_eq!(behind(&[placed, fill(5000, 64, true)]), None);
        assert_eq!(behind(&[fill(2000, 8, true), placed, fill(2000, 8, true)]), Some((1, 2)));
        // One that writes what it copies from, and one that writes over it.
        assert_eq!(behind(&[copy(3000, 5000, 8, true), placed]), None);
        assert_eq!(behind(&[placed, copy(3000, 5000, 8, true)]), Some((0, 1)));
        assert_eq!(behind(&[copy(2060, 5000, 8, true), placed]), None);
        assert_eq!(behind(&[placed, copy(2060, 5000, 8, true)]), Some((0, 1)));
    }

    /// Whatever the steps, done level by level (in a level every read
    /// before every write) they read and leave what they read and leave one
    /// after the other, the CPU's steps ahead of all of them.
    #[test]
    fn levels_do_what_the_order_does() {
        let mut seed = 12345u32;
        let mut random = move |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let (mut done, mut refused) = (0, 0);
        for _ in 0..4000 {
            let does: Vec<Does> = (0..2 + random(9))
                .map(|_| {
                    let (at, other, len) = (random(60) as usize, random(60) as usize, 1 + random(8) as usize);
                    let asked = random(4) == 0;
                    match random(8) {
                        0..4 => copy(at, other, len, asked),
                        4..6 => fill(at, len, asked),
                        6 => stuck(at, len),
                        _ => Does::Read { from: at, to: at + len, asked: false },
                    }
                })
                .collect();
            let Ok(chosen) = plan(&does, 2, true, &mut None) else {
                refused += 1;
                continue;
            };
            done += 1;
            let start: Vec<u32> = (0..80).collect();
            // One after the other: what each reads, and what is left.
            let mut memory = start.clone();
            let mut wanted = Vec::new();
            for d in &does {
                let (from, to) = match *d {
                    Does::Read { from, to, .. } => (from, to),
                    _ => reads_writes(d).unwrap().0,
                };
                wanted.push(memory[from..to].to_vec());
                if let Does::Copy { dst, src, len, .. } = *d {
                    memory.copy_within(src..src + len, dst);
                }
            }
            // The CPU's, then the card's.
            let mut cpu = start.clone();
            let taken = |i: usize| chosen.iter().any(|c| c.0 == i);
            for (i, d) in does.iter().enumerate().filter(|&(i, _)| !taken(i)) {
                let (from, to) = match *d {
                    Does::Read { from, to, .. } => (from, to),
                    _ => reads_writes(d).unwrap().0,
                };
                assert_eq!(cpu[from..to], wanted[i][..], "step {i} of {does:?}");
                if let Does::Copy { dst, src, len, .. } = *d {
                    cpu.copy_within(src..src + len, dst);
                }
            }
            let mut card = cpu.clone();
            for level in 0..=chosen.iter().map(|c| c.1).max().unwrap_or(0) {
                let of: Vec<usize> = chosen.iter().filter(|c| c.1 == level).map(|c| c.0).collect();
                let before = card.clone();
                for i in of {
                    let ((from, to), (dst, _)) = reads_writes(&does[i]).unwrap();
                    assert_eq!(before[from..to], wanted[i][..], "step {i} of {does:?}: {chosen:?}");
                    if matches!(does[i], Does::Copy { .. }) {
                        card[dst..dst + to - from].copy_from_slice(&before[from..to]);
                    }
                }
            }
            assert_eq!(card, memory, "{does:?}: {chosen:?}");
        }
        assert!(done > 500 && refused > 100, "{done} {refused}");
    }

    /// What cannot be done on the card refuses the lot, where it stands in
    /// the way.
    #[test]
    fn steps_in_the_way_are_refused() {
        let taken = copy(1000, 5000, 100, true);
        assert!(plan(&[taken, Does::Run], 2, true, &mut None).is_err());
        // A texture that itself waits for flights; a fill that cannot be
        // taken but waits.
        assert!(plan(&[taken, Does::Read { from: 1, to: 2, asked: true }], 2, true, &mut None).is_err());
        assert!(plan(&[Does::Fill { src: 1, len: 1, asked: true, to: false }], 2, true, &mut None).is_err());
        // Reads on the CPU of what it writes: behind it, not ahead of it.
        for read in [Does::Read { from: 900, to: 1001, asked: false }, stuck(1050, 3)] {
            assert!(plan(&[taken, read], 2, true, &mut None).is_err(), "{read:?} behind");
            assert_eq!(planned(&[read, taken]), [(1, 0)], "{read:?} ahead");
        }
        // Also of what is taken along.
        assert!(plan(&[taken, copy(3000, 1000, 10, false), stuck(3005, 1)], 2, true, &mut None).is_err());
        // Into itself, and copies without stage 2.
        assert!(plan(&[copy(1000, 1050, 100, true)], 2, true, &mut None).is_err());
        assert!(plan(&[taken], 1, true, &mut None).is_err());
        assert!(plan(&[fill(1000, 4, true), copy(1000, 5000, 100, false)], 1, true, &mut None).is_err());
    }

    #[test]
    fn a_refresh_of_another_host_copy_is_seen() {
        let does = [(7, 100, 200)];
        assert!(!elsewhere(&does, 7, 100, 200));
        assert!(elsewhere(&does, 8, 199, 300));
        assert!(!elsewhere(&does, 8, 200, 300));
    }

    /// A value written behind a flight, or a read-back, is in no host copy
    /// before it lands.
    #[test]
    fn what_no_host_copy_holds_is_refused() {
        let writers = [Writer { shadow: None, from: 100, to: 108, copy: false }];
        assert!(holder(&writers, 104, 120).is_err());
    }

    /// Reads are all before writes, between two buffers and within one, and
    /// the buffers are usable in the lists that follow in the same call.
    #[test]
    fn the_card_copies_what_is_recorded() {
        let Some(host) = host() else {
            return; // no host GPU
        };
        let (a, a_data) = host.shared_buffer(1 << 16).unwrap();
        let (b, b_data) = host.shared_buffer(1 << 16).unwrap();
        // SAFETY: mappings of 64 KiB.
        let (a_bytes, b_bytes) =
            unsafe { (std::slice::from_raw_parts_mut(a_data, 1 << 16), std::slice::from_raw_parts_mut(b_data, 1 << 16)) };
        for (i, (x, y)) in a_bytes.iter_mut().zip(b_bytes.iter_mut()).enumerate() {
            (*x, *y) = (i as u8 ^ (i >> 8) as u8, 0xee);
        }
        let was = a_bytes.to_vec();
        let own = host.own_list().unwrap();
        // Within `a` (there and back), from `a` to `b`, and a read alone.
        record(
            true,
            &own.list.list,
            &own.between,
            &[(&a, 33, 0, 100), (&a, 2000, 256, 100), (&a, 5001, 512, 7), (&a, 9, 1024, 4)],
            &[(&a, 2000, 0, 100), (&a, 33, 256, 100), (&b, 77, 512, 7)],
            None,
        );
        // A level behind it, of what it wrote.
        record(false, &own.list.list, &own.between, &[(&b, 77, 2048, 7)], &[(&b, 1077, 2048, 7)], None);
        own.list.close();
        // A list behind it that uses the buffers in other ways.
        let next = host.new_list().unwrap();
        let (out, out_data) = host.shared_buffer(1 << 16).unwrap();
        // SAFETY: an open list; live buffers.
        unsafe {
            next.list.CopyBufferRegion(&out, 0, &own.between, 1024, 4);
            next.list.CopyBufferRegion(&b, 4096, &a, 33, 100);
        }
        next.close();
        host.execute(&[&own.list, &next]);
        // With the debug layer (`VICTORY_D3D12_DEBUG=1`, diagnostics).
        assert_eq!(host.log_messages(), None);
        assert_eq!(a_bytes[2000..2100], was[33..133]);
        assert_eq!(a_bytes[33..133], was[2000..2100]);
        assert_eq!(b_bytes[77..84], was[5001..5008]);
        assert_eq!(b_bytes[1077..1084], was[5001..5008]);
        assert_eq!(b_bytes[4096..4196], was[2000..2100]);
        // SAFETY: a mapping of 64 KiB.
        assert_eq!(unsafe { std::slice::from_raw_parts(out_data, 4) }, &was[9..13]);
        assert!(b_bytes[..77].iter().all(|&x| x == 0xee));
        a_bytes[2000..2100].copy_from_slice(&was[2000..2100]);
        a_bytes[33..133].copy_from_slice(&was[33..133]);
        assert_eq!(a_bytes, &was[..]);
        // As the landing does: its next use records anew.
        POOL.lock().unwrap().push(own);
        let own = host.own_list().unwrap();
        own.list.close();
    }

    /// Compute-shader gather handles large batches of 16-byte-aligned,
    /// 4-byte-aligned, and mixed unaligned fallback reads identically to
    /// `CopyBufferRegion` with zero D3D12 validation errors.
    #[test]
    fn compute_gather_matches_copy_buffer_region() {
        let Some(host) = host() else {
            return; // no host GPU
        };
        let Some(pass) = gather_pass(host) else {
            return;
        };
        let (src, src_data) = host.shared_buffer(256 << 10).unwrap();
        let (dst, dst_data) = host.shared_buffer(256 << 10).unwrap();
        // SAFETY: mappings of 256 KiB.
        let src_bytes = unsafe { std::slice::from_raw_parts_mut(src_data, 256 << 10) };
        let dst_bytes = unsafe { std::slice::from_raw_parts_mut(dst_data, 256 << 10) };
        for (i, b) in src_bytes.iter_mut().enumerate() {
            *b = (i.wrapping_mul(37) ^ (i >> 7)) as u8;
        }
        dst_bytes.fill(0xaa);
        let own = host.own_list().unwrap();
        let (jobs_buf, jobs_ptr) = own.jobs.as_ref().expect("gather job buffer");
        let mut cursor = 0usize;
        // 64 mixed reads: 16-byte-aligned (0x1e0, 0xc0), 4-byte-aligned (0x14, 0x2c),
        // and 2 unaligned reads (fallback to CopyBufferRegion on the same source buffer!).
        let mut reads: Vec<(&ID3D12Resource, u64, u64, u64)> = Vec::new();
        let mut writes: Vec<(&ID3D12Resource, u64, u64, u64)> = Vec::new();
        let mut at = 0u64;
        for i in 0..64u64 {
            let (off, len) = match i % 4 {
                0 => (i * 512, 0x1e0),        // 16-byte aligned, multiple of 16 (480 B)
                1 => (i * 512 + 16, 0xc4),    // 16-byte aligned offset, non-16-byte tail (196 B)
                2 => (i * 512 + 4, 0x38),     // 4-byte aligned only (56 B)
                _ => (i * 512 + 3, 29),       // unaligned -> CopyBufferRegion fallback
            };
            reads.push((&src, off, at, len));
            writes.push((&dst, at, at, len));
            at = (at + len).next_multiple_of(256);
        }
        record(true, &own.list.list, &own.between, &reads, &writes, Some((pass, jobs_buf, *jobs_ptr, &mut cursor)));
        assert!(cursor >= 48, "expected aligned reads to use compute gather, cursor={cursor}");
        own.list.close();
        host.execute(&[&own.list]);
        assert_eq!(host.log_messages(), None);
        for &(_, off, dst_at, len) in &reads {
            let (off, dst_at, len) = (off as usize, dst_at as usize, len as usize);
            assert_eq!(
                &dst_bytes[dst_at..dst_at + len],
                &src_bytes[off..off + len],
                "mismatch at src={off:#x} dst={dst_at:#x} len={len:#x}"
            );
        }
        POOL.lock().unwrap().push(own);
    }

    /// The whole way, in a process of its own with the relay on:
    /// `VICTORY_RELAY=2 VICTORY_CARD_STEPS=2 cargo test -p victory-gpu --lib
    /// card_steps -- --ignored --test-threads=1`. A flight's list writes
    /// part of what the next submission's copy reads, the title wrote the
    /// rest; the copy is done on the card behind the flight, and a second
    /// one reads what the first wrote. Title memory ends as on the CPU.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_CARD_STEPS=2 and a process of its own"]
    fn a_copy_behind_a_flight_reads_what_the_flight_wrote() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        const LEN: usize = 4 << 20;
        // Without it (`TEST_UNWATCHED=1`) the title's bytes cannot be put in
        // under a flight's writes: the flights that declared them are waited
        // for.
        let write_watch = if std::env::var_os("TEST_UNWATCHED").is_some() { 0 } else { 0x20_0000 };
        let Some(host) = host() else {
            return;
        };
        assert!(relay_exact() && stage() == 2, "set VICTORY_RELAY=2 VICTORY_CARD_STEPS=2");
        // Two title buffers: in the first a copy within it, from it into the
        // second, and back.
        let (title, start) = {
            // SAFETY: memory of our own, never freed.
            let base = unsafe { VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT | write_watch, PAGE_READWRITE) }.cast::<u8>();
            assert!(!base.is_null());
            // SAFETY: `LEN` bytes just committed.
            (unsafe { std::slice::from_raw_parts_mut(base, LEN) }, base as usize)
        };
        const HALF: usize = LEN / 2;
        crate::shadow::register(0x1111, start as u64, HALF as u64);
        crate::shadow::register(0x2222, (start + HALF) as u64, HALF as u64);
        let first = crate::shadow::find(start as u64, 64).unwrap();
        let (slow_from, slow_to) = (host.uav_buffer(64 << 20).unwrap(), host.uav_buffer(64 << 20).unwrap());
        let before = DONE[1].load(Ordering::Relaxed);
        let mut lists = Vec::new();
        for round in 0..8usize {
            // The title writes; then a "shader" of a flight writes 300 bytes
            // of what the copy reads, behind some work.
            let seed = |i: usize| (i * 7 + round * 13 + i / 251) as u8;
            for (i, b) in title[4000..6000].iter_mut().enumerate() {
                *b = seed(i);
            }
            let (upload, data) = host.upload_buffer(4096).unwrap();
            for i in 0..300 {
                // SAFETY: inside the mapping.
                unsafe { data.add(i).write(0x80 | (round * 31 + i) as u8) };
            }
            let a = host.new_list().unwrap();
            first.refresh(&a, start as u64, HALF as u64);
            first.gpu_writes(&a, start as u64, HALF as u64);
            // SAFETY: an open list; live buffers.
            unsafe {
                for _ in 0..24 {
                    a.list.CopyBufferRegion(&slow_to, 0, &slow_from, 0, 64 << 20);
                }
                a.list.CopyBufferRegion(&first.buffer, 4500, &upload, 0, 300);
                a.list
                    .ResourceBarrier(&[transition(&first.buffer, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
            }
            a.close();
            host.execute_own(&a);
            // With the flight in the air, beside what it writes.
            for (i, b) in title[5300..5400].iter_mut().enumerate() {
                *b = seed(1300 + i) ^ 0x5c;
            }
            // Thousands of runs of bytes of its own.
            for b in title[1_700_000..1_708_000].iter_mut().step_by(2) {
                *b = 1 + round as u8;
            }
            // Into the second buffer, and within the first.
            let b = host.new_list().unwrap();
            b.defer_copy((start + HALF + 100) as *mut u8, (start + 4001) as *const u8, 1500);
            b.defer_copy((start + 900_001) as *mut u8, (start + 4400) as *const u8, 777);
            b.defer_copy((start + HALF + 10_000) as *mut u8, (start + 1_700_000) as *const u8, 8000);
            // What depends on them: a copy of the first copy, upload memory
            // filled from that, and the first one's bytes copied over.
            b.defer_copy((start + 1_500_000) as *mut u8, (start + HALF + 600) as *const u8, 700);
            let (staging, staged) = b.upload(host, 4096).unwrap();
            b.defer_fill_buffer(&staging, staged, (start + 1_500_100) as *const u8, 500);
            b.defer_copy((start + HALF + 300) as *mut u8, (start + 8000) as *const u8, 64);
            b.close();
            host.execute_own(&b);
            // What the first wrote, read by the next submission.
            let c = host.new_list().unwrap();
            c.defer_copy((start + 1_200_000) as *mut u8, (start + HALF + 100) as *const u8, 1500);
            c.close();
            let number = host.execute_own(&c);
            settle_now(WHY_SYNC);
            assert!(FINISHED.load(Ordering::Acquire) >= number);
            let wanted: Vec<u8> = (0..2000)
                .map(|i| match i {
                    500..800 => 0x80 | (round * 31 + i - 500) as u8,
                    1300..1400 => seed(i) ^ 0x5c,
                    _ => seed(i),
                })
                .collect();
            assert!(title[4000..6000] == wanted[..], "what the flight wrote, round {round}");
            // (The copy over the first one's bytes came last.)
            let mut over = wanted[1..1501].to_vec();
            over[200..264].fill(0);
            assert!(title[HALF + 100..HALF + 1600] == over[..], "the copy to the other buffer, round {round}");
            assert!(title[1_500_000..1_500_700] == wanted[501..1201], "the copy behind a copy, round {round}");
            // SAFETY: the mapping, which the flight wrote and has landed.
            let staged = unsafe { std::slice::from_raw_parts(staged, 500) };
            assert!(staged == &wanted[601..1101], "the fill behind it, round {round}");
            assert!(title[900_001..900_778] == wanted[400..1177], "the copy within the buffer, round {round}");
            assert!(title[1_200_000..1_201_500] == over[..], "the copy of the copy, round {round}");
            assert!(title[HALF..HALF + 100].iter().all(|&x| x == 0));
            assert!(title[HALF + 1600..HALF + 10_000].iter().all(|&x| x == 0));
            assert!(title[HALF + 18_000..].iter().all(|&x| x == 0));
            let runs = &title[HALF + 10_000..HALF + 18_000];
            assert!(runs.chunks(2).all(|b| b == [1 + round as u8, 0]), "the runs, round {round}");
            a.keep(&upload);
            lists.extend([a, b, c]);
        }
        assert_eq!(host.log_messages(), None);
        let done = DONE[1].load(Ordering::Relaxed) - before;
        eprintln!("{done} of 48 copies were done on the card, {} submissions waited", DONE[3].load(Ordering::Relaxed));
        eprintln!("settles for title memory under shader writes: {}", LATE_STATS[WHY_STALE].load(Ordering::Relaxed));
        assert!(done >= 20, "only {done} copies were done on the card");
    }
}
