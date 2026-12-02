//! What goes up to copies in the card's memory goes up as it was when its
//! submission was prepared (`VICTORY_SEND_OWN`, on by default; `0`: as
//! before).
//!
//! The sends were copies out of the copies' CPU sides, which the card makes
//! when it comes to the submission. By then later submissions are prepared
//! (two frames of them with `VICTORY_RELAY`), and their refreshes have
//! written the same CPU sides: the earlier submission's shaders then read a
//! later one's bytes. For what the title's CPU writes that is as on the
//! console (it does not write what the card still reads). But the title's
//! own buffer copies are commands in its lists, and those are done by us
//! when a submission is prepared: "a value to a buffer, a draw that reads
//! it" in one submission and the same with another value in the next is
//! ordinary, and both draws read the second value.
//!
//! So each submission's bytes are taken out of the CPU sides into memory of
//! the submission's own when they are taken from the dirty lists, and the
//! card copies them from there. Runs of a few words, which a refresh that
//! sends only what changed makes many of, go as pairs of offset and value,
//! stored by one dispatch per copy; the others as a copy each.

use super::*;
use crate::shadow::Shadow;

pub(super) fn own() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_OWN").is_none_or(|v| v != "0"))
}

/// Runs up to this many bytes go as pairs.
const SHORT: usize = 256;

/// Whether a run of `len` bytes at offset `at` of a copy goes as pairs.
fn short(at: usize, len: usize) -> bool {
    len <= SHORT && at % 4 == 0 && len % 4 == 0
}

/// Whether a run of `len` bytes at offset `at` of a copy in the card's memory
/// is no copy command of its own, but pairs of one dispatch.
pub(crate) fn goes_as_words(at: usize, len: usize) -> bool {
    own() && short(at, len)
}

/// Whether the title's bytes that go in under flights' writes
/// (`Shadow::merge_under_writes`) go in by whole words
/// (`VICTORY_UNDER_WORDS=0`: by the bytes that changed, as before).
///
/// By bytes nearly every run (a float's three low bytes) was a copy command
/// of its own, and a submission with more than 4,096 of them stood until the
/// flights had landed: 4 to 14 ms of a steady frame (session play-1125-0203:
/// "more changed runs than a submission sends up"), for some 20 KB. Whole
/// words are pairs of one dispatch, and are not counted.
///
/// A word is taken to be the title's or the shaders', not shared: where the
/// title changed a byte of a word of which a flight's shader writes another
/// byte, that byte is as it was before the flight. The landing rests on the
/// same ([`crate::shadow::exact_back`]).
pub(crate) fn words_under() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| own() && std::env::var_os("VICTORY_UNDER_WORDS").is_none_or(|v| v != "0"))
}

const SCATTER: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), SRV(t0), UAV(u0)"
cbuffer Part : register(b0) { uint at; uint count; };
ByteAddressBuffer pairs : register(t0);
RWByteAddressBuffer card : register(u0);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= count) return;
    uint2 p = pairs.Load2(at + id.x * 8u);
    card.Store(p.x, p.y);
}
"#;

pub(super) struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 root signatures and PSOs are immutable free-threaded objects.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

pub(super) fn scatter_pass(host: &Host) -> Option<&'static Pass> {
    pass(host)
}

fn pass(host: &Host) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let code = compile(SCATTER, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        // SAFETY: the code lives through the calls; the root signature is
        // inside it.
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
            name(&pso, || "victory: changed words sent to the card".into());
            Some(Pass { root, pso })
        }
    })
    .as_ref()
}

/// Memory a submission's sends come from, mapped.
pub(super) struct Memory {
    buffer: ID3D12Resource,
    data: usize,
    size: u64,
}

// SAFETY: a D3D12 object (free-threaded) and its mapping, with one owner.
unsafe impl Send for Memory {}

/// What submissions that have run gave back.
static SPARE: Mutex<Vec<Memory>> = Mutex::new(Vec::new());

/// At most this much is kept (of the card's memory, with [`on_card`]).
fn kept() -> u64 {
    if on_card() { 256 << 20 } else { 768 << 20 }
}

/// Whether the memory lies in the card's memory, written by the CPU through
/// the bus (`VICTORY_SEND_BAR=0` to disable; on by default when the GPU
/// supports Resizable BAR / `D3D12_HEAP_TYPE_GPU_UPLOAD`). Now that [`take`]
/// copies in parallel across worker threads with AVX2 streaming stores, filling
/// BAR memory takes ~1 ms CPU while eliminating PCIe DMA copies on the Direct
/// Queue (~3-5 ms GPU).
fn on_card() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_BAR").is_none_or(|v| v != "0"))
}

