//! The console's audio DSP (`chad.dll`): streams that convolve blocks of
//! float samples with an impulse response (reverb, diegetic TV/radio/phone
//! speaker cabinets), or run other block transforms, on a coprocessor.
//!
//! A title connects once with a memory block for the DSP, activates
//! streams, and submits one command per block (gains, an input and an
//! output buffer). Activation hands back a status block whose second word is
//! the ticket of the last completed command and whose fourth is its result;
//! the title checks it one block later and treats a late command as an
//! overrun. Commands complete when submitted here.
//!
//! Hardware IR layout (verified against Xbox Scarlett `chad.dll` IR assets):
//! - Each partition is `N = 2 * frames` floats (`[Re[0], Re[N/2], Re[1], Im[1],
//!   ..., Re[N/2-1], Im[N/2-1]]`), holding the standard `N`-point real FFT of
//!   `[h_{k-1}[0..F], h_k[0..F]]` (with `h_{-1} = 0`).
//! - A trailing `N`-float hardware schedule block starts with `0xFFFF_ACE1`.
//! - Feeding zero-padded input `X_n = RFFT([x_n[0..F], 0..0])` into the
//!   partitioned frequency-domain MAC `Y_n = sum_k X_{n-k} * H_k` and taking
//!   the second half `IRFFT(Y_n)[F..2F]` yields exact linear convolution with
//!   zero extra latency or overlap buffer.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::f64::consts::PI;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

const CONVOLUTION: u32 = 1;
/// Option bits that need a stereo stream, and one convolution refuses.
const STEREO_OPTIONS: u32 = 2 | 8;
const NOT_FOR_CONVOLUTION: u32 = 4;

/// Sentinel dword marking the start of the hardware schedule trailer block at
/// the end of pre-transformed Xbox Scarlett CHAD convolution IRs.
const IR_TRAILER_MAGIC: u32 = 0xFFFF_ACE1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DspMode {
    Convolve,
    Passthrough,
    Silence,
}

fn dsp_mode() -> (DspMode, f32) {
    static MODE: OnceLock<(DspMode, f32)> = OnceLock::new();
    *MODE.get_or_init(|| {
        if let Ok(v) = std::env::var("VICTORY_DSP_MODE") {
            let t = v.trim();
            if t == "0" || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("silence") {
                return (DspMode::Silence, 0.0);
            }
            if t.eq_ignore_ascii_case("passthrough") {
                return (DspMode::Passthrough, 1.0);
            }
            if t.eq_ignore_ascii_case("convolve") || t == "1" {
                return (DspMode::Convolve, 1.0);
            }
        }
        if let Ok(v) = std::env::var("VICTORY_DSP_PASSTHROUGH") {
            let t = v.trim();
            if let Ok(g) = t.parse::<f32>()
                && g.is_finite()
                && g > 0.0
            {
                return (DspMode::Passthrough, g);
            }
        }
        (DspMode::Convolve, 1.0)
    })
}

/// Precomputed tables for a real FFT of length `N = 2 * M` (`M` power of 2).
struct RealFftPlan {
    n: usize,
    m: usize,
    bitrev: Vec<usize>,
    /// Stage twiddles for `M`-point complex FFT (forward: `-sin`, inverse: `+sin`).
    cpx_tw_fwd: Vec<(f32, f32)>,
    cpx_tw_inv: Vec<(f32, f32)>,
    /// Real-unpack twiddles `e^{-i 2pi k / N}` for `k = 0..M`.
    real_tw: Vec<(f32, f32)>,
}

impl RealFftPlan {
    fn new(n: usize) -> Self {
        assert!(n >= 4 && n.is_power_of_two());
        let m = n / 2;
        let bits = m.trailing_zeros();
        let bitrev = (0..m).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();

        // Store stage twiddles contiguously: for len = 2, 4, ..., m, half = len/2 entries.
        let mut cpx_tw_fwd = Vec::with_capacity(m);
        let mut cpx_tw_inv = Vec::with_capacity(m);
        let mut len = 2;
        while len <= m {
            let half = len / 2;
            let step = 2.0 * PI / (len as f64);
            for k in 0..half {
                let ang = step * (k as f64);
                let c = ang.cos() as f32;
                let s = ang.sin() as f32;
                cpx_tw_fwd.push((c, -s));
                cpx_tw_inv.push((c, s));
            }
            len <<= 1;
        }

        let real_tw = (0..m)
            .map(|k| {
                let ang = 2.0 * PI * (k as f64) / (n as f64);
                (ang.cos() as f32, -(ang.sin() as f32))
            })
            .collect();

        Self {
            n,
            m,
            bitrev,
            cpx_tw_fwd,
            cpx_tw_inv,
            real_tw,
        }
    }

