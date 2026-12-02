# Progress Through Wave-22 (Indoor-V3) & Full-Game 60 FPS Roadmap

English · [简体中文](wave22-summary.zh-CN.md)

- **Milestone date:** 2026-12-02
- **Reference test hardware:** AMD Ryzen 9 9950X (16C/32T, 2×8-core CCD) + NVIDIA GeForce RTX 5090 (32 GB GDDR7, 575–600 W TDP, Resizable BAR)
- **Target:** Stable **60 FPS (≤ 16.67 ms/frame)** real rendered frames across the entire game (indoors, outdoors, driving, combat, streaming) at native **2560 × 1440 + DLSS ON (Frame Generation OFF)**, with near-native lighting and zero crashes, flicker, or visual corruption.
- **Current peak steady-state result (Wave-22):**
  - **2K + DLSS Performance (`1280 × 720 → 2560 × 1440`):** **47.47 FPS median** (`21.07 ms/frame`), 43.90 FPS average (`f ≥ 3000`), 16.27 FPS 1% low, **100% artifact-free** (~4.4 ms CPU away from 60 FPS).
  - **2K + DLSS Quality (`1706 × 960 → 2560 × 1440`):** submit `preparing` broke below the 60 FPS budget for the first time (**15.4–16.3 ms**), exposing a GPU pipeline-drain bottleneck on the RTX 5090 (94–97% busy at ~257 W, < 45% of 575 W TDP), **100% artifact-free**.
- **Raw benchmark dataset:** [benchmarks/wave22-2k-dlss.json](../benchmarks/wave22-2k-dlss.json)

---

## 1. Engineering Changes Since SM86 Adapt (`86a9d9d` → Wave-22)

Across 38 source files (`+11,278 / -1,634` lines), work through Wave-22 spans five pillars:

### A. Indoor Rendering, Lighting & Scene Diagnostics
- **Accurate DSV write tracking (`crates/victory-gpu/src/pipeline/host.rs`):** `writes_dsv` separates read-only depth/stencil tests from pipelines that actually mutate a bound DSV, stopping read-only draws from triggering false depth writes.
- **Inline material depth sync & self-copy preservation (`draw.rs`, `host.rs`, `list.rs`):** Synchronizes material-producer depth writes (`f0c91b4d2578f5bf`) before compute shader consumers (`2cc4c197ee29e291`) via `VICTORY_INLINE_MATERIAL_DEPTH=1`. Whole-resource self-copies keep source uploads intact without overwriting last-writer tracking.
- **Indoor reflections & stale tiled specular/GI clearing (`ambient.rs`, `indirect.rs`):**
  - Adds resolved screen-space reflection cap (`VICTORY_SCREEN_REFLECTION_CAP=2`), which lowered fixed-angle wardrobe floor luminance median from `149.35 → 105.55` and restored eye iris & terrarium visibility in 4K indoor testing.
  - Clears unwritten full-resolution tiled specular/GI UAV targets (`R11G11B10_FLOAT`, packed `R9G9B9E5` / `R32_UINT`, `R16G16B16A16_FLOAT`) once per command list before indirect tiled dispatches (`VICTORY_CLEAR_STALE_SPECULAR=1`) to eliminate stale radiance bands.
  - Matches ambient depth SRVs strictly by scene resolution and float plane format.
- **Scene & display readback instrumentation (`capture/scene.rs`, `capture/scene/display.rs`):** Captures scene texels, 10-bit composite, and 8-bit display outputs on selected frames (`VICTORY_SCENE_TRACE`, `VICTORY_EXPOSURE_TRACE`).

### B. Audio DSP (`chad.dll`) Real Partitioned FFT Convolution & HLE Improvements
- **Real frequency-domain partitioned convolution (`crates/victory-hle/src/modules/dsp.rs`):** Replaces stub/passthrough audio DSP with an exact zero-padded radix-2 real FFT / inverse FFT partitioned convolver matching the Xbox Scarlett `chad.dll` hardware IR layout (pre-transformed `2F`-point partitions + `0xFFFF_ACE1` schedule trailer), restoring room reverb and diegetic TV/radio/phone speaker acoustics with zero added latency. Enabled by default (`VICTORY_DSP_MODE=convolve`; override with `passthrough` or `off`).
- **APU / Bink / Media diagnostics & XMem batching (`apu.rs`, `audio.rs`, `bink.rs`, `media.rs`, `xmem.rs`):** Adds optional `VICTORY_AUDIO_TRACE=1` telemetry, `VICTORY_SKIP_BINK=1`, and batched view reads in `xmem::soft_read`.