/// Copies `len` bytes from cached CPU memory `src` to a write-combining upload
/// or Resizable BAR buffer `dst` WITHOUT emitting `sfence` — caller must call
/// `wc_fence()` once after completing a batch of copies on the current thread.
///
/// # Safety
/// `src` and `dst` must be valid, non-overlapping regions of at least `len` bytes.
#[inline]
unsafe fn copy_wc_nofence(src: *const u8, dst: *mut u8, len: usize) {
    if len < 256 {
        // SAFETY: caller contract.
        unsafe { std::ptr::copy_nonoverlapping(src, dst, len) };
        return;
    }
    #[target_feature(enable = "avx2")]
    unsafe fn stream_avx2(mut src: *const u8, mut dst: *mut u8, mut len: usize) {
        use std::arch::x86_64::{__m256i, _mm256_loadu_si256, _mm256_stream_si256};
        let misalign = dst.addr() & 31;
        if misalign != 0 {
            let head = 32 - misalign;
            // SAFETY: len >= 256 > head.
            unsafe { std::ptr::copy_nonoverlapping(src, dst, head) };
            // SAFETY: advancing inside valid regions.
            unsafe {
                src = src.add(head);
                dst = dst.add(head);
            }
            len -= head;
        }
        while len >= 128 {
            // SAFETY: dst is 32-byte aligned and len >= 128.
            unsafe {
                let v0 = _mm256_loadu_si256(src.cast::<__m256i>());
                let v1 = _mm256_loadu_si256(src.add(32).cast::<__m256i>());
                let v2 = _mm256_loadu_si256(src.add(64).cast::<__m256i>());
                let v3 = _mm256_loadu_si256(src.add(96).cast::<__m256i>());
                _mm256_stream_si256(dst.cast::<__m256i>(), v0);
                _mm256_stream_si256(dst.add(32).cast::<__m256i>(), v1);
                _mm256_stream_si256(dst.add(64).cast::<__m256i>(), v2);
                _mm256_stream_si256(dst.add(96).cast::<__m256i>(), v3);
                src = src.add(128);
                dst = dst.add(128);
            }
            len -= 128;
        }
        while len >= 32 {
            // SAFETY: dst is 32-byte aligned and len >= 32.
            unsafe {
                let v = _mm256_loadu_si256(src.cast::<__m256i>());
                _mm256_stream_si256(dst.cast::<__m256i>(), v);
                src = src.add(32);
                dst = dst.add(32);
            }
            len -= 32;
        }
        if len > 0 {
            // SAFETY: remaining tail < 32 bytes.
            unsafe { std::ptr::copy_nonoverlapping(src, dst, len) };
        }
    }
    // SAFETY: caller contract; x86_64 host supports AVX2 (same assumption as `safecopy.rs`).
    unsafe { stream_avx2(src, dst, len) };
}

#[inline]
fn wc_fence() {
    // SAFETY: `sfence` orders prior non-temporal streaming stores globally.
    unsafe { std::arch::x86_64::_mm_sfence() };
}

/// Copies `len` bytes from cached CPU memory `src` to a write-combining upload
/// or Resizable BAR buffer `dst`, followed by `sfence`.
///
/// # Safety
/// `src` and `dst` must be valid, non-overlapping regions of at least `len` bytes.
#[cfg(test)]
#[inline]
unsafe fn copy_wc(src: *const u8, dst: *mut u8, len: usize) {
    // SAFETY: caller contract.
    unsafe { copy_wc_nofence(src, dst, len) };
    wc_fence();
}

fn memory(host: &Host, size: u64) -> Option<Memory> {
    {
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        let fit = spare.iter().enumerate().filter(|(_, m)| m.size >= size).min_by_key(|(_, m)| m.size).map(|(i, _)| i);
        if let Some(i) = fit {
            return Some(spare.swap_remove(i));
        }
    }
    // By doubles, so that the next of about this size finds it: what
    // submissions send differs from frame to frame.
    let size = size.max(8 << 20).next_power_of_two();
    let mapped = if on_card() { host.mapped_card_buffer(size, false) } else { None };
    let (buffer, data) = match mapped {
        Some(made) => made,
        None => host.upload_buffer(size)?,
    };
    name(&buffer, || "bytes a submission sends up".into());
    Some(Memory {
        buffer,
        data: data as usize,
        size,
    })
}

