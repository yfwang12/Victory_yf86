//! Compiled host pipelines kept on disk, and the title pipelines worth
//! starting early (decision 0007, "Pipeline cache").
//!
//! 1. Every host pipeline goes into the host's pipeline library, named by
//!    a hash of all that its host description holds (the translated
//!    shaders' code, which changes when a translation does, our root
//!    signature, the graphics state). The library is saved under the cache
//!    folder; the host refuses a library of another adapter or driver, and
//!    an entry whose description differs, so neither is ever used.
//! 2. The title pipelines a run drew or dispatched with are listed by a key
//!    known when the title creates them (their shader containers and
//!    graphics state); the next run hands those to the workers at
//!    creation, during loading.
//!
//! Library calls overlap: the host documents the library as safe to use
//! from several threads ("The pipeline library is thread-safe to use, and
//! will internally synchronize as necessary", `CreatePipelineLibrary`,
//! Thread Safety), with one exception kept here: two loads of the same
//! pipeline are made one after the other ([`same_name`]). Under one lock of
//! ours for every call, the eight workers made pipelines one at a time:
//! 87 to 96 of 110 looks at each worker found it waiting for that lock
//! (run 49), and an earlier run's 2,300 pipelines, all in the library, were
//! still being loaded 46 s into the opening cutscene.
//! `VICTORY_LIBRARY_LOCK=1`: one call at a time, as before.
//!
//! The library's file is mapped, not read into memory ([`Blob`]): the host
//! keeps pointing into the bytes it was made from for as long as it lives,
//! and read into a buffer they were 1,352 MB of the process's own memory
//! for the whole run (run 60), all of it in physical memory. Mapped, the
//! pages are the file's: only those the host reads are in memory, and the
//! system can drop them without writing them anywhere. A save writes the
//! new library through a mapping of the new file in the same way (a buffer
//! of the library's size was made, filled and written out at each save).
//! `VICTORY_LIBRARY_MAP=0`: read and written through buffers, as before.
//!
//! The mapped file's handle stays open for as long as the mapping lives
//! ([`holds`]). A save renames the new library over the file this run has
//! mapped, and with the handle closed Windows then gives up the old file's
//! contents: every page of the mapping that is not in memory at that
//! moment, or leaves memory later (the trim below, or Windows taking pages
//! back), reads as zeros from then on. The host's library reads such pages
//! as stored pipelines; the driver, handed a pipeline of zeros, removes the
//! device with DXGI_ERROR_DRIVER_INTERNAL_ERROR (runs 72, 73 and 82, each
//! within 5 ms of the first library call after a save and a trim; and the
//! library run 77 saved from such pages was refused by run 78). Measured
//! with a 64 MB file written past the system's cache, mapped and replaced:
//! 16,352 of 16,384 pages read zeros with the handle closed, none with it
//! open (the test below). `VICTORY_LIBRARY_HANDLE=0`: closed, as before.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{HSTRING, Interface, PCWSTR};

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the pipeline library and the early list in `dir` from now on.
pub fn use_pipeline_cache(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// The folder the library is kept in.
pub(super) fn folder() -> Option<PathBuf> {
    DIR.get().cloned()
}

/// Host pipelines created, loaded from the library, and title pipelines
/// started at creation, since the start.
pub(crate) static MADE: AtomicU64 = AtomicU64::new(0);
pub(crate) static LOADED: AtomicU64 = AtomicU64::new(0);
pub(crate) static EARLY: AtomicU64 = AtomicU64::new(0);
/// For the memory lines: the bytes of the library's file, kept in memory
/// while the library lives, and the bytes the last save wrote (a buffer of
/// that size is made, filled and written every time pipelines were added,
/// at most every 20 s).
pub(crate) static BLOB: AtomicU64 = AtomicU64::new(0);
pub(crate) static SAVED: AtomicU64 = AtomicU64::new(0);

/// Whether the library's file is mapped ([`Blob`]) and saved through a
/// mapping. On by default; `VICTORY_LIBRARY_MAP=0` uses buffers, as before.
fn mapped() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_MAP").is_none_or(|v| v != "0"))
}

/// Whether the mapped library file's handle is kept open while it is
/// mapped (see the module's notes: without it a save in the same run turns
/// the mapping's pages into zeros as they leave memory). On by default;
/// `VICTORY_LIBRARY_HANDLE=0` closes it after mapping, as before.
fn holds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_HANDLE").is_none_or(|v| v != "0"))
}

/// A whole file mapped into memory: read-only (the library's file) or
/// writable (the file a save fills). Unmapped when dropped.
struct Mapped {
    at: windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
    /// The file, for a mapping made by [`Mapped::open`] ([`holds`]): open
    /// until after the view is unmapped, so that the file a rename took
    /// the name from keeps its contents for the view.
    _file: Option<std::fs::File>,
}

impl Mapped {
    /// Maps `file` (`len` bytes, not zero) for reading, or for reading and
    /// writing.
    fn map(file: &std::fs::File, len: usize, write: bool) -> Option<Mapped> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, PAGE_READONLY, PAGE_READWRITE,
        };
        if len == 0 {
            return None;
        }
        // SAFETY: a file we hold open; the view keeps the file's pages
        // after the mapping object and the file are closed.
        let at = unsafe {
            let mapping = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                if write { PAGE_READWRITE } else { PAGE_READONLY },
                0,
                0,
                std::ptr::null(),
            );
            if mapping.is_null() {
                return None;
            }
            let at = MapViewOfFile(mapping, if write { FILE_MAP_WRITE } else { FILE_MAP_READ }, 0, 0, 0);
            CloseHandle(mapping);
            at
        };
        (!at.Value.is_null()).then_some(Mapped { at, len, _file: None })
    }

    /// The file at `path`, mapped for reading; `None` if it is not there,
    /// is empty or cannot be mapped.
    fn open(path: &std::path::Path) -> Option<Mapped> {
        Mapped::open_holding(path, holds())
    }

    /// As [`Mapped::open`]; `hold` says whether the file stays open with
    /// the mapping.
    fn open_holding(path: &std::path::Path, hold: bool) -> Option<Mapped> {
        // Opened as the standard library opens a file to read: others may
        // read, write, rename and delete it meanwhile, so a save still
        // renames the new library over this one.
        let file = std::fs::File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let mut mapped = Mapped::map(&file, len, false)?;
        if hold {
            mapped._file = Some(file);
        }
        Some(mapped)
    }

    /// A new file of `len` bytes at `path` (replacing what is there),
    /// mapped for writing.
    fn create(path: &std::path::Path, len: usize) -> Option<Mapped> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .ok()?;
        file.set_len(len as u64).ok()?;
        Mapped::map(&file, len, true)
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the view holds `len` readable bytes until dropped.
        unsafe { std::slice::from_raw_parts(self.at.Value.cast(), self.len) }
    }

    /// Only for a view made by [`Mapped::create`].
    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: a writable view of `len` bytes, ours alone.
        unsafe { std::slice::from_raw_parts_mut(self.at.Value.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: our view.
        unsafe { windows_sys::Win32::System::Memory::UnmapViewOfFile(self.at) };
    }
}

/// The bytes a library is made from: the host reads them for as long as
/// the library lives, so they are kept beside it.
enum Blob {
    /// No file (an empty library).
    None,
    /// The file read into memory (`VICTORY_LIBRARY_MAP=0`, tests, or a file
    /// that could not be mapped).
    Held(Vec<u8>),
    /// The file itself, mapped.
    Mapped(Mapped),
}