### C. GPU Aliasing, AVX2 Safe Copy, Barrier Classification & Resizable BAR
- **Zero-copy castable `R9G9B9E5` aliasing (`resource.rs`):** Uses `ID3D12Device10::CreateCommittedResource3` with `DXGI_FORMAT_R9G9B9E5_SHAREDEXP` in `pCastableFormats` (`VICTORY_CASTABLE_ALIAS`) so single-subresource placed `R9G9B9E5` views sample `R32_UINT`/`R32_TYPELESS` targets directly without staging copies, with automatic demotion when a draw binds the same resource as both UAV and SRV.
- **128-byte unrolled AVX2 fault-safe copy (`safecopy.rs`):** Replaces scalar copy loops with a leaf AVX2 implementation covering 128B/32B/8B/1B tails and page-straddling VEH recovery.
- **Enhanced-barrier classification (`list.rs`, `indirect.rs`, `indirect/batch.rs`):** Classifies title `D3D12_BARRIER_GROUP` arrays (`VICTORY_ENHANCED_BARRIER_FILTER`), skips pure non-hazard barriers, deduplicates redundant global `UAV(None)` stalls via `uav_dirty`, and logs top enhanced-barrier patterns per frame.
- **Write-combining / Resizable BAR upload paths (`shadow.rs`, `host/send.rs`):** Adds `VICTORY_WC_BAR`, `VICTORY_SEND_BAR`, and `VICTORY_WINDOWS_BAR_MB` tuning alongside batched `plan_copy` layout.

### D. CPU Submission, Write-Watch, Descriptor Heap & Threading (Waves 1–22)
- **Wave-17 (Write-guard fault hotspots & heap scan):**
  - Lock-free `OPEN_DONE` atomic bitmap + thread-local `LAST_RETRY` in `watch.rs` eliminates ~486 `VirtualQuery`/frame on VEH faults (`changing protections 8.7–9.2 → 5.0–5.4 ms`, `-42%`; `waits for guards 13.35 → 8.33–10.50 ms`).
  - Restored `MAX_BRIDGE = 4`; added `put_beside_with_limit` with `MOST_COPY = 256` in `titlewrite.rs` for fault-free `memcpy`/`memmove`/`memset`.
  - Dense 1-bit/slot `present: Vec<u64>` bitmap in `HeapRanges` (`HEAP_ROUND = 32`), opt-in `VICTORY_BIND_SLOT_TIMERS=1` in `draw.rs`, and doubled `ListViews::CACHE_SLOTS` (`131072 → 262144`) in `descriptor/host.rs`.
- **Wave-18 (Multi-threaded overlap & DLSS Balanced scale):**
  - Lock-free `(in_flight << 1) | closed` `wide_each` protocol in `shadow.rs` with higher parallel split thresholds (`LONG: 128 KiB → 1 MiB`, `PART: 64 KiB → 256 KiB`).
  - Background `sync_record` overlap via `Own::record_with_pass` (`copies in the card's memory 2.8 → 2.2 ms`).
  - `MAPPED_CACHE` keyed by `(watch::changes(), frame >> 3)` in `host/card_steps.rs` (`holders_ms 0.732 → 0.537 ms`).
  - Exact `Mode::Balanced` scale `0.5802` (`1485 × 835` at 1440p, matching Streamline `optimal`) and `tex_sizes` startup verification.