    fn for_len(n: usize) -> Arc<Self> {
        match n {
            1024 => {
                static P1024: OnceLock<Arc<RealFftPlan>> = OnceLock::new();
                P1024.get_or_init(|| Arc::new(Self::new(1024))).clone()
            }
            2048 => {
                static P2048: OnceLock<Arc<RealFftPlan>> = OnceLock::new();
                P2048.get_or_init(|| Arc::new(Self::new(2048))).clone()
            }
            4096 => {
                static P4096: OnceLock<Arc<RealFftPlan>> = OnceLock::new();
                P4096.get_or_init(|| Arc::new(Self::new(4096))).clone()
            }
            _ => Arc::new(Self::new(n)),
        }
    }

    fn fft_complex(&self, buf: &mut [(f32, f32)], inverse: bool) {
        let m = self.m;
        debug_assert_eq!(buf.len(), m);
        for (i, &j) in self.bitrev.iter().enumerate() {
            if i < j {
                buf.swap(i, j);
            }
        }
        let tw = if inverse { &self.cpx_tw_inv } else { &self.cpx_tw_fwd };
        let mut tw_off = 0usize;
        let mut len = 2usize;
        while len <= m {
            let half = len / 2;
            let stage_tw = &tw[tw_off..tw_off + half];
            for chunk in buf.chunks_exact_mut(len) {
                let (lo, hi) = chunk.split_at_mut(half);
                for k in 0..half {
                    let (wr, wi) = stage_tw[k];
                    let (vr, vi) = hi[k];
                    let tr = vr * wr - vi * wi;
                    let ti = vr * wi + vi * wr;
                    let (ur, ui) = lo[k];
                    lo[k] = (ur + tr, ui + ti);
                    hi[k] = (ur - tr, ui - ti);
                }
            }
            tw_off += half;
            len <<= 1;
        }
        if inverse {
            let inv_m = 1.0 / (m as f32);
            for c in buf.iter_mut() {
                c.0 *= inv_m;
                c.1 *= inv_m;
            }
        }
    }

    /// Forward `N`-point real FFT of `[input[0..F], 0..0]` into packed layout
    /// `[Re[0], Re[N/2], Re[1], Im[1], ..., Re[N/2-1], Im[N/2-1]]`.
    fn rfft_zero_padded(&self, input: &[f32], scratch: &mut [(f32, f32)], out: &mut [f32]) {
        let m = self.m;
        let half_m = m / 2;
        debug_assert_eq!(input.len(), m);
        debug_assert_eq!(scratch.len(), m);
        debug_assert_eq!(out.len(), self.n);

        // Pack first half (input[0..m] -> m/2 complex pairs), second half is zero.
        for k in 0..half_m {
            let a = input[2 * k];
            let b = input[2 * k + 1];
            scratch[k] = (if a.is_finite() { a } else { 0.0 }, if b.is_finite() { b } else { 0.0 });
        }
        scratch[half_m..m].fill((0.0, 0.0));

        self.fft_complex(scratch, false);

        // Unpack DC and Nyquist.
        let (z0r, z0i) = scratch[0];
        out[0] = z0r + z0i;
        out[1] = z0r - z0i;

        // Unpack bins k = 1..m/2 and m - k simultaneously.
        for k in 1..half_m {
            let (ar, ai) = scratch[k];
            let (br, bi_neg) = scratch[m - k];
            let bi = -bi_neg; // conj(Z[m - k])
            let er = 0.5 * (ar + br);
            let ei = 0.5 * (ai + bi);
            let or = 0.5 * (ai - bi);
            let oi = -0.5 * (ar - br);
            let (wr, wi) = self.real_tw[k];
            let tr = wr * or - wi * oi;
            let ti = wr * oi + wi * or;
            out[2 * k] = er + tr;
            out[2 * k + 1] = ei + ti;
            let mk = m - k;
            out[2 * mk] = er - tr;
            out[2 * mk + 1] = -(ei - ti);
        }

        // Midpoint k = m/2: Z[m/2] = (ar, ai), conj(Z[m/2]) = (ar, -ai), W = -i -> X[m/2] = conj(Z[m/2]).
        let (mr, mi) = scratch[half_m];
        out[m] = mr;
        out[m + 1] = -mi;
    }