impl Blob {
    /// The library file in `dir`: a library a save left beside it
    /// ([`NEXT_FILE`]) takes its place first.
    fn of(dir: &std::path::Path) -> Blob {
        let path = dir.join(library_file());
        let next = dir.join(next_file());
        if next.exists() && std::fs::rename(&next, &path).is_err() {
            tracing::warn!("the host pipeline library saved last could not take the old one's place");
        }
        // The replay's library starts from the plain one (round 12): that
        // holds no pipeline with static samplers (`with_static_samplers`),
        // so none of its pipelines depends on the samplers' places, and the
        // pipelines without are not made again. Read only: saves go to the
        // replay's own file.
        let path = if replay_id().is_some() && !path.exists() && dir.join(LIBRARY_FILE).exists() {
            tracing::info!("the static-sampler replay's library starts from the plain one");
            dir.join(LIBRARY_FILE)
        } else {
            path
        };
        if mapped()
            && let Some(file) = Mapped::open(&path)
        {
            return Blob::Mapped(file);
        }
        match std::fs::read(&path) {
            Ok(bytes) if !bytes.is_empty() => Blob::Held(bytes),
            _ => Blob::None,
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Blob::None => &[],
            Blob::Held(bytes) => bytes,
            Blob::Mapped(file) => file.bytes(),
        }
    }
}

/// The mapped library file's view (address, bytes; 0: not mapped), when a
/// pipeline was last loaded from the library (`crate::host::now_ms`), and
/// whether the view's pages were let go since ([`trim`]).
static VIEW: [std::sync::atomic::AtomicUsize; 2] = [const { std::sync::atomic::AtomicUsize::new(0) }; 2];
static LOADED_AT: AtomicU64 = AtomicU64::new(0);
static TRIMMED: AtomicBool = AtomicBool::new(false);
/// The bytes of the view let go so far, for the memory line.
pub(crate) static TRIMMED_BYTES: AtomicU64 = AtomicU64::new(0);
/// When the view's pages were last let go (`crate::host::now_ms`), and how
/// often and when a save of this run last renamed a new library over the
/// mapped file: for [`removal_note`].
static TRIMMED_AT: AtomicU64 = AtomicU64::new(0);
static REPLACED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The library calls running now: thread, what (load, make, store,
/// serialise), the pipeline, and since when (`crate::host::now_us`).
static CALLS: Mutex<Vec<(u32, &'static str, String, u64)>> = Mutex::new(Vec::new());

thread_local! {
    /// The pipeline this thread is making (its shaders), for [`CALLS`].
    static LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// Whether the pipeline this thread makes has static samplers
    /// ([`with_static_samplers`]).
    static STATIC_SAMPLERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the pipeline this thread makes has static samplers replayed
    /// at the start ([`samplers_stable`]), so goes through the library.
    static REPLAYED_SAMPLERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The way the last [`pipeline`] of this thread went ([`PATH_STATIC`]
    /// and on; 0: none since [`take_path`]).
    static PATH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The ways [`pipeline`] goes (round 11 statistics): made at once, as it has
/// static samplers; loaded from the library; not in the library, made and
/// stored; made with no library at all.
pub(crate) const PATH_STATIC: usize = 1;
pub(crate) const PATH_LOADED: usize = 2;
pub(crate) const PATH_MISSED: usize = 3;
pub(crate) const PATH_NO_LIBRARY: usize = 4;
/// Per way (index the `PATH_` value), since the start: calls, microseconds
/// of the load or create call, the longest, and calls under 5 ms, under 50,
/// under 500, and 500 or more. A create the driver answers from its own
/// cache on disk is a quick create: the spread tells those from compiles.
pub(crate) static PATHS: [[AtomicU64; 7]; 5] = [const { [const { AtomicU64::new(0) }; 7] }; 5];

fn note_path(path: usize, began: std::time::Instant) {
    let us = began.elapsed().as_micros() as u64;
    let n = &PATHS[path];
    n[0].fetch_add(1, Ordering::Relaxed);
    n[1].fetch_add(us, Ordering::Relaxed);
    n[2].fetch_max(us, Ordering::Relaxed);
    n[3 + [5_000, 50_000, 500_000].iter().filter(|&&limit| us >= limit).count()].fetch_add(1, Ordering::Relaxed);
    PATH.set(path);
}

/// The way this thread's last [`pipeline`] went (0 if none since the last
/// call), for the pipeline's kind ([`note_kind`]).
pub(crate) fn take_path() -> usize {
    PATH.replace(0)
}

/// The pipelines this thread makes while the guard lives have static
/// samplers (`samplers`): they are made, never loaded from or stored in the
/// library, unless `VICTORY_LIBRARY_STATIC_SAMPLERS=1`.
///
/// Why: the card's driver (NVIDIA, 4070 SUPER) keeps static samplers in a
/// table of its own and puts their places in that table into the compiled
/// pipeline. A pipeline loaded from the library in another process keeps the
/// places of the process that stored it; where that process made other
/// static samplers first, they are other samplers. Measured
/// (`examples/lut3d_probe.rs`): a pipeline whose root signature has a point,
/// a linear and a trilinear sampler, stored, then loaded in a process that
/// made ten other static samplers before its own, sampled a 3D table
/// through the linear one unfiltered (every result a table entry); made in
/// that process instead, filtered. In the title, PS_CompositeNMB loaded so
/// read its colour-grading tables unfiltered: posterized light in steps of
/// 0.44 stops with green and magenta fringes (2026-11-26 runs; made in the
/// run, the image was smooth). Every loaded pipeline with static samplers
/// may read through another one's: other filters, address modes, levels
/// and comparisons.
/// shortcut: they are compiled every run (the driver's own cache on disk
/// makes that quick); a fixed order of static samplers made before any
/// pipeline would let the library keep them again.
pub(crate) fn with_static_samplers(samplers: bool) -> StaticSamplers {
    StaticSamplers(STATIC_SAMPLERS.replace(samplers && !static_samplers_kept()))
}

/// The pipeline this thread makes next has static samplers replayed at the
/// start (round 12, [`samplers_stable`]): it goes through the library, and
/// its loads and stores are counted in [`REPLAY_COUNTS`]. Until the guard
/// goes.
pub(crate) fn with_replayed_samplers(replayed: bool) -> ReplayedSamplers {
    ReplayedSamplers(REPLAYED_SAMPLERS.replace(replayed))
}

pub(crate) struct ReplayedSamplers(bool);

impl Drop for ReplayedSamplers {
    fn drop(&mut self) {
        REPLAYED_SAMPLERS.set(self.0);
    }
}

/// While it lives, the pipelines this thread makes skip the library if they
/// have static samplers ([`with_static_samplers`]); the setting before it
/// comes back when it is dropped.
pub(crate) struct StaticSamplers(bool);

impl Drop for StaticSamplers {
    fn drop(&mut self) {
        STATIC_SAMPLERS.set(self.0);
    }
}

/// `VICTORY_LIBRARY_STATIC_SAMPLERS=1`: pipelines with static samplers are
/// loaded from and stored in the library too, as before.
fn static_samplers_kept() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("VICTORY_LIBRARY_STATIC_SAMPLERS").is_some_and(|v| v == "1")
    })
}

/// Names the pipeline this thread makes next.
pub(crate) fn label(text: String) {
    LABEL.with(|l| *l.borrow_mut() = text);
}

/// A library call of this thread, listed in [`CALLS`] until dropped.
struct Call(u32, u64);

fn call(what: &'static str, name: &str) -> Call {
    let (thread, since) = (crate::host::thread_id(), crate::host::now_us());
    let label = LABEL.with(|l| l.borrow().clone());
    CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((thread, what, format!("{name} {label}"), since));
    Call(thread, since)
}

impl Drop for Call {
    fn drop(&mut self) {
        CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|c| (c.0, c.3) != (self.0, self.1));
    }
}