- **Wave-19 (Write-site pre-check patches & watch region classification):**
  - Enabled `VICTORY_WRITE_SITES` pre-check patching, slashing redundant title-thread VEH write faults from **2.40M → 532K per run (-78%)**.
  - Restored `AHEAD_GAP` from `256 KiB → 2 MiB` (`GetWriteWatch` calls `408 → 283–309/frame`) and introduced `WatchClass::View` / `VIEW_REGION` region classification cache.
  - Mapped `Mode::Balanced` `title_ffx_mode` to `1` in `native_1440p.rs` (eliminating sky horizontal bars; see Section 2).
- **Wave-20 (Prefetch batching & submit offload):**
  - Added `watch::unchanged_since`, merged `front_due` into `ask_once_with_views`, moved `Own::list` reset off the `victory-submit` critical path, tuned `shadow::base_threads` to `clamp(2, 8)` with `LONG = 4 MiB` (`moves 12.97 → 9.72 ms`), and added `make_twinned_with_copy`.
- **Wave-21 (Soft-view `VirtualQuery` fix & dynamic CBV raw-twin elimination):**
  - Exposed 2 ns `watch::published` atomic check in `texture.rs`/`host.rs` and cached `info.State != MEM_COMMIT` soft-view ranges as `VIEW_REGION` in `watch_region_class`: **`texture refreshes` dropped from `12.7 ms → 1.1–1.6 ms` (~9× faster)**, `GUARDS` wait `1.3 → 0.3 ms`.
  - Proved from `victory-shader/src/emit/lower.rs` that dynamic CBV slots (`index >= self.count`) never access `raw_twin`; skipped ~21,000/frame redundant SRV creations, `CopyDescriptors`, and `GetGPUVirtualAddress()` calls in `descriptor/host.rs`, plus cached `(scratch_start, scratch_step)` to remove ~15,000/frame TLS borrows.
- **Wave-22 (Per-shadow deferred merge, zero-alloc dirty scan & buffer SRV/UAV fast paths):**
  - Replaced `Deferred::refreshed` `HashSet` with per-`shadow_ptr` `ByCopy<usize>` interval merging (`(min_from, max_to)`), cutting refreshes/frame **32,065 → 8,713 (-73%)** and `run_deferred` `2.55 → 1.74 ms`.
  - Added zero-alloc `watch::stale_runs_cached` (single `JOURNAL.read()` lock, skips clean pages) and `Shadow::desc_info: OnceLock<(u64, bool)>` (removes 2× COM `GetDesc()` per buffer UAV miss).
  - Added `view_home_alt(&Shadow)` (eliminating 10,877 `Arc::clone/drop`/frame), skipped unused `GetGPUVirtualAddress()` and staging views in `buffer_srv_with_copy`/`buffer_uav_with_copy` (~10,700/frame), added `HostHeap::mirror_with_copy`, and hoisted `device_removed()` out of the 256-slot loop.
  - Result: `victory-list` `bind_tables 79.4 → 71.6–73.2 ms`, `lists' steps 9.6 → 5.8 ms`, `preparing` broke `< 16.67 ms` (`15.4–16.3 ms`) on 2K DLSS Quality, and **2K DLSS Performance reached 47.47 FPS median**.

---

## 2. 2K Native (`2560 × 1440`) + DLSS Visual Quality Findings

Manual inspection of frames `2400`, `2640`, and `3360` across 7+ controlled runs established why **2K DLSS Quality** and **2K DLSS Performance** render cleanly while **2K DLSS Balanced** shows artifacts:

| Render resolution | Scale | `title_ffx_mode` | DLSS | `render == optimal` | Visual result |
|---|---:|---:|---|---|---|
| `2560 × 1440` | `1.0` | none (renderer 6) | OFF | N/A | **100% clean** |
| `2560 × 1440` (4K output) | `2/3` | `1` | Quality | Yes | **100% clean** |
| **`1706 × 960` (2K output)** | **`2/3`** | **`1`** | **Quality** | Near (`1707 × 960`) | **100% clean** |
| **`1280 × 720` (2K output)** | **`0.5`** | **`3`** | **Performance** | **Yes** | **100% clean** |
| `1472×828` / `1484×835` / `1485×835` / `1536×864` | `0.575–0.60` | `2` | Balanced | Tested both No & Yes | White checkerboard blocks + sky horizontal bars |
| `1485 × 835` (Wave-19 test) | `0.5802` | `1` | Balanced | Yes | Sky bars **eliminated**, dark-wall checkerboard remains even with `ambient=0` |