    /// Inverse `N`-point real FFT from packed layout `[Re[0], Re[N/2], ...]`
    /// into time-domain `scratch` (`x[2k] = scratch[k].0`, `x[2k+1] = scratch[k].1`).
    fn irfft_packed(&self, packed: &[f32], scratch: &mut [(f32, f32)]) {
        let m = self.m;
        let half_m = m / 2;
        debug_assert_eq!(packed.len(), self.n);
        debug_assert_eq!(scratch.len(), m);

        scratch[0] = (0.5 * (packed[0] + packed[1]), 0.5 * (packed[0] - packed[1]));

        for k in 1..half_m {
            let xr = packed[2 * k];
            let xi = packed[2 * k + 1];
            let mk = m - k;
            let yr = packed[2 * mk];
            let yi = -packed[2 * mk + 1]; // conj(X[m - k])

            let er = 0.5 * (xr + yr);
            let ei = 0.5 * (xi + yi);
            let dr = 0.5 * (xr - yr);
            let di = 0.5 * (xi - yi);

            // W_inv = conj(real_tw[k]) = (wr, -wi).
            let (wr, wi_fwd) = self.real_tw[k];
            let wi = -wi_fwd;
            let or = dr * wr - di * wi;
            let oi = dr * wi + di * wr;

            // Z[k] = E + i * O
            scratch[k] = (er - oi, ei + or);
            // Z[m - k] = conj(E - i * O) = (er + oi, -(ei - or))
            scratch[mk] = (er + oi, or - ei);
        }

        // Midpoint k = m/2: X[m/2] = (xr, xi) -> Z[m/2] = conj(X[m/2]).
        scratch[half_m] = (packed[m], -packed[m + 1]);

        self.fft_complex(scratch, true);
    }
}

/// Partitioned frequency-domain convolution state for one channel.
struct ConvolverChannel {
    plan: Arc<RealFftPlan>,
    /// Active (non-zero) IR partitions: `(partition_index, spectrum[N])`.
    partitions: Vec<(usize, Vec<f32>)>,
    /// Number of input-spectrum ring slots (`max_partition_index + 1`).
    ring_len: usize,
    /// Circular buffer of past `RFFT([x_m, 0])` spectra (`ring_len * N`).
    ring: Vec<f32>,
    /// Whether each slot in `ring` has non-zero energy.
    ring_nonzero: Vec<bool>,
    /// Slot index of the most recent spectrum.
    head: usize,
    /// Scratch complex buffer of length `M = N / 2`.
    scratch: Vec<(f32, f32)>,
    /// Scratch packed spectrum accumulator of length `N`.
    acc: Vec<f32>,
}