/// For the report when the host device is removed: the library calls
/// running at that moment, whether this run replaced the mapped file and
/// let its pages go, and how many pages of the mapping read as zeros now.
/// A library holds no page of zeros (the 259 MB one of run 83 has no run of
/// 2,048 zero bytes): each such page is one whose contents were lost (see
/// the module's notes), and a pipeline stored there is what the driver was
/// handed.
pub(crate) fn removal_note() -> String {
    use std::fmt::Write;
    let now = crate::host::now_us();
    let mut text = String::from("pipeline library: ");
    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        if calls.is_empty() {
            text.push_str("no call running");
        }
        for (i, (thread, what, name, since)) in calls.iter().enumerate() {
            let _ = write!(
                text,
                "{}{what} of {name} running for {:.1} ms on thread {thread}",
                if i == 0 { "" } else { ", " },
                now.saturating_sub(*since) as f64 / 1000.0
            );
        }
    }
    let (at, len) = (VIEW[0].load(Ordering::Relaxed), VIEW[1].load(Ordering::Relaxed));
    if at == 0 {
        text.push_str("; its file is not mapped");
        return text;
    }
    let ago = |ms: u64| crate::host::now_ms().saturating_sub(ms) as f64 / 1000.0;
    let _ = write!(
        text,
        "; its file is mapped ({len} bytes), the handle {}",
        if holds() { "kept open" } else { "closed (VICTORY_LIBRARY_HANDLE=0)" }
    );
    match REPLACED[0].load(Ordering::Relaxed) {
        0 => text.push_str("; this run has not replaced the file"),
        n => {
            let _ = write!(
                text,
                "; this run replaced the file under the mapping {n} times, last {:.1} s ago",
                ago(REPLACED[1].load(Ordering::Relaxed))
            );
        }
    }
    if TRIMMED_BYTES.load(Ordering::Relaxed) > 0 {
        let _ = write!(text, "; its pages were last let go {:.1} s ago", ago(TRIMMED_AT.load(Ordering::Relaxed)));
    }
    // Within two seconds: pages not in memory come from the disk.
    let started = std::time::Instant::now();
    // SAFETY: the view lives as long as the library, which is never dropped.
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, len) };
    let (mut zero, mut looked, mut first) = (0u64, 0u64, None);
    for (n, page) in bytes.chunks(4096).enumerate() {
        if n % 4096 == 0 && started.elapsed() > std::time::Duration::from_secs(2) {
            break;
        }
        looked += 1;
        if page.iter().all(|&b| b == 0) {
            zero += 1;
            if first.is_none() {
                first = Some(n);
            }
        }
    }
    let _ = write!(text, "; {zero} of the {looked} pages looked at read as zeros now");
    if let Some(first) = first {
        let _ = write!(text, " (the first is page {first}): the library's contents were lost there");
    }
    text
}

/// Lets the mapped library file's pages go from the process's memory once
/// no pipeline has been loaded for ten seconds. The host reads nearly the
/// whole file while the early pipelines load (run 65: all 1,490 MB of it
/// were in the process's memory a minute in, and 1,300 MB still at the
/// end, on a PC with 2 GB free); after that it reads the file again only
/// when a new pipeline loads. Pages let go stay in Windows' file cache
/// while nothing else wants the memory, and come back on the next read.
/// Called once a second by the sweep; does its work on a thread of its own
/// (hundreds of thousands of pages), once after each burst of loads.
/// `VICTORY_LIBRARY_TRIM=0`: the pages stay until Windows takes them.
pub(crate) fn trim() {
    static ON: OnceLock<bool> = OnceLock::new();
    let (at, len) = (VIEW[0].load(Ordering::Relaxed), VIEW[1].load(Ordering::Relaxed));
    if at == 0
        || TRIMMED.load(Ordering::Relaxed)
        || !*ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_TRIM").is_none_or(|v| v != "0"))
    {
        return;
    }
    let quiet_ms = crate::host::ram_idle_ms(crate::host::available_physical_ram());
    if crate::host::now_ms() < LOADED_AT.load(Ordering::Relaxed) + quiet_ms
        || TRIMMED.swap(true, Ordering::Relaxed)
    {
        return;
    }
    let work = move || {
        // SAFETY: the view lives as long as the library, which is never
        // dropped. Unlocking pages that are not locked fails, as expected,
        // and takes them out of the working set: the documented way to let
        // pages of a mapped file go.
        unsafe { windows_sys::Win32::System::Memory::VirtualUnlock(at as *const _, len) };
        TRIMMED_BYTES.fetch_add(len as u64, Ordering::Relaxed);
        TRIMMED_AT.store(crate::host::now_ms(), Ordering::Relaxed);
        crate::host::trail(|| format!("pipeline library: the mapped file's pages let go from memory ({len} bytes)"));
    };
    if std::thread::Builder::new().name("victory-library-trim".into()).spawn(work).is_err() {
        TRIMMED.store(false, Ordering::Relaxed);
    }
}

struct Library {
    library: ID3D12PipelineLibrary1,
    /// The blob the library was made from: it must outlive the library.
    _blob: Blob,
    /// Pipelines stored since the last save.
    added: AtomicU64,
    /// Stores share it and a save takes it alone: the size the library
    /// asks for must still be its size when it is written out.
    saving: RwLock<()>,
}

// SAFETY: D3D12 objects are free-threaded, and the library synchronises
// its own calls (see the module's notes); what it does not, two loads of
// one name, is serialised by `same_name`.
unsafe impl Send for Library {}
// SAFETY: as above; the other fields are an atomic and a lock.
unsafe impl Sync for Library {}

/// Held by a load of the pipeline named `name`: loads of the same name
/// wait for each other (the host's one exception to the library's thread
/// safety: such a load may change that pipeline's entry). Names share 64
/// locks, so two different names seldom wait.
fn same_name(name: &str) -> MutexGuard<'static, ()> {
    static LOADING: [Mutex<()>; 64] = [const { Mutex::new(()) }; 64];
    let at = name.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b)));
    LOADING[at % LOADING.len()].lock().unwrap_or_else(|e| e.into_inner())
}

/// With `VICTORY_LIBRARY_LOCK=1`: held by every library call, as before.
fn one_call() -> Option<MutexGuard<'static, ()>> {
    static ON: OnceLock<bool> = OnceLock::new();
    static CALLING: Mutex<()> = Mutex::new(());
    ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_LOCK").is_some_and(|v| v == "1"))
        .then(|| CALLING.lock().unwrap_or_else(|e| e.into_inner()))
}