**Conclusion:** Passing `title_ffx_mode = 1` eliminated the sky horizontal bars, but the title's own renderer assumes scale ratios in `{1.0, 2/3, 0.5}` and exhibits dark-wall checkerboard artifacts at intermediate `0.575–0.60` ratios. For artifact-free 2K gameplay, use **DLSS Performance (`1280 × 720`, 0.5)** or **DLSS Quality (`1706 × 960`, 2/3)**.

---

## 3. Verified Wave 18–22 Performance Matrix (2K Native, DLSS ON, FG OFF)

All runs below used the same automated coastal terrace save copy (target 3,400 frames, Ryzen 9 9950X + RTX 5090, Series X profile, 60 FPS cap, frame generation off, zero crashes, zero flicker).

| Run | Mode & render size | `f ≥ 2400` avg / med / P95 | `f ≥ 3000` avg / med / P95 | 1% low (`f ≥ 3000`) | RTX 5090 steady util / power | Visual check |
|---|---|---:|---:|---:|---:|---|
| `W18-Qual` | 2K DLSS Quality (`1706 × 960`) | 40.47 / 41.97 FPS (`23.82 ms`) / 32.93 ms | — (2,643f) | 15.45 FPS (`f ≥ 2400`) | ~75% host-busy / 202 W | Clean |
| `W20-Qual` | 2K DLSS Quality (`1706 × 960`) | 37.97 / 39.71 FPS (`25.18 ms`) / 37.17 ms | 37.91 / 40.19 FPS (`24.88 ms`) / 37.93 ms | 15.61 FPS | 98% / 254 W | Clean |
| `W21-Qual` | 2K DLSS Quality (`1706 × 960`) | 38.28 / 40.75 FPS (`24.54 ms`) / 38.36 ms | 38.94 / 41.53 FPS (`24.08 ms`) / 38.80 ms | 10.23 FPS | 98% / 256 W | Clean |
| `W22-Qual` | 2K DLSS Quality (`1706 × 960`) | 39.21 / 40.32 FPS (`24.80 ms`) / 38.48 ms | 38.46 / 40.10 FPS (`24.94 ms`) / 40.55 ms | 13.60 FPS | 98% / 257 W | Clean |
| **`W22-Perf`** | **2K DLSS Perf (`1280 × 720`)** | **44.58 / 47.20 FPS (`21.19 ms`) / 31.72 ms** | **43.90 / 47.47 FPS (`21.07 ms`) / 32.58 ms** | **16.27 FPS** | **99% smi / 68–81% host / 215 W** | **Clean** |
| `W22-Perf-HOT35` | 2K DLSS Perf + `GUARD_HOT=35` | 38.82 / 40.41 FPS (`24.75 ms`) / 31.70 ms | 38.78 / 40.54 FPS (`24.67 ms`) / 32.41 ms | 15.28 FPS | 99% / 207 W | Rejected (`-6.9 FPS`) |

### Disproved / Rejected Configurations
- **`VICTORY_GUARD_HOT=35`:** Leaves hot blocks unguarded for 35 ms, preventing fast clean-checks; buffer copies nearly double (`57.9 → 100.6 MB`), `TEX` jumps 5.7× (`1.6 → 9.1 ms`), causing a `-6.9 FPS` regression.
- **`VICTORY_THIN_THREADS=12`:** Spills across the 9950X's dual CCDs, doubling `HostHeap::dynamic` lock contention (`4.2 → 9.1 ms`) and slowing translation by ~30%. Keep at 8 threads (single-CCD friendly).
- **`VICTORY_GUARD_REST=10000`:** Negligible effect while frame times remain ~21–24 ms (> 10 ms).
- **`VICTORY_SLOT_HOLDS=0`:** Causes premature scratch-chunk reuse and GPU page faults / device removal; must remain enabled.

---

## 4. Wave-23+ Roadmap: Breaking Through to Full-Game Stable 60 FPS