impl ConvolverChannel {
    fn new(frames: usize, ir_blocks: &[&[f32]]) -> Self {
        let n = frames * 2;
        let plan = RealFftPlan::for_len(n);
        let mut partitions = Vec::new();
        let mut max_k = 0usize;
        for (k, blk) in ir_blocks.iter().enumerate() {
            let peak = blk.iter().fold(0.0f32, |m, &v| if v.is_finite() { m.max(v.abs()) } else { m });
            if peak > 1e-12 {
                let clean: Vec<f32> = blk.iter().map(|&v| if v.is_finite() { v } else { 0.0 }).collect();
                partitions.push((k, clean));
                max_k = k;
            }
        }
        let ring_len = if partitions.is_empty() { 1 } else { max_k + 1 };
        Self {
            plan,
            partitions,
            ring_len,
            ring: vec![0.0; ring_len * n],
            ring_nonzero: vec![false; ring_len],
            head: 0,
            scratch: vec![(0.0, 0.0); frames],
            acc: vec![0.0; n],
        }
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], g0: f32, g1: f32) {
        let frames = self.plan.m;
        let n = self.plan.n;
        debug_assert_eq!(input.len(), frames);
        debug_assert_eq!(output.len(), frames);

        if self.partitions.is_empty() {
            output.fill(0.0);
            return;
        }

        let in_nonzero = input.iter().any(|&s| s.is_finite() && s.abs() > 1e-12);
        // Advance ring head backward so slot `(head + k) % ring_len` is `k` blocks ago.
        self.head = if self.head == 0 { self.ring_len - 1 } else { self.head - 1 };
        let head = self.head;
        let slot = &mut self.ring[head * n..(head + 1) * n];
        if in_nonzero {
            self.plan.rfft_zero_padded(input, &mut self.scratch, slot);
            self.ring_nonzero[head] = true;
        } else {
            if self.ring_nonzero[head] {
                slot.fill(0.0);
                self.ring_nonzero[head] = false;
            }
        }

        // Fast path: if every partition's corresponding input slot is silent, output silence.
        let mut any_work = false;
        self.acc.fill(0.0);
        for &(k, ref h) in &self.partitions {
            let idx = (head + k) % self.ring_len;
            if !self.ring_nonzero[idx] {
                continue;
            }
            any_work = true;
            let x = &self.ring[idx * n..(idx + 1) * n];
            self.acc[0] += x[0] * h[0];
            self.acc[1] += x[1] * h[1];
            // Complex MAC on bins 1..N/2 (paired floats).
            let mut j = 2;
            while j < n {
                let xr = x[j];
                let xi = x[j + 1];
                let hr = h[j];
                let hi = h[j + 1];
                self.acc[j] += xr * hr - xi * hi;
                self.acc[j + 1] += xr * hi + xi * hr;
                j += 2;
            }
        }

        if !any_work {
            output.fill(0.0);
            return;
        }

        self.plan.irfft_packed(&self.acc, &mut self.scratch);

        // Exact linear convolution lives in the second half `[frames .. 2*frames]`,
        // which is unpacked in `scratch[frames/2 .. frames]` as `(even, odd)` pairs.
        let half_m = frames / 2;
        let g0 = if g0.is_finite() { g0 } else { 0.0 };
        let g1 = if g1.is_finite() { g1 } else { g0 };
        if (g1 - g0).abs() <= 1e-6 {
            for k in 0..half_m {
                let (even, odd) = self.scratch[half_m + k];
                output[2 * k] = if even.is_finite() { even * g0 } else { 0.0 };
                output[2 * k + 1] = if odd.is_finite() { odd * g0 } else { 0.0 };
            }
        } else {
            let step = (g1 - g0) / (frames as f32);
            for k in 0..half_m {
                let (even, odd) = self.scratch[half_m + k];
                let i0 = 2 * k;
                let ga = g0 + step * (i0 as f32);
                let gb = ga + step;
                output[i0] = if even.is_finite() { even * ga } else { 0.0 };
                output[i0 + 1] = if odd.is_finite() { odd * gb } else { 0.0 };
            }
        }
    }
}

/// Split an IR buffer into valid `N`-float FFT partition slices for each
/// channel, stopping at `IR_TRAILER_MAGIC` (`0xFFFF_ACE1`) hardware schedule
/// trailer blocks.
fn parse_ir_channels<'a>(ir: &'a [f32], frames: usize, channels: usize) -> Vec<Vec<&'a [f32]>> {
    let n = frames * 2;
    let total_blocks = ir.len() / n;
    let mut sections: Vec<Vec<&'a [f32]>> = Vec::new();
    let mut cur: Vec<&'a [f32]> = Vec::new();
    for b in 0..total_blocks {
        let blk = &ir[b * n..(b + 1) * n];
        if blk[0].to_bits() == IR_TRAILER_MAGIC {
            sections.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(blk);
    }
    if !cur.is_empty() {
        sections.push(cur);
    }

    if channels == 1 {
        return vec![sections.into_iter().next().unwrap_or_default()];
    }
    if sections.len() >= channels {
        sections.truncate(channels);
        return sections;
    }
    // Single shared IR for stereo: clone slice references for both channels.
    let shared = sections.into_iter().next().unwrap_or_default();
    (0..channels).map(|_| shared.clone()).collect()
}

pub struct Dsp {
    max_streams: u32,
    active: Mutex<u32>,
}

/// What activation describes.
#[repr(C, packed)]
pub struct StreamDesc {
    kind: u32,
    options: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    ir: *const f32,
}

/// The status block a stream's owner polls.
#[repr(C)]
pub struct Status {
    submitted: u32,
    completed: u32,
    reserved: u32,
    result: HRESULT,
}

pub struct Stream {
    dsp: *mut Dsp,
    id: u32,
    kind: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    convolvers: Vec<ConvolverChannel>,
    status: Box<Status>,
}

/// One block of work.
#[repr(C)]
pub struct Command {
    gains: [f32; 2],
    input: *const f32,
    output: *mut f32,
    reserved: u64,
}