const LIBRARY_FILE: &str = "host-pipelines.bin";
/// A saved library that could not replace [`LIBRARY_FILE`] while this run
/// had it mapped (a system that refuses to replace a mapped file): the next
/// start renames it over the library first ([`Blob::of`]).
const NEXT_FILE: &str = "host-pipelines.next";

/// The library's file: [`LIBRARY_FILE`], or with the static samplers'
/// replay ([`sampler_replay_on`]) a library of its own, named after the
/// replay's order ([`REPLAY_FILE`]'s id): a library of one order is never
/// read with another.
fn library_file() -> String {
    match replay_id() {
        Some(id) => format!("host-pipelines-replay-{id}.bin"),
        None => LIBRARY_FILE.to_owned(),
    }
}

fn next_file() -> String {
    match replay_id() {
        Some(id) => format!("host-pipelines-replay-{id}.next"),
        None => NEXT_FILE.to_owned(),
    }
}

/// Round 12 experiment, `VICTORY_STATIC_SAMPLER_REPLAY=1` (off by default):
/// pipelines with static samplers kept in the library after all.
///
/// Why they were not: the card's driver keeps static samplers in a table of
/// its own, and a pipeline keeps the places its samplers had in the process
/// that made it; one loaded from the library in a process that made other
/// static samplers first samples the wrong ones (the colour-grading tables
/// went to nearest entries: banding). Measured with `lut3d_probe`
/// (`SM66=1 SHIFT=10 LIB66_LOAD`, RTX 5090, 2026-11-29: nearest). With the
/// composite's samplers made first of all in both processes (`REPLAY66=1`),
/// every load sampled right, also with 10 or 37 other samplers made after
/// them and with the same samplers made again in another order (cases F, G,
/// I, J: linear): the driver gives a sampler made again the place it had.
///
/// So here: every set of static samplers a root signature had (and whether
/// it was a compute one) is written down in the order first seen
/// ([`REPLAY_FILE`]), and at the device's start, before any pipeline, one
/// root signature with each set is made in that order and kept for the
/// run ([`replay_lines`], `super::host::replay_static_samplers`). A
/// pipeline whose set was replayed so at the start of this run goes through
/// the library ([`samplers_stable`]); one with a set first seen in this run
/// is made as before, and goes through the library from the next run on.
/// Sets are only added at the end: the places of those replayed before stay.
pub(crate) fn sampler_replay_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_STATIC_SAMPLER_REPLAY").is_ok_and(|v| v.trim() == "1"))
}

const REPLAY_FILE: &str = "static-sampler-order.txt";
/// At most this many static samplers (the sets' lengths added up) are
/// replayed: the card's table holds 2,032 distinct ones, and the 2,032nd
/// removes the device (`lut3d_probe`, `MANY_ROOTS`).
const REPLAY_MOST: usize = 1500;

struct Replay {
    /// Names this order: a new one for a new file.
    id: String,
    /// Every set seen, in the order first seen (written to [`REPLAY_FILE`]).
    order: Vec<String>,
    listed: HashSet<String>,
    /// The sets replayed at this run's start.
    replayed: HashSet<String>,
    changed: bool,
}

static REPLAY: Mutex<Option<Replay>> = Mutex::new(None);

fn replay() -> MutexGuard<'static, Option<Replay>> {
    let mut replay = REPLAY.lock().unwrap_or_else(|e| e.into_inner());
    if replay.is_none() && sampler_replay_on() {
        let text = DIR.get().and_then(|d| std::fs::read_to_string(d.join(REPLAY_FILE)).ok()).unwrap_or_default();
        let mut lines = text.lines();
        let id = lines.next().and_then(|l| l.strip_prefix("id ")).map(str::trim).filter(|id| !id.is_empty());
        let (id, order, changed) = match id {
            Some(id) => (id.to_owned(), lines.filter(|l| !l.is_empty()).map(str::to_owned).collect::<Vec<_>>(), false),
            // A new order: a new library too (`library_file`).
            None => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                (format!("{:x}{:04x}", now.as_secs(), std::process::id() & 0xffff), Vec::new(), true)
            }
        };
        let listed = order.iter().cloned().collect();
        *replay = Some(Replay { id, order, listed, replayed: HashSet::new(), changed });
    }
    replay
}

fn replay_id() -> Option<String> {
    replay().as_ref().map(|r| r.id.clone())
}

/// The sets to make at the device's start, in order, as written by
/// [`sampler_set`] (empty with the replay off).
pub(crate) fn replay_lines() -> Vec<String> {
    let replay = replay();
    let Some(r) = replay.as_ref() else { return Vec::new() };
    // The driver keeps one entry per distinct sampler state (the probe:
    // a set made again adds none), so the cap counts states, not the
    // register, space and visibility each set binds them to.
    let take = sets_within(&r.order, REPLAY_MOST);
    r.order[..take].to_vec()
}

/// How many of `order`'s first sets hold at most `most` distinct sampler
/// states between them.
fn sets_within(order: &[String], most: usize) -> usize {
    let mut states = HashSet::new();
    order
        .iter()
        .take_while(|line| {
            for sampler in line.split(';').skip(1) {
                let fields: Vec<&str> = sampler.split(',').collect();
                states.insert(fields[..fields.len().saturating_sub(3)].join(","));
            }
            states.len() <= most
        })
        .count()
}

/// The sets made at the start (those of [`replay_lines`] whose root
/// signature was made).
pub(crate) fn replayed(lines: impl IntoIterator<Item = String>) {
    if let Some(r) = replay().as_mut() {
        r.replayed.extend(lines);
    }
}

/// A set of static samplers as [`REPLAY_FILE`] keeps it: `c` or `g` (a
/// compute root signature or not), then each sampler's fields.
pub(crate) fn sampler_set(compute: bool, samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> String {
    let mut line = String::from(if compute { "c" } else { "g" });
    for s in samplers {
        line.push_str(&format!(
            ";{},{},{},{},{:x},{},{},{},{:x},{:x},{},{},{}",
            s.Filter.0,
            s.AddressU.0,
            s.AddressV.0,
            s.AddressW.0,
            s.MipLODBias.to_bits(),
            s.MaxAnisotropy,
            s.ComparisonFunc.0,
            s.BorderColor.0,
            s.MinLOD.to_bits(),
            s.MaxLOD.to_bits(),
            s.ShaderRegister,
            s.RegisterSpace,
            s.ShaderVisibility.0
        ));
    }
    line
}

/// [`sampler_set`] read back.
pub(crate) fn sampler_set_of(line: &str) -> Option<(bool, Vec<D3D12_STATIC_SAMPLER_DESC>)> {
    let mut parts = line.split(';');
    let compute = match parts.next()? {
        "c" => true,
        "g" => false,
        _ => return None,
    };
    let mut samplers = Vec::new();
    for part in parts {
        let f: Vec<&str> = part.split(',').collect();
        if f.len() != 13 {
            return None;
        }
        let int = |i: usize| f[i].parse::<i32>().ok();
        let uint = |i: usize| f[i].parse::<u32>().ok();
        let bits = |i: usize| u32::from_str_radix(f[i], 16).ok().map(f32::from_bits);
        samplers.push(D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER(int(0)?),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(int(1)?),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(int(2)?),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(int(3)?),
            MipLODBias: bits(4)?,
            MaxAnisotropy: uint(5)?,
            ComparisonFunc: D3D12_COMPARISON_FUNC(int(6)?),
            BorderColor: D3D12_STATIC_BORDER_COLOR(int(7)?),
            MinLOD: bits(8)?,
            MaxLOD: bits(9)?,
            ShaderRegister: uint(10)?,
            RegisterSpace: uint(11)?,
            ShaderVisibility: D3D12_SHADER_VISIBILITY(int(12)?),
        });
    }
    Some((compute, samplers))
}