/// The submission has run.
pub(super) fn give_back(memory: Memory) {
    let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
    spare.push(memory);
    spare.sort_by_key(|m| std::cmp::Reverse(m.size));
    while spare.iter().map(|m| m.size).sum::<u64>() > kept() {
        spare.remove(0);
    }
}

/// Since the last frame-rate line: bytes copied, runs copied, words stored,
/// microseconds of taking them out of the CPU sides.
pub(super) static STATS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// One copy's sends: ranges copied (offset in the copy, in the memory,
/// bytes), and its pairs (where in the memory, how many).
struct Copy {
    runs: Vec<(usize, u64, usize)>,
    pairs: (u64, u32),
}

/// Where a submission's bytes are taken to.
pub(super) struct Own {
    memory: Memory,
    copies: Vec<Copy>,
}

/// Runs whose pairs are one piece of work.
const RUNS_AT_A_TIME: usize = 4096;

struct WordBatch<'a> {
    source: usize,
    ranges: &'a [(usize, usize)],
    offset: usize,
}

// Classify each dirty range once while laying out this buffer. Long copies
// precede the packed pairs, so resolve the pair offsets at the end.
fn plan_copy<'a>(source: usize, ranges: &'a [(usize, usize)], at: &mut u64, batches: &mut Vec<WordBatch<'a>>) -> Copy {
    let mut runs = Vec::new();
    let mut words = 0usize;
    let first_batch = batches.len();
    for chunk in ranges.chunks(RUNS_AT_A_TIME) {
        let first_word = words;
        for &(from, to) in chunk {
            let len = to - from;
            if short(from, len) {
                words += len / 4;
            } else {
                runs.push((from, *at, len));
                *at += (len as u64).next_multiple_of(16);
            }
        }
        if words != first_word {
            batches.push(WordBatch { source, ranges: chunk, offset: first_word * 8 });
        }
    }
    let pairs_at = *at;
    for batch in &mut batches[first_batch..] {
        batch.offset += pairs_at as usize;
    }
    *at += (words as u64 * 8).next_multiple_of(16);
    Copy { runs, pairs: (pairs_at, words as u32) }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn batches_pack_the_same_words_and_leave_long_copies_aligned() {
        let ranges: Vec<_> = (0..RUNS_AT_A_TIME * 3 + 7).map(|i| {
            let base = i * 512;
            match (i / RUNS_AT_A_TIME, i % 4) {
                (1, _) => (base, base + 260),
                (_, 0) => (base + 1, base + 5),
                (_, 1) => (base, base + 256),
                (_, 2) => (base, base + 4),
                _ => (base, base + 7),
            }
        }).collect();
        let mut at = 32;
        let mut expected = at;
        let mut batches = Vec::new();
        for (source, input) in [(1, &ranges[..]), (2, &[][..]), (3, &ranges[1..18])] {
            let first_batch = batches.len();
            let copy = plan_copy(source, input, &mut at, &mut batches);
            let mut expected_runs = Vec::new();
            let mut expected_words = Vec::new();
            for &(lo, hi) in input {
                if short(lo, hi - lo) {
                    expected_words.extend((lo..hi).step_by(4));
                } else {
                    expected_runs.push((lo, expected, hi - lo));
                    expected += ((hi - lo) as u64).next_multiple_of(16);
                }
            }
            assert_eq!(copy.runs, expected_runs);
            assert_eq!(copy.pairs, (expected, expected_words.len() as u32));
            let mut words = Vec::new();
            for batch in &batches[first_batch..] {
                assert_eq!(batch.source, source);
                assert_eq!(batch.offset, expected as usize + words.len() * 8);
                for &(lo, hi) in batch.ranges {
                    if short(lo, hi - lo) { words.extend((lo..hi).step_by(4)); }
                }
            }
            assert_eq!(words, expected_words);
            expected += (words.len() as u64 * 8).next_multiple_of(16);
            assert_eq!(at, expected);
        }
    }

    #[test]
    fn copy_wc_preserves_bytes_across_sizes_and_alignments() {
        let src: Vec<u8> = (0..70_000).map(|i| ((i * 31 + 17) & 0xff) as u8).collect();
        let mut dst = vec![0xA5u8; 70_064];
        for &len in &[0usize, 1, 7, 15, 31, 32, 127, 255, 256, 257, 383, 384, 385, 4096, 65536] {
            for src_off in [0usize, 1, 13, 31] {
                for dst_off in [0usize, 1, 7, 16, 31] {
                    dst.fill(0xA5);
                    // SAFETY: disjoint buffers with plenty of slack.
                    unsafe {
                        copy_wc(src.as_ptr().add(src_off), dst.as_mut_ptr().add(dst_off), len);
                    }
                    assert_eq!(&dst[dst_off..dst_off + len], &src[src_off..src_off + len]);
                    if dst_off > 0 {
                        assert_eq!(dst[dst_off - 1], 0xA5);
                    }
                    assert_eq!(dst[dst_off + len], 0xA5);
                }
            }
        }
    }
}