pub extern "system" fn XDspConnectWithMaximumStreamLimit(
    base: *mut c_void,
    base_length: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    out: *mut *mut Dsp,
) -> HRESULT {
    if base.is_null()
        || !(0x1_0000..=0x1F40_0000).contains(&base_length)
        || ir_seconds > 0x80
        || max_streams > 0x100
        || max_channels > 2
    {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    let (mode, scale) = dsp_mode();
    tracing::info!(
        base_length,
        ir_seconds,
        max_streams,
        max_channels,
        mode = ?mode,
        scale,
        "audio DSP connected"
    );
    let dsp = Box::new(Dsp {
        max_streams,
        active: Mutex::new(0),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(dsp)) };
    S_OK
}

pub extern "system" fn XDspDisconnect(dsp: *mut Dsp) -> HRESULT {
    if dsp.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspConnectWithMaximumStreamLimit`; disconnected
    // once, after its streams.
    drop(unsafe { Box::from_raw(dsp) });
    S_OK
}

fn valid(desc: &StreamDesc) -> bool {
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let shape = if kind == CONVOLUTION {
        (1..=2).contains(&channels)
            && matches!(frames, 0x200 | 0x400)
            && options & NOT_FOR_CONVOLUTION == 0
    } else {
        channels == 1 && matches!(frames, 0x200 | 0x400 | 0x800)
    };
    shape && (options & STEREO_OPTIONS == 0 || channels == 2)
}

pub extern "system" fn XDspActivate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
) -> HRESULT {
    if status.is_null() || stream.is_null() {
        return E_POINTER;
    }
    if dsp.is_null() || desc.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes its description.
    let desc = unsafe { &*desc };
    if !valid(desc) {
        return E_INVALIDARG;
    }
    let (kind, options, frames, channels, ir_floats, ir_ptr) = (
        desc.kind,
        desc.options,
        desc.frames,
        desc.channels,
        desc.ir_floats,
        desc.ir,
    );
    static NEXT_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let convolvers = if kind == CONVOLUTION && !ir_ptr.is_null() && ir_floats >= frames * 2 {
        // SAFETY: title's IR buffer of `ir_floats` f32 values.
        let ir = unsafe { std::slice::from_raw_parts(ir_ptr, ir_floats as usize) };
        let ch_blocks = parse_ir_channels(ir, frames as usize, channels as usize);
        ch_blocks
            .into_iter()
            .map(|blks| ConvolverChannel::new(frames as usize, &blks))
            .collect()
    } else {
        Vec::new()
    };
    if audio_trace() {
        let active_parts: Vec<usize> = convolvers.iter().map(|c| c.partitions.len()).collect();
        tracing::info!(
            id,
            kind,
            options,
            frames,
            channels,
            ir_floats,
            active_parts = ?active_parts,
            "audio trace: XDsp activate"
        );
    }
    tracing::debug!(
        kind,
        options,
        frames,
        channels,
        "audio DSP stream activated"
    );
    {
        // SAFETY: a connection from `XDspConnectWithMaximumStreamLimit`.
        let dsp = unsafe { &*dsp };
        let mut active = dsp.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= dsp.max_streams {
            return E_OUTOFMEMORY;
        }
        *active += 1;
    }
    let new = Box::new(Stream {
        dsp,
        id,
        kind,
        frames,
        channels,
        ir_floats,
        convolvers,
        status: Box::new(Status {
            submitted: 0,
            completed: 0,
            reserved: 0,
            result: S_OK,
        }),
    });
    // SAFETY: checked non-null.
    unsafe {
        status.write(&*new.status);
        stream.write(Box::into_raw(new));
    }
    S_OK
}

pub extern "system" fn XDspDeactivate(stream: *mut Stream) -> HRESULT {
    if stream.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspActivate`; deactivated once.
    let stream = unsafe { Box::from_raw(stream) };
    // SAFETY: the connection outlives its streams.
    let dsp = unsafe { &*stream.dsp };
    *dsp.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
    S_OK
}

fn audio_trace() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_AUDIO_TRACE").is_some_and(|v| v == "1"))
}

struct DspTrace {
    since: Instant,
    calls: u64,
    nonzero_in: u64,
    max_in_peak: f32,
    max_out_peak: f32,
    max_g0: f32,
    max_g1: f32,
    by_stream: std::collections::BTreeMap<u32, (u32, u32, f32, f32)>,
}

static DSP_TRACE: Mutex<Option<DspTrace>> = Mutex::new(None);