/// Whether a root signature with these static samplers may go through the
/// library: its set was replayed at this run's start. A set not written
/// down yet is (for the next run's replay). Always false with the replay off.
pub(crate) fn samplers_stable(compute: bool, samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> bool {
    if samplers.is_empty() || !sampler_replay_on() {
        return false;
    }
    let line = sampler_set(compute, samplers);
    let mut replay = replay();
    let Some(r) = replay.as_mut() else { return false };
    if r.replayed.contains(&line) {
        REPLAY_COUNTS[0].fetch_add(1, Ordering::Relaxed);
        return true;
    }
    REPLAY_COUNTS[1].fetch_add(1, Ordering::Relaxed);
    if r.listed.insert(line.clone()) {
        r.order.push(line);
        r.changed = true;
        USED_CHANGED.store(true, Ordering::Relaxed);
    }
    false
}

/// Of [`samplers_stable`] since the start: root signatures whose set was
/// replayed (library), and not (made at once as before); then pipelines of
/// replayed sets loaded from the library, and made and stored.
pub(crate) static REPLAY_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The order's lines to write, if they changed.
fn replay_to_write() -> Option<String> {
    let mut replay = replay();
    let r = replay.as_mut()?;
    if !r.changed {
        return None;
    }
    r.changed = false;
    Some(format!("id {}\n{}", r.id, r.order.join("\n")))
}
const EARLY_FILE: &str = "early-pipelines.txt";
/// Title pipelines listed for an early start, at most.
const EARLY_MAX: usize = 100_000;

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let device = crate::host::host()?.device.cast::<ID3D12Device1>().ok()?;
            let blob = DIR.get().map_or(Blob::None, |d| Blob::of(d));
            let library = open(&device, blob);
            if library.is_none() {
                tracing::warn!("no host pipeline library: pipelines are not kept");
            }
            library
        })
        .as_ref()
}

/// The library in `blob`, or an empty one if the host rejects the blob (an
/// adapter or driver change, damage).
fn open(device: &ID3D12Device1, blob: Blob) -> Option<Library> {
    let make = |bytes: &[u8]| -> windows::core::Result<ID3D12PipelineLibrary1> {
        // SAFETY: the bytes outlive the library (kept beside it).
        unsafe {
            device.CreatePipelineLibrary::<ID3D12PipelineLibrary>(bytes)?.cast()
        }
    };
    if !blob.bytes().is_empty() {
        match make(blob.bytes()) {
            Ok(library) => {
                let bytes = blob.bytes().len();
                BLOB.store(bytes as u64, Ordering::Relaxed);
                tracing::info!(bytes, mapped = matches!(blob, Blob::Mapped(_)), "host pipeline library loaded");
                if let Blob::Mapped(file) = &blob {
                    VIEW[1].store(file.len, Ordering::Relaxed);
                    VIEW[0].store(file.at.Value as usize, Ordering::Relaxed);
                    LOADED_AT.store(crate::host::now_ms(), Ordering::Relaxed);
                }
                return Some(Library {
                    library,
                    _blob: blob,
                    added: AtomicU64::new(0),
                    saving: RwLock::new(()),
                });
            }
            Err(e) => tracing::info!(error = %e, "host pipeline library rejected; starting an empty one"),
        }
    } else {
        tracing::info!("no host pipeline library yet; starting an empty one");
    }
    // The rejected bytes are let go (a mapped file is unmapped) before the
    // empty library is made: nothing reads them any more.
    drop(blob);
    let library = make(&[]).ok()?;
    Some(Library {
        library,
        _blob: Blob::None,
        added: AtomicU64::new(0),
        saving: RwLock::new(()),
    })
}