/// Takes what `dirty` sends up out of the CPU sides.
pub(super) fn take(host: &Host, dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)]) -> Option<Own> {
    let began = std::time::Instant::now();
    pass(host)?;
    // Runs of whole words of the copy: only those are pairs. (A byte beside
    // them in a word may be the card's.)
    let short = |&(a, b): &(usize, usize)| short(a, b - a);
    let mut at = 0u64;
    let mut copies = Vec::with_capacity(dirty.len());
    let mut work = Vec::new();
    for (shadow, ranges) in dirty {
        copies.push(plan_copy(shadow.card_data() as usize, ranges, &mut at, &mut work));
    }
    if at == 0 {
        return None;
    }
    let memory = memory(host, at)?;
    let mut moves: Vec<(usize, usize, usize)> = Vec::new();
    let mut move_bytes = 0usize;
    for ((shadow, _), copy) in dirty.iter().zip(&copies) {
        let from = shadow.card_data() as usize;
        for &(a, to, n) in &copy.runs {
            moves.push((from + a, memory.data + to as usize, n));
            move_bytes += n;
        }
    }
    STATS[0].fetch_add(move_bytes as u64, Ordering::Relaxed);
    STATS[1].fetch_add(moves.len() as u64, Ordering::Relaxed);
    STATS[2].fetch_add(copies.iter().map(|c| u64::from(c.pairs.1)).sum(), Ordering::Relaxed);
    // Chunk bulk WC uploads (>= 96 KiB) and run both scatter-word batches and
    // bulk upload chunks inside ONE `each_under` dispatch (halves thread-pool
    // wakeups and overlaps scatter writes with bulk WC memcpy).
    const PARALLEL_MIN: usize = 96 << 10;
    const CHUNK: usize = 64 << 10;
    let mut move_ranges: Vec<(usize, usize, usize)> = Vec::new();
    let mut move_offsets: Vec<usize> = Vec::new();
    let move_jobs = if move_bytes >= PARALLEL_MIN || (!work.is_empty() && !moves.is_empty()) {
        move_ranges.reserve(moves.len() + move_bytes / CHUNK);
        move_offsets.reserve(move_bytes / CHUNK + 2);
        move_offsets.push(0);
        let mut acc = 0usize;
        for (src, dst, len) in moves {
            let mut at = 0;
            while at < len {
                let n = (CHUNK - acc).min(len - at);
                move_ranges.push((src + at, dst + at, n));
                at += n;
                acc += n;
                if acc >= CHUNK {
                    move_offsets.push(move_ranges.len());
                    acc = 0;
                }
            }
        }
        if *move_offsets.last().unwrap() < move_ranges.len() {
            move_offsets.push(move_ranges.len());
        }
        move_offsets.len().saturating_sub(1)
    } else {
        for (src, dst, len) in moves {
            // SAFETY: non-overlapping slices inside live CPU-side copy and WC/BAR upload buffer.
            unsafe { copy_wc_nofence(src as *const u8, dst as *mut u8, len) };
        }
        wc_fence();
        0
    };
    let work_jobs = work.len();
    let total_jobs = work_jobs + move_jobs;
    if total_jobs > 0 {
        let run = |i: usize| {
            if i < work_jobs {
                let WordBatch { source: from, ranges, offset } = work[i];
                let mut to = (memory.data + offset) as *mut u8;
                // Stage scatter pairs in L1 cache (64 pairs = 512 bytes = 8 cache lines)
                // and burst-stream via AVX2 non-temporal stores to PCIe WC/BAR memory.
                let mut stage = [[0u32; 2]; 64];
                let mut n = 0usize;
                for &(a, b) in ranges.iter().filter(|r| short(r)) {
                    for offset in (a..b).step_by(4) {
                        // SAFETY: inside the copy's live CPU-side mapping.
                        let word = unsafe { ((from + offset) as *const u32).read_unaligned() };
                        stage[n] = [offset as u32, word];
                        n += 1;
                        if n == stage.len() {
                            let bytes = n * 8;
                            // SAFETY: disjoint WC/BAR slice of `bytes` reserved for this batch.
                            unsafe {
                                copy_wc_nofence(stage.as_ptr().cast::<u8>(), to, bytes);
                                to = to.add(bytes);
                            }
                            n = 0;
                        }
                    }
                }
                if n > 0 {
                    // SAFETY: remaining tail pairs fit within reserved slice.
                    unsafe { copy_wc_nofence(stage.as_ptr().cast::<u8>(), to, n * 8) };
                }
                wc_fence();
            } else {
                let m = i - work_jobs;
                for &(src, dst, len) in &move_ranges[move_offsets[m]..move_offsets[m + 1]] {
                    // SAFETY: non-overlapping slices inside live CPU-side copy and WC/BAR upload buffer.
                    unsafe { copy_wc_nofence(src as *const u8, dst as *mut u8, len) };
                }
                wc_fence();
            }
        };
        crate::land::each_under(total_jobs, &run);
    }
    STATS[3].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    Some(Own { memory, copies })
}