/// Runs convolution (or configured DSP mode) and completes the command at once.
pub extern "system" fn XDspSubmitCommand(
    stream: *mut Stream,
    command: *const Command,
    ticket: *mut u32,
) -> HRESULT {
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: a stream from `XDspActivate`, the title's command.
    let (stream, command) = unsafe { (&mut *stream, &*command) };
    let frames = stream.frames as usize;
    let channels = stream.channels as usize;
    let samples = frames * channels;
    let (mode, scale) = dsp_mode();

    if !command.output.is_null() && samples > 0 {
        // SAFETY: the title's output buffer holds one block of the stream.
        let out = unsafe { std::slice::from_raw_parts_mut(command.output, samples) };
        match mode {
            DspMode::Convolve
                if stream.kind == CONVOLUTION
                    && !command.input.is_null()
                    && stream.convolvers.len() == channels =>
            {
                // SAFETY: title's input block for this stream.
                let inp = unsafe { std::slice::from_raw_parts(command.input, samples) };
                if channels == 1 {
                    stream.convolvers[0].process(
                        inp,
                        out,
                        command.gains[0],
                        command.gains[1],
                    );
                } else {
                    for c in 0..channels {
                        let g = command.gains[c.min(1)];
                        stream.convolvers[c].process(
                            &inp[c * frames..(c + 1) * frames],
                            &mut out[c * frames..(c + 1) * frames],
                            g,
                            g,
                        );
                    }
                }
            }
            DspMode::Passthrough if !command.input.is_null() => {
                // SAFETY: title's input block for this stream.
                let inp = unsafe { std::slice::from_raw_parts(command.input, samples) };
                let gain = command.gains[0] * scale;
                for (d, &s) in out.iter_mut().zip(inp) {
                    *d = if s.is_finite() { s * gain } else { 0.0 };
                }
            }
            _ => {
                out.fill(0.0);
            }
        }
    }

    if audio_trace() {
        let mut in_pk = 0.0f32;
        if !command.input.is_null() && samples > 0 {
            // SAFETY: title's input block for this stream.
            let inp = unsafe { std::slice::from_raw_parts(command.input, samples) };
            for &s in inp {
                let a = s.abs();
                if a.is_finite() && a > in_pk {
                    in_pk = a;
                }
            }
        }
        let mut out_pk = 0.0f32;
        if !command.output.is_null() && samples > 0 {
            // SAFETY: title's output block for this stream.
            let out = unsafe { std::slice::from_raw_parts(command.output, samples) };
            for &s in out {
                let a = s.abs();
                if a.is_finite() && a > out_pk {
                    out_pk = a;
                }
            }
        }
        let mut g = DSP_TRACE.lock().unwrap_or_else(|e| e.into_inner());
        let t = g.get_or_insert_with(|| DspTrace {
            since: Instant::now(),
            calls: 0,
            nonzero_in: 0,
            max_in_peak: 0.0,
            max_out_peak: 0.0,
            max_g0: 0.0,
            max_g1: 0.0,
            by_stream: std::collections::BTreeMap::new(),
        });
        t.calls += 1;
        if in_pk > 1e-6 {
            t.nonzero_in += 1;
        }
        t.max_in_peak = t.max_in_peak.max(in_pk);
        t.max_out_peak = t.max_out_peak.max(out_pk);
        t.max_g0 = t.max_g0.max(command.gains[0].abs());
        t.max_g1 = t.max_g1.max(command.gains[1].abs());
        let e = t
            .by_stream
            .entry(stream.id)
            .or_insert((stream.ir_floats, 0, 0.0, 0.0));
        e.1 += 1;
        e.2 = e.2.max(in_pk);
        e.3 = e.3.max(out_pk);
        if t.since.elapsed() >= Duration::from_secs(2) {
            tracing::info!(
                calls = t.calls,
                nonzero_in = t.nonzero_in,
                max_in_peak = t.max_in_peak,
                max_out_peak = t.max_out_peak,
                max_g0 = t.max_g0,
                max_g1 = t.max_g1,
                streams = ?t.by_stream,
                "audio trace: XDsp summary"
            );
            t.since = Instant::now();
            t.calls = 0;
            t.nonzero_in = 0;
            t.max_in_peak = 0.0;
            t.max_out_peak = 0.0;
            t.max_g0 = 0.0;
            t.max_g1 = 0.0;
            t.by_stream.clear();
        }
    }

    let status = &mut *stream.status;
    let next = status.submitted.wrapping_add(1);
    // SAFETY: the status block is read by title code on other threads.
    unsafe {
        std::ptr::write_volatile(&mut status.submitted, next);
        std::ptr::write_volatile(&mut status.result, S_OK);
        std::ptr::write_volatile(&mut status.completed, next);
    }
    if !ticket.is_null() {
        // SAFETY: optional out parameter.
        unsafe { ticket.write(next) };
    }
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dsp",
        dlls: &["chad.dll"],
        exports: vec![
            hle_export!(XDspConnectWithMaximumStreamLimit),
            hle_export!(XDspDisconnect),
            hle_export!(XDspActivate),
            hle_export!(XDspDeactivate),
            hle_export!(XDspSubmitCommand),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a CHAD-format partitioned IR buffer (`[H_0, H_1, ..., trailer]`)
    /// from a time-domain impulse response `h`.
    fn bake_chad_ir(frames: usize, h: &[f32]) -> Vec<f32> {
        let n = frames * 2;
        let plan = RealFftPlan::for_len(n);
        let nblk = h.len().div_ceil(frames).max(1) + 1; // +1 for tail overlap
        let mut out = Vec::with_capacity((nblk + 1) * n);
        let mut scratch = vec![(0.0f32, 0.0f32); frames];
        let mut spec = vec![0.0f32; n];
        for b in 0..nblk {
            // CHAD partition `b` holds RFFT([p_{b-1}, p_b]).
            let mut time = vec![0.0f32; n];
            if b > 0 {
                let s = (b - 1) * frames;
                for i in 0..frames {
                    if s + i < h.len() {
                        time[i] = h[s + i];
                    }
                }
            }
            let s = b * frames;
            for i in 0..frames {
                if s + i < h.len() {
                    time[frames + i] = h[s + i];
                }
            }
            // Full N-point real FFT via complex FFT on scratch.
            for k in 0..frames {
                scratch[k] = (time[2 * k], time[2 * k + 1]);
            }
            plan.fft_complex(&mut scratch, false);
            let (z0r, z0i) = scratch[0];
            spec[0] = z0r + z0i;
            spec[1] = 0.0; // Xbox CHAD zeroes Nyquist bin
            let half_m = frames / 2;
            for k in 1..half_m {
                let (ar, ai) = scratch[k];
                let (br, bi_neg) = scratch[frames - k];
                let bi = -bi_neg;
                let er = 0.5 * (ar + br);
                let ei = 0.5 * (ai + bi);
                let or = 0.5 * (ai - bi);
                let oi = -0.5 * (ar - br);
                let (wr, wi) = plan.real_tw[k];
                let tr = wr * or - wi * oi;
                let ti = wr * oi + wi * or;
                spec[2 * k] = er + tr;
                spec[2 * k + 1] = ei + ti;
                let mk = frames - k;
                spec[2 * mk] = er - tr;
                spec[2 * mk + 1] = -(ei - ti);
            }
            spec[frames] = scratch[half_m].0;
            spec[frames + 1] = -scratch[half_m].1;
            out.extend_from_slice(&spec);
        }
        // Append hardware trailer block starting with 0xFFFF_ACE1.
        let mut trailer = vec![0.0f32; n];
        trailer[0] = f32::from_bits(IR_TRAILER_MAGIC);
        out.extend_from_slice(&trailer);
        out
    }

    #[test]
    fn real_fft_roundtrip_zero_padded() {
        let frames = 1024;
        let plan = RealFftPlan::for_len(frames * 2);
        let input: Vec<f32> = (0..frames)
            .map(|i| (i as f32 * 0.07).sin() + 0.4 * (i as f32 * 0.23).cos())
            .collect();
        let mut scratch = vec![(0.0f32, 0.0f32); frames];
        let mut spec = vec![0.0f32; frames * 2];
        plan.rfft_zero_padded(&input, &mut scratch, &mut spec);
        plan.irfft_packed(&spec, &mut scratch);
        for k in 0..(frames / 2) {
            let (e, o) = scratch[k];
            assert!((e - input[2 * k]).abs() < 1e-4, "mismatch at {}", 2 * k);
            assert!((o - input[2 * k + 1]).abs() < 1e-4, "mismatch at {}", 2 * k + 1);
        }
        for k in (frames / 2)..frames {
            let (e, o) = scratch[k];
            assert!(e.abs() < 1e-4 && o.abs() < 1e-4, "non-zero tail at {k}");
        }
    }

    #[test]
    fn partitioned_convolution_matches_linear_across_blocks() {
        let frames = 512;
        // Multi-block impulse response spanning 3 partitions with sharp & delayed taps.
        let mut h = vec![0.0f32; frames * 2 + 137];
        h[0] = 0.6;
        h[12] = -0.8;
        h[311] = 0.35;
        h[frames + 45] = -0.25;
        h[frames * 2 + 100] = 0.15;
        let ir = bake_chad_ir(frames, &h);

        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(
                base.as_mut_ptr().cast(),
                0x10_0000,
                24,
                0x80,
                1,
                &mut dsp
            ),
            S_OK
        );
        let desc = StreamDesc {
            kind: CONVOLUTION,
            options: 0,
            frames: frames as u32,
            channels: 1,
            ir_floats: ir.len() as u32,
            ir: ir.as_ptr(),
        };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);

        // Stream 5 blocks and compare against direct time-domain convolution.
        let total = frames * 5;
        let x: Vec<f32> = (0..total)
            .map(|n| (n as f32 * 0.05).sin() + 0.3 * (n as f32 * 0.19).cos() + if n == 200 { 1.0 } else { 0.0 })
            .collect();
        let mut y = Vec::with_capacity(total);
        let mut out_blk = vec![0.0f32; frames];
        for blk in 0..5 {
            let command = Command {
                gains: [0.5, 0.5],
                input: x[blk * frames..].as_ptr(),
                output: out_blk.as_mut_ptr(),
                reserved: 0,
            };
            let mut ticket = 0;
            assert_eq!(XDspSubmitCommand(stream, &command, &mut ticket), S_OK);
            y.extend_from_slice(&out_blk);
        }

        let mut max_err = 0.0f32;
        for n in 0..total {
            let mut acc = 0.0f32;
            let k_max = (n + 1).min(h.len());
            for j in 0..k_max {
                acc += x[n - j] * h[j];
            }
            let expected = acc * 0.5;
            max_err = max_err.max((y[n] - expected).abs());
        }
        // Tolerance accounts for zeroed Nyquist bin in CHAD IR format (~sum(h)/N).
        assert!(max_err < 3e-3, "max convolution error too large: {max_err}");

        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }

    #[test]
    fn convolution_stream_as_the_title_drives_it() {
        let mut base = vec![0u8; 0x10_0000];
        let mut dsp = std::ptr::null_mut();
        assert_eq!(
            XDspConnectWithMaximumStreamLimit(
                base.as_mut_ptr().cast(),
                0x10_0000,
                24,
                0x80,
                1,
                &mut dsp
            ),
            S_OK
        );
        let ir = vec![0f32; 0x800];
        // Stereo convolution with option 2, as the title asks for.
        let desc = StreamDesc {
            kind: CONVOLUTION,
            options: 2,
            frames: 0x400,
            channels: 2,
            ir_floats: 0x800,
            ir: ir.as_ptr(),
        };
        let (mut status, mut stream) = (std::ptr::null(), std::ptr::null_mut());
        assert_eq!(XDspActivate(dsp, &desc, &mut status, &mut stream), S_OK);
        let mut output = vec![1f32; 0x800];
        let input = vec![0.5f32; 0x800];
        let command = Command {
            gains: [1.0, 1.0],
            input: input.as_ptr(),
            output: output.as_mut_ptr(),
            reserved: 0,
        };
        let mut ticket = 0;
        assert_eq!(XDspSubmitCommand(stream, &command, &mut ticket), S_OK);
        // SAFETY: the stream's status block.
        let (completed, result) = unsafe { ((*status).completed, (*status).result) };
        assert_eq!((completed, result), (ticket, S_OK));
        assert!(output.iter().all(|&s| s == 0.0));
        assert_eq!(XDspDeactivate(stream), S_OK);

        // Mono streams refuse stereo options; transforms are mono only.
        let bad = StreamDesc {
            channels: 1,
            ..desc
        };
        assert_eq!(
            XDspActivate(dsp, &bad, &mut status, &mut stream),
            E_INVALIDARG
        );
        let transform = StreamDesc {
            kind: 2,
            options: 0,
            channels: 1,
            ir_floats: 0,
            ir: std::ptr::null(),
            ..desc
        };
        assert_eq!(
            XDspActivate(dsp, &transform, &mut status, &mut stream),
            S_OK
        );
        assert_eq!(XDspDeactivate(stream), S_OK);
        assert_eq!(XDspDisconnect(dsp), S_OK);
    }
}