/// A pipeline's name in the library: the hash of what its host
/// description holds.
pub(crate) fn name(kind: &str, root: &[u8], code: &[&[u8]], state: &str) -> String {
    let mut h = blake3::Hasher::new();
    for part in [kind.as_bytes(), root].into_iter().chain(code.iter().copied()).chain([state.as_bytes()]) {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_hex()[..32].to_owned()
}

/// The pipeline named `name`: loaded from the library by `load` if it is
/// there with the same description, else made by `create` and stored.
pub(crate) fn pipeline(
    name: &str,
    load: impl FnOnce(&ID3D12PipelineLibrary1, PCWSTR) -> windows::core::Result<ID3D12PipelineState>,
    create: impl FnOnce() -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    let wide = HSTRING::from(name);
    let Some(library) = library().filter(|_| !STATIC_SAMPLERS.get()) else {
        MADE.fetch_add(1, Ordering::Relaxed);
        let began = std::time::Instant::now();
        let made = create();
        note_path(if STATIC_SAMPLERS.get() { PATH_STATIC } else { PATH_NO_LIBRARY }, began);
        return made;
    };
    let began = std::time::Instant::now();
    let loaded = {
        let _all = one_call();
        let _one = same_name(name);
        let _call = call("load", name);
        load(&library.library, PCWSTR(wide.as_ptr()))
    };
    // The load read the library's file (see `trim`).
    LOADED_AT.store(crate::host::now_ms(), Ordering::Relaxed);
    TRIMMED.store(false, Ordering::Relaxed);
    let refused = match loaded {
        Ok(pso) => {
            LOADED.fetch_add(1, Ordering::Relaxed);
            note_path(PATH_LOADED, began);
            if REPLAYED_SAMPLERS.get() {
                REPLAY_COUNTS[2].fetch_add(1, Ordering::Relaxed);
            }
            crate::host::trail(|| {
                let label = LABEL.with(|l| l.borrow().clone());
                format!("pipeline library: loaded {label} in {:.1} ms", began.elapsed().as_secs_f64() * 1e3)
            });
            return Ok(pso);
        }
        Err(e) => e,
    };
    // Compiled outside any lock: compiles take up to seconds.
    let pso = {
        let _call = call("make", name);
        let creating = std::time::Instant::now();
        let made = create();
        note_path(PATH_MISSED, creating);
        if REPLAYED_SAMPLERS.get() {
            REPLAY_COUNTS[3].fetch_add(1, Ordering::Relaxed);
        }
        made?
    };
    MADE.fetch_add(1, Ordering::Relaxed);
    crate::host::trail(|| {
        let label = LABEL.with(|l| l.borrow().clone());
        format!(
            "pipeline library: made {label} in {:.1} ms (the library did not load it: {refused})",
            began.elapsed().as_secs_f64() * 1e3
        )
    });
    let _all = one_call();
    let _stores = library.saving.read().unwrap_or_else(|e| e.into_inner());
    let _call = call("store", name);
    // SAFETY: a live pipeline; a name already stored (a description that
    // differs) is refused, which leaves the library as it was.
    if unsafe { library.library.StorePipeline(PCWSTR(wide.as_ptr()), &pso) }.is_ok() {
        library.added.fetch_add(1, Ordering::Relaxed);
    }
    Ok(pso)
}

/// Writes the library and the early list if pipelines were added since the
/// last save and `SAVE_EVERY` has passed (or `now`).
pub(crate) fn save(now: bool) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(20);
    let (Some(dir), Some(library)) = (DIR.get(), library()) else { return };
    // Serialize the entire publication, including renaming the staged blob
    // and its lists. Workers never wait for an in-progress save. A final
    // shutdown save waits so an older snapshot cannot replace its files.
    let mut last = if now {
        LAST.lock().unwrap_or_else(|e| e.into_inner())
    } else {
        match LAST.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::WouldBlock) => return,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        }
    };
    if !now && last.is_some_and(|t| t.elapsed() < SAVE_EVERY) {
        return;
    }
    *last = Some(std::time::Instant::now());
    if let Err(e) = std::fs::create_dir_all(dir) {
        tracing::warn!(error = %e, "host pipeline library not saved");
        return;
    }
    let tmp = dir.join(library_file()).with_extension("tmp");
    // The bytes of the library written to `tmp`; 0 when no pipeline was
    // added: the library on disk is then what it was, and only the early
    // list is written (a title pipeline first drawn with wrote all 1,352 MB
    // of the library again: run 60's second save).
    let bytes = {
        let _all = one_call();
        // No store between asking the size and writing; loads go on.
        let _alone = library.saving.write().unwrap_or_else(|e| e.into_inner());
        let added = library.added.load(Ordering::Relaxed);
        if !USED_CHANGED.swap(false, Ordering::Relaxed) && added == 0 {
            return;
        }
        if added == 0 {
            0
        } else {
            // SAFETY: a plain query.
            let size = unsafe { library.library.GetSerializedSize() };
            let _call = call("serialise", "the whole library");
            if let Err(e) = serialise(&library.library, &tmp, size) {
                tracing::warn!(error = %e, "host pipeline library not serialised");
                let _ = std::fs::remove_file(&tmp);
                return;
            }
            library.added.store(0, Ordering::Relaxed);
            SAVED.store(size as u64, Ordering::Relaxed);
            size
        }
    };
    // Through `used`: a process that asked for none yet (`victory shaders`)
    // must not write the earlier runs' list over with nothing. In the order
    // frames first asked for them (`super::order`): the prewarming reads it
    // in that order, the rest as a set.
    let used: Vec<String> = {
        let set = used();
        let first = lock(&*FIRST_USE);
        let before = lock(&BEFORE);
        match set.as_ref() {
            Some(set) => super::order::first_use_order(&first.1, &before, set),
            None => Vec::new(),
        }
    };
    let library_written = if bytes > 0 { replace_library(dir, &tmp) } else { Ok(()) };
    if bytes > 0 && library_written.is_err() {
        // A failed rename must retry the blob as well as the text indexes.
        library.added.fetch_add(1, Ordering::Relaxed);
    }
    if bytes > 0 && library_written.is_ok() {
        // In place unless the system refused and the new one waits beside it.
        let in_place = !dir.join(next_file()).exists();
        if in_place && VIEW[0].load(Ordering::Relaxed) != 0 {
            REPLACED[1].store(crate::host::now_ms(), Ordering::Relaxed);
            REPLACED[0].fetch_add(1, Ordering::Relaxed);
        }
        crate::host::trail(|| {
            format!(
                "pipeline library: saved {bytes} bytes, {}",
                if in_place { "renamed over the library's file" } else { "left beside the library's file for the next start" }
            )
        });
    }
    let slow: Vec<String> = slow_ones().iter().flatten().map(|(key, ms)| format!("{key} {ms}")).collect();
    let written = library_written
        .and_then(|()| write_atomically(&dir.join(SLOW_FILE), slow.join("\n").as_bytes()))
        .and_then(|()| write_atomically(&dir.join(EARLY_FILE), used.join("\n").as_bytes()))
        .and_then(|()| match replay_to_write() {
            Some(text) => write_atomically(&dir.join(REPLAY_FILE), text.as_bytes()).inspect_err(|_| {
                if let Some(r) = replay().as_mut() {
                    r.changed = true;
                }
            }),
            None => Ok(()),
        })
        .and_then(|()| {
            if !KINDS_CHANGED.swap(false, Ordering::Relaxed) {
                return Ok(());
            }
            let mut lines: Vec<String> =
                kinds().iter().flatten().map(|(key, s)| format!("{key} {}", u8::from(*s))).collect();
            lines.sort();
            write_atomically(&dir.join(KINDS_FILE), lines.join("\n").as_bytes()).inspect_err(|_| {
                KINDS_CHANGED.store(true, Ordering::Relaxed);
            })
        });
    match written {
        Ok(()) => tracing::info!(
            bytes,
            early = used.len(),
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            started_early = EARLY.load(Ordering::Relaxed),
            prewarmed = super::prewarm::counts()[0],
            adopted = super::prewarm::counts()[1],
            "host pipeline library saved"
        ),
        Err(e) => {
            USED_CHANGED.store(true, Ordering::Relaxed);
            tracing::warn!(error = %e, "host pipeline library not saved");
        }
    }
}

/// Writes the library's `size` serialised bytes to the file `tmp`: through
/// a mapping of that file, so that the bytes are the file's pages and not
/// 1.3 GB more of the process's own memory for the seconds a save takes;
/// through a buffer where the file cannot be mapped (and with
/// `VICTORY_LIBRARY_MAP=0`).
fn serialise(library: &ID3D12PipelineLibrary1, tmp: &std::path::Path, size: usize) -> std::io::Result<()> {
    let failed = |e: windows::core::Error| std::io::Error::other(e.to_string());
    if mapped()
        && let Some(mut file) = Mapped::create(tmp, size)
    {
        // SAFETY: a buffer of the size the library asks for.
        return unsafe { library.Serialize(file.bytes_mut()) }.map_err(failed);
    }
    let mut bytes = vec![0u8; size];
    // SAFETY: a buffer of the size the library asks for.
    unsafe { library.Serialize(&mut bytes) }.map_err(failed)?;
    std::fs::write(tmp, &bytes)
}

/// Renames the written library `tmp` over the library's file in `dir`. This
/// run may have that file mapped: Windows 11 replaces a mapped file, and
/// the mapping goes on reading the old one for as long as a handle on it
/// is open ([`holds`]; with none, only the pages in memory at that moment
/// stay: the rest read as zeros). Where a system refuses, the new library
/// is left beside it as [`NEXT_FILE`] for the next start.
fn replace_library(dir: &std::path::Path, tmp: &std::path::Path) -> std::io::Result<()> {
    std::fs::rename(tmp, dir.join(library_file())).or_else(|_| std::fs::rename(tmp, dir.join(next_file())))
}

/// Writes `bytes` to a temporary file beside `path`, then renames it over
/// `path`: a reader never sees a part. Serialised so concurrent worker and
/// shutdown saves do not race on the same staging file or target rename.
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::AtomicU64;
    static WRITING: Mutex<()> = Mutex::new(());
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp-{}-{n}", std::process::id()));
    let tmp = path.with_file_name(name);
    let res = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// How long each title pipeline that took long to make took, in ms (beside
/// the early list; a key may be there more than once).
const SLOW_FILE: &str = "slow-pipelines.txt";
/// A pipeline that takes this long is one ([`slow`]).
pub(crate) const SLOW_MS: u64 = 1000;
static SLOW: Mutex<Option<std::collections::HashMap<String, u64>>> = Mutex::new(None);