impl Own {
    /// Records the sends into `list`; the copies that `looked` says are in
    /// `COPY_DEST`, the others in the common state. Those with a "before" are
    /// left readable by compute shaders.
    ///
    /// # Safety
    /// An open list of ours, whose compute state is set anew behind this.
    pub(super) unsafe fn record(
        &self,
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
        looked: impl Fn(&Shadow) -> bool,
    ) {
        // SAFETY: forwarded to `record_with_pass`.
        unsafe { self.record_with_pass(pass(host), list, dirty, looked) };
    }

    /// Same as [`Own::record`] using a pre-initialized [`Pass`] so D3D12
    /// recording can run on a `victory-wide` worker without borrowing `&Host`.
    pub(super) unsafe fn record_with_pass(
        &self,
        scatter: Option<&'static Pass>,
        list: &ID3D12GraphicsCommandList,
        dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
        looked: impl Fn(&Shadow) -> bool,
    ) {
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let dest = D3D12_RESOURCE_STATE_COPY_DEST;
        let (mut first, mut last) = (Vec::new(), Vec::new());
        for ((shadow, _), copy) in dirty.iter().zip(&self.copies) {
            for &(a, from, n) in &copy.runs {
                // SAFETY: the caller's; live buffers, ranges inside them.
                unsafe { list.CopyBufferRegion(&shadow.buffer, a as u64, &self.memory.buffer, from, n as u64) };
            }
            let mut state = (looked(shadow) || !copy.runs.is_empty()).then_some(dest);
            if copy.pairs.1 > 0 {
                if let Some(was) = state {
                    first.push(transition(&shadow.buffer, was, write));
                }
                state = Some(write);
            }
            let hashed = shadow.card_sides().is_some_and(|(_, before, _)| before.is_some());
            if let Some(was) = state
                && hashed
                && (!copy.runs.is_empty() || copy.pairs.1 > 0)
            {
                last.push(transition(&shadow.buffer, was, read));
            }
        }
        // SAFETY: the caller's; live objects.
        unsafe {
            if !first.is_empty() {
                list.ResourceBarrier(&first);
            }
            if let Some(pass) = scatter
                && self.copies.iter().any(|c| c.pairs.1 > 0)
            {
                list.SetComputeRootSignature(&pass.root);
                list.SetPipelineState(&pass.pso);
                list.SetComputeRootShaderResourceView(1, self.memory.buffer.GetGPUVirtualAddress());
                for ((shadow, _), copy) in dirty.iter().zip(&self.copies).filter(|(_, c)| c.pairs.1 > 0) {
                    list.SetComputeRootUnorderedAccessView(2, shadow.buffer.GetGPUVirtualAddress());
                    const MOST: u32 = 64 * D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
                    let (at, words) = copy.pairs;
                    let mut done = 0;
                    while done < words {
                        let n = (words - done).min(MOST);
                        let constants = [at as u32 + done * 8, n];
                        list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                        list.Dispatch(n.div_ceil(64), 1, 1);
                        done += n;
                    }
                }
            }
            if !last.is_empty() {
                list.ResourceBarrier(&last);
            }
        }
    }

    /// The memory, to be kept until the submission has run.
    pub(super) fn memory(self) -> Memory {
        self.memory
    }
}