Steady-state terrace scenes issue ~6,200 draws/frame, whereas camera cuts, streaming, driving, and combat spike by **+35% to +50%** (e.g. `9,104 draws`, `19.7 MB` texture upload, `31.8 ms` at frame ~3450). Sustaining 60 FPS across the entire game therefore requires steady-state headroom of **`CPU ≤ 11–13 ms` and `GPU ≤ 10–12 ms`** (75–85 FPS baseline potential).

Most importantly, **RTX 5090 draws only 215–257 W (< 45% of its 575 W TDP) while reporting 94–99% busy** — proving the GPU is starved by **1,500+ pipeline-draining barriers and tiny dispatches per frame** rather than raw compute:
- **752** title enhanced-barrier groups degraded to global legacy `UAV(None)` drains (which flush all 170 SMs on NVIDIA drivers), even though the title requests fine-grained `COMPUTE → COMPUTE` transitions;
- **219** indirect-clamp dispatches × 2 global UAV barriers (**438** extra full-GPU drains);
- **138** GPU hash passes + **409** GPU compare passes (**547** tiny dispatches + barriers);
- **5,586 (Perf) – 11,170 (Qual)** small `card_steps` fills/copies per frame;
- Serialized execution of title Async Compute work onto a single Direct queue.

### Four Architectural Pillars for Wave-23+
1. **Pillar 1 — Eliminate GPU pipeline bubbles & global drains (GPU `15 / 24.5 ms → 9 / 13 ms`):**
   - Measure exact per-pass GPU timestamps first (`copystat` / `VICTORY_TIMELINE` GPU stamps).
   - Emit native D3D12 Enhanced Barriers (`ID3D12GraphicsCommandList7::Barrier`) for `COMPUTE → COMPUTE` transitions instead of legacy global `UAV(None)` stalls.
   - Batch indirect-clamp dispatches (`indirect/batch.rs`) and coalesce the 547 Hash/Compare dispatches into submission-level mega-dispatches; compact small `card_steps` fills.
   - Optimize `ambient.rs` target clears (`ClearUnorderedAccessView*` / fused shader) and evaluate restoring a dedicated Host Async Compute queue.
2. **Pillar 2 — Halve `victory-list-0..7` CPU translation (`139 ms → < 65 ms` across 8 threads):**
   - Add a 64-shard shared L2 CPU descriptor cache (`SharedBufferViews`) to eliminate 60–80% of the ~10,223 redundant placed-buffer misses/frame across the 8 recording threads.
   - Replace global `HostHeap::dynamic` mutex with per-thread slab pre-allocation (256–512 slots/batch).
   - Switch `victory-aside` from full 83K-slot sweeps to dirty-bitmap incremental scans (`5.0 ms → < 1.5 ms`).
   - Support the remaining 2 hot write-site instructions (`18849c` / `4e31e9b`) in `write_sites.rs`.
3. **Pillar 3 — Cut `victory-submit` serial critical path (`19–21 ms → ≤ 11–12 ms`):**
   - Coalesce small refresh flushes and resolve `665–1,312` kernel page faults/frame inside `copy_mapped` / `read_pieces`.
   - Replace `PAGE_READONLY` `VirtualProtect` churn (`4.3–4.9 ms`, 32-core TLB shootdowns) on hot partially-dirty blocks with `MEM_WRITE_WATCH` (zero TLB shootdowns, 4 KiB dirty precision).
   - Remove mid-batch `run_deferred` flushes, switch `card_steps::holders` off `Arc` cloning/SipHash, and overlap `send_take` with `sync_record`.
4. **Pillar 4 — Full-game pacing & multi-scene validation (`P95 32.6 ms → ≤ 18 ms`):**
   - Replace full `ListViews` table clears with staggered eviction to remove periodic frame-time spikes.
   - Adapt `VICTORY_TEXTURE_STAGE_MS` dynamically under high-draw streaming spikes.
   - Expand validation beyond the coastal terrace harness to driving, dense urban streets, combat, and indoor/outdoor transitions — targeting 60 FPS first at **2K DLSS Performance**, then re-evaluating **2K DLSS Quality** once Pillar 1 unlocks RTX 5090 throughput.