fn slow_ones() -> std::sync::MutexGuard<'static, Option<std::collections::HashMap<String, u64>>> {
    let mut slow = SLOW.lock().unwrap_or_else(|e| e.into_inner());
    if slow.is_none() {
        let listed = DIR.get().and_then(|d| std::fs::read_to_string(d.join(SLOW_FILE)).ok()).unwrap_or_default();
        *slow = Some(
            listed
                .lines()
                .filter_map(|l| l.split_once(' '))
                .filter_map(|(key, ms)| Some((key.to_owned(), ms.parse().ok()?)))
                .collect(),
        );
    }
    slow
}

/// Title pipelines whose host pipeline has static samplers (`true`) or has
/// none (`false`), as made in this run or an earlier one (round 11
/// statistics: of what is still being made, how much is of each kind, before
/// it is made). Kept in [`KINDS_FILE`], one `key 1` or `key 0` a line.
static KINDS: Mutex<Option<std::collections::HashMap<String, bool>>> = Mutex::new(None);
static KINDS_CHANGED: AtomicBool = AtomicBool::new(false);
const KINDS_FILE: &str = "sampler-kinds.txt";

fn kinds() -> std::sync::MutexGuard<'static, Option<std::collections::HashMap<String, bool>>> {
    let mut kinds = KINDS.lock().unwrap_or_else(|e| e.into_inner());
    if kinds.is_none() {
        let listed = DIR.get().and_then(|d| std::fs::read_to_string(d.join(KINDS_FILE)).ok()).unwrap_or_default();
        *kinds = Some(
            listed
                .lines()
                .filter_map(|l| l.split_once(' '))
                .map(|(key, kind)| (key.to_owned(), kind.trim() == "1"))
                .collect(),
        );
    }
    kinds
}

/// Whether the title pipeline with `key` has static samplers, if it was made
/// in this run or an earlier one.
pub(crate) fn kind(key: &str) -> Option<bool> {
    kinds().as_ref().and_then(|k| k.get(key).copied())
}

/// The title pipeline with `key` was made: with static samplers or not.
pub(crate) fn note_kind(key: &str, static_samplers: bool) {
    let mut kinds = kinds();
    if kinds.get_or_insert_default().insert(key.to_owned(), static_samplers) != Some(static_samplers) {
        KINDS_CHANGED.store(true, Ordering::Relaxed);
        USED_CHANGED.store(true, Ordering::Relaxed);
    }
}

/// Whether making the title pipeline with `key` took [`SLOW_MS`] in this or
/// an earlier run.
pub(crate) fn slow(key: &str) -> bool {
    slow_ones().as_ref().is_some_and(|s| s.contains_key(key))
}

/// The title pipeline with `key` took `ms` to make.
pub(crate) fn note_time(key: &str, ms: u64) {
    if ms < SLOW_MS {
        return;
    }
    let mut slow = slow_ones();
    let known = slow.get_or_insert_default().entry(key.to_owned()).or_insert(0);
    if ms > *known {
        *known = ms;
        // With the next save of the early list.
        USED_CHANGED.store(true, Ordering::Relaxed);
    }
}

/// Title pipeline keys requested by draws or dispatches (this run and the last).
static USED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static USED_CHANGED: AtomicBool = AtomicBool::new(false);

fn used() -> std::sync::MutexGuard<'static, Option<HashSet<String>>> {
    let mut used = USED.lock().unwrap_or_else(|e| e.into_inner());
    if used.is_none() {
        let listed = DIR
            .get()
            .and_then(|d| std::fs::read_to_string(d.join(EARLY_FILE)).ok())
            .unwrap_or_default();
        let order: Vec<String> = listed.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect();
        let set: HashSet<String> = order.iter().cloned().collect();
        tracing::info!(pipelines = set.len(), "title pipelines to start early");
        *lock(&BEFORE) = order;
        *used = Some(set);
    }
    used
}

/// Whether the title pipeline with `key` was requested in this or an earlier run.
///
/// `VICTORY_EARLY_ALL=1`: every title pipeline is started at creation,
/// requested before or not, so that the driver's own cache holds it for
/// later runs.
pub(crate) fn wanted_early(key: &str) -> bool {
    static ALL: OnceLock<bool> = OnceLock::new();
    if *ALL.get_or_init(|| std::env::var_os("VICTORY_EARLY_ALL").is_some_and(|v| v == "1")) {
        return true;
    }
    used().as_ref().is_some_and(|s| s.contains(key))
}

/// A draw or dispatch requested the title pipeline with `key`.
pub(crate) fn note_used(key: &str) {
    let mut used = used();
    let set = used.get_or_insert_with(HashSet::new);
    if set.len() < EARLY_MAX && set.insert(key.to_owned()) {
        USED_CHANGED.store(true, Ordering::Relaxed);
    }
    if set.contains(key) {
        let mut first = lock(&*FIRST_USE);
        if first.0.insert(key.to_owned()) {
            first.1.push(key.to_owned());
            // The order changed: written with the next save.
            USED_CHANGED.store(true, Ordering::Relaxed);
        }
    }
}

/// The title pipeline keys of [`used`] this run asked for, and in what
/// order (first uses, oldest first).
static FIRST_USE: std::sync::LazyLock<Mutex<(HashSet<String>, Vec<String>)>> = std::sync::LazyLock::new(Default::default);
/// The early list as the file had it, in its order.
static BEFORE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `key` is on the early list itself (requested in this or an
/// earlier run), whatever `VICTORY_EARLY_ALL` says.
pub(crate) fn listed_early(key: &str) -> bool {
    used().as_ref().is_some_and(|s| s.contains(key))
}

/// The early list in its order ([`super::order`]): the first uses of this run
/// so far, then the rest as an earlier run left them. For the prewarming,
/// which reads it before the title has drawn anything.
pub(crate) fn early_in_order() -> Vec<String> {
    let set = used();
    let first = lock(&*FIRST_USE);
    let before = lock(&BEFORE);
    set.as_ref().map_or_else(Vec::new, |set| super::order::first_use_order(&first.1, &before, set))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_change_with_what_goes_into_the_pipeline() {
        let a = name("graphics", b"root", &[b"vs", b"ps"], "state");
        assert_eq!(a, name("graphics", b"root", &[b"vs", b"ps"], "state"));
        assert_ne!(a, name("graphics", b"root", &[b"vs", b"ps2"], "state"));
        assert_ne!(a, name("graphics", b"root", &[b"vs", b"ps"], "state2"));
        assert_ne!(a, name("graphics", b"root2", &[b"vs", b"ps"], "state"));
        assert_ne!(a, name("mesh", b"root", &[b"vs", b"ps"], "state"));
        // Parts do not run into each other.
        assert_ne!(a, name("graphics", b"root", &[b"vsp", b"s"], "state"));
    }

    /// A set of static samplers reads back as it was written (round 12: the
    /// replay's order file), and a line of another form does not read.
    #[test]
    fn static_sampler_sets_read_back() {
        let sampler = |register: u32, filter: D3D12_FILTER, bias: f32| D3D12_STATIC_SAMPLER_DESC {
            Filter: filter,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_MIRROR,
            MipLODBias: bias,
            MaxAnisotropy: 16,
            ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
            BorderColor: D3D12_STATIC_BORDER_COLOR_OPAQUE_WHITE,
            MinLOD: 0.25,
            MaxLOD: 12.0,
            ShaderRegister: register,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        };
        let set = [sampler(0, D3D12_FILTER_MIN_MAG_MIP_LINEAR, -0.5), sampler(1, D3D12_FILTER_ANISOTROPIC, 1.0 / 3.0)];
        for compute in [false, true] {
            let line = sampler_set(compute, &set);
            let (back_compute, back) = sampler_set_of(&line).expect("reads back");
            assert_eq!(back_compute, compute);
            assert_eq!(back.len(), set.len());
            for (a, b) in back.iter().zip(&set) {
                assert_eq!(format!("{a:?}"), format!("{b:?}"));
                assert_eq!(a.MipLODBias.to_bits(), b.MipLODBias.to_bits());
            }
            assert_eq!(sampler_set(back_compute, &back), line);
        }
        assert!(sampler_set_of("x;1,2").is_none());
        assert!(sampler_set_of("g;1,2,3").is_none());
        assert_eq!(sampler_set_of("c").map(|(c, s)| (c, s.len())), Some((true, 0)));
        // The cap counts distinct states: the same state at another register
        // or in another set adds none.
        let other = [sampler(4, D3D12_FILTER_MIN_MAG_MIP_LINEAR, -0.5)];
        let order = [sampler_set(false, &set), sampler_set(true, &other), sampler_set(false, &[sampler(0, D3D12_FILTER_MIN_MAG_MIP_POINT, 0.0)])];
        assert_eq!(sets_within(&order, 2), 2);
        assert_eq!(sets_within(&order, 3), 3);
        assert_eq!(sets_within(&order, 1), 0);
    }

    /// A pipeline with static samplers is made, not looked up in the library
    /// (with or without a host); the guard gives the setting back.
    #[test]
    fn pipelines_with_static_samplers_skip_the_library() {
        let looked = std::cell::Cell::new(false);
        {
            let _guard = with_static_samplers(true);
            let made = pipeline(
                "with static samplers",
                |_, _| {
                    looked.set(true);
                    Err(windows::core::Error::empty())
                },
                || Err(windows::core::Error::empty()),
            );
            assert!(made.is_err());
            assert!(!looked.get(), "the library was asked");
            {
                let _inner = with_static_samplers(false);
                assert!(!STATIC_SAMPLERS.get());
            }
            assert!(STATIC_SAMPLERS.get());
        }
        assert!(!STATIC_SAMPLERS.get());
    }

    #[test]
    fn a_rejected_blob_gives_an_empty_library() {
        let Some(device) = crate::host::host().and_then(|h| h.device.cast::<ID3D12Device1>().ok()) else {
            return; // no host GPU here
        };
        let library = open(&device, Blob::Held(b"not a pipeline library".repeat(16))).expect("an empty library");
        // SAFETY: a plain query on a live library.
        assert!(unsafe { library.library.GetSerializedSize() } > 0);
        assert!(matches!(library._blob, Blob::None));
    }

    /// A mapped file reads as the file's bytes, a file written through a
    /// mapping holds what was written, and the library's file can be
    /// replaced while it is mapped (or the new one waits as the next).
    #[test]
    fn the_library_file_is_mapped_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LIBRARY_FILE);
        assert!(matches!(Blob::of(dir.path()), Blob::None), "no file yet");
        std::fs::write(&path, b"").unwrap();
        assert!(matches!(Blob::of(dir.path()), Blob::None), "an empty file");
        let old: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        std::fs::write(&path, &old).unwrap();
        let blob = Blob::of(dir.path());
        assert!(matches!(blob, Blob::Mapped(_)) || !mapped());
        assert_eq!(blob.bytes(), &old[..]);
        // A save while the old file is mapped.
        let tmp = path.with_extension("tmp");
        let new: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        {
            let mut file = Mapped::create(&tmp, new.len()).expect("a new file, mapped");
            file.bytes_mut().copy_from_slice(&new);
        }
        assert_eq!(std::fs::read(&tmp).unwrap(), new);
        replace_library(dir.path(), &tmp).unwrap();
        assert!(!tmp.exists());
        // The mapping still reads the old library.
        assert_eq!(blob.bytes(), &old[..]);
        drop(blob);
        // The next start reads the new one, wherever the save left it.
        assert_eq!(Blob::of(dir.path()).bytes(), &new[..]);
        assert!(!dir.path().join(NEXT_FILE).exists());
    }

    /// The bytes at `at` of the pattern the test below writes.
    fn pattern(at: usize, out: &mut [u8]) {
        for (i, word) in out.chunks_exact_mut(4).enumerate() {
            let v = ((at / 4 + i) as u32).wrapping_mul(2_654_435_761).wrapping_add(1);
            word.copy_from_slice(&v.to_le_bytes());
        }
    }

    /// A file of `len` bytes (whole MiB) of [`pattern`], written past the
    /// system's cache: none of its pages is in memory afterwards. False
    /// where the folder's file system does not take such writes.
    fn write_uncached(path: &std::path::Path, len: usize) -> bool {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH
        const UNCACHED: u32 = 0x2000_0000 | 0x8000_0000;
        const CHUNK: usize = 1 << 20;
        let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .custom_flags(UNCACHED)
            .open(path)
        else {
            return false;
        };
        // Such writes want a buffer on a sector boundary.
        let mut store = vec![0u8; CHUNK + 4096];
        let start = store.as_ptr().align_offset(4096);
        for at in (0..len).step_by(CHUNK) {
            let chunk = &mut store[start..start + CHUNK];
            pattern(at, chunk);
            if file.write_all(chunk).is_err() {
                return false;
            }
        }
        true
    }

    /// The device loss of runs 72, 73 and 82: the library's file is
    /// replaced while it is mapped, and pages of the mapping that were not
    /// in memory then are read afterwards (in the runs: pages the trim let
    /// go and Windows gave to something else). With the file's handle kept
    /// open they still read as the old file. (With it closed, as before,
    /// all but the first few read as zeros on the PC this was found on.)
    #[test]
    fn a_replaced_library_file_still_reads_from_the_disk() {
        const LEN: usize = 8 << 20;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LIBRARY_FILE);
        if !write_uncached(&path, LEN) {
            return; // no uncached writes here: nothing to show
        }
        let mapped = Mapped::open_holding(&path, true).expect("the file, mapped");
        // A save: the new library, renamed over the mapped one.
        let tmp = path.with_extension("tmp");
        {
            let mut file = Mapped::create(&tmp, LEN).expect("a new file, mapped");
            file.bytes_mut().fill(0xEE);
        }
        replace_library(dir.path(), &tmp).unwrap();
        // Every page of the old mapping, read for the first time now.
        let mut expected = vec![0u8; 4096];
        for (page, bytes) in mapped.bytes().chunks(4096).enumerate() {
            pattern(page * 4096, &mut expected);
            assert!(bytes == &expected[..], "page {page} of the replaced library no longer reads as the old file");
        }
    }

    #[test]
    fn concurrent_write_atomically_never_fails_or_truncates() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("host-pipelines.bin");
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let target = target.clone();
                std::thread::spawn(move || {
                    let payload = vec![b'a' + t as u8; 4096];
                    for _ in 0..30 {
                        write_atomically(&target, &payload).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let final_bytes = std::fs::read(&target).unwrap();
        assert_eq!(final_bytes.len(), 4096);
        assert!(final_bytes.iter().all(|&b| b == final_bytes[0]));
    }
}
