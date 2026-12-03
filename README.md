# Victory_yf86

English · [简体中文](README.zh-CN.md)

> [!IMPORTANT]
> **New Foxhound-Based Successor Repo (`foxhound-fps-boost`)**: Check out [**yfwang12/foxhound-fps-boost**](https://github.com/yfwang12/foxhound-fps-boost) ([**Live Interactive Showcase & Charts**](https://yfwang12.github.io/foxhound-fps-boost/)) — built on Foxhound `v0.8.3.3` with **100% untouched shader & lighting fidelity (0 byte diffs)** while porting our CPU, memory, D3D12 barrier, FFT DSP, and 4K DLSS/FG fixes. At **4K DLSS Quality + FG 2×** (9950X + RTX 5090), native FPS jumped from **`25.0 → 34.0` median** (`50.0 → 68.0 FPS` displayed, **`102 FPS` peak**), **`>50 ms` stutters dropped by `90.8%`**, buffer copies fell by **`83.7%`**, and it completed a continuous 16-minute run with **0 crashes**.

Victory_yf86 is a Windows fork of VIctory focused on real-frame performance, frame pacing, indoor rendering fidelity, and audio accuracy on high-end PCs (tested on Ryzen 9 9950X + GeForce RTX 5090). Through **Wave-22 (Indoor-V3)**, it adds real `chad.dll` partitioned FFT convolution audio DSP, indoor lighting/depth/reflection fixes, zero-copy `R9G9B9E5` castable aliasing, 128-byte AVX2 fault-safe copies, enhanced-barrier classification, and 22 waves of CPU submission, write-watch, and descriptor-heap optimization targeting stable **60 FPS (Frame Generation OFF)** at **2K native (`2560 × 1440`) + DLSS**. The D3D12 compatibility layer, DLSS, frame generation, F1 menu and DualSense support come from [VIctory_sm86 and its upstream projects](https://github.com/whiteh4cker-tr/VIctory_sm86/tree/bb467471340b29952df0e0e424809327c987d5aa).

## Wave-22 (Indoor-V3) 2K + DLSS Progress · December 2, 2026

On the Ryzen 9 9950X and RTX 5090 at **2560 × 1440 output (`VICTORY_NATIVE_1440P=1`), DLSS ON, Frame Generation OFF, 60 FPS cap**, Wave-22 achieved:

- **New steady-state record at 2K + DLSS Performance (`1280 × 720 → 2560 × 1440`):** **47.47 FPS median** (`21.07 ms/frame`), 43.90 FPS average (`f ≥ 3000`), 16.27 FPS 1% low, **100% artifact-free** — ~4.4 ms CPU away from 60 FPS (`16.67 ms`).
- **Submit `preparing` broke `< 16.67 ms` at 2K + DLSS Quality (`1706 × 960 → 2560 × 1440`):** `preparing` dropped to **15.4–16.3 ms/frame** (100% artifact-free), exposing a GPU pipeline-drain bottleneck where the RTX 5090 reports **94–97% busy while drawing only ~257 W (< 45% of its 575 W TDP)**.
- **Audio DSP restored:** Real zero-padded radix-2 RFFT/IRFFT partitioned convolution (`chad.dll`, matching Xbox Scarlett's `0xFFFF_ACE1` IR trailer layout) is active by default, restoring room reverb and diegetic speaker acoustics.

### Wave 18–22 2K + DLSS benchmark progression

Automated 3,400-frame runs on disposable copies of the same coastal terrace save (`test_indoor.py`, present status `0x087A0001` / `142213121`, zero crashes, zero flicker). Visual verification inspected frames `2400`, `2640`, and `3360` manually.

| Run | Mode & render size | `f ≥ 2400` avg / med / P95 | `f ≥ 3000` avg / med / P95 | 1% low (`f ≥ 3000`) | RTX 5090 steady util / power | Visual check |
|---|---|---:|---:|---:|---:|---|
| `W18-Qual` | 2K DLSS Quality (`1706 × 960`) | 40.47 / 41.97 FPS (`23.82 ms`) / 32.93 ms | — (2,643f) | 15.45 FPS (`f ≥ 2400`) | ~75% host / 202 W | Clean |
| `W20-Qual` | 2K DLSS Quality (`1706 × 960`) | 37.97 / 39.71 FPS (`25.18 ms`) / 37.17 ms | 37.91 / 40.19 FPS (`24.88 ms`) / 37.93 ms | 15.61 FPS | 98% / 254 W | Clean |
| `W21-Qual` | 2K DLSS Quality (`1706 × 960`) | 38.28 / 40.75 FPS (`24.54 ms`) / 38.36 ms | 38.94 / 41.53 FPS (`24.08 ms`) / 38.80 ms | 10.23 FPS | 98% / 256 W | Clean |
| `W22-Qual` | 2K DLSS Quality (`1706 × 960`) | 39.21 / 40.32 FPS (`24.80 ms`) / 38.48 ms | 38.46 / 40.10 FPS (`24.94 ms`) / 40.55 ms | 13.60 FPS | 98% / 257 W | Clean |
| **`W22-Perf`** | **2K DLSS Perf (`1280 × 720`)** | **44.58 / 47.20 FPS (`21.19 ms`) / 31.72 ms** | **43.90 / 47.47 FPS (`21.07 ms`) / 32.58 ms** | **16.27 FPS** | **99% smi / 68–81% host / 215 W** | **Clean** |
| `W22-Perf-HOT35` | 2K DLSS Perf + `GUARD_HOT=35` | 38.82 / 40.41 FPS (`24.75 ms`) / 31.70 ms | 38.78 / 40.54 FPS (`24.67 ms`) / 32.41 ms | 15.28 FPS | 99% / 207 W | Rejected (`-6.9 FPS`) |

**2K DLSS resolution & image-quality conclusion:** Native 1440p (`1.0`), 2K DLSS Quality (`1706 × 960`, `2/3`), and 2K DLSS Performance (`1280 × 720`, `0.5`) all render **100% artifact-free**. Mapping `Mode::Balanced`'s `title_ffx_mode` to `1` eliminated sky horizontal bars, but the title's renderer still produces dark-wall white checkerboards at non-`{1.0, 2/3, 0.5}` scale ratios (`0.575–0.60`). Use **DLSS Performance** or **DLSS Quality** at 1440p.

**Next milestone (Wave-23+ full-game 60 FPS roadmap):**
1. **Unblock GPU pipeline bubbles (`GPU 15 / 24.5 ms → 9 / 13 ms`):** Replace 752 global legacy `UAV(None)` drains with native D3D12 Enhanced Barriers (`ID3D12GraphicsCommandList7::Barrier`), batch 219 indirect-clamp + 547 Hash/Compare dispatches, compact 5.6K–11.2K `card_steps` fills, and evaluate restoring a host Async Compute queue.
2. **Halve `victory-list-0..7` CPU translation (`139 ms → < 65 ms`):** Add a 64-shard shared L2 CPU buffer-view cache, per-thread `HostHeap::dynamic` slab allocation, dirty-bitmap `victory-aside` scans, and complete the remaining 2 hot write-site decoders.
3. **Cut `victory-submit` critical path (`19–21 ms → ≤ 11–12 ms`):** Resolve `copy_mapped` page faults, replace `PAGE_READONLY` `VirtualProtect` churn (`4.3–4.9 ms`) on hot blocks with `MEM_WRITE_WATCH`, and remove mid-batch `run_deferred` flushes.
4. **Full-game pacing (`P95 32.6 ms → ≤ 18 ms`):** Staggered `ListViews` eviction, adaptive `VICTORY_TEXTURE_STAGE_MS`, and multi-scene validation (driving, dense streets, combat, indoor/outdoor transitions).

[Full Wave-22 summary & roadmap](docs/wave22-summary.md) · [Wave-22 总结与 60 FPS 路线图 (中文)](docs/wave22-summary.zh-CN.md) · [Wave 16–22 benchmark JSON](benchmarks/wave22-2k-dlss.json)

## Earlier Adapt gameplay test · November 29, 2026

The player reported that **SM86 Adapt was playable on the Ryzen 9 9950X and RTX 5090**. At 4K output with DLSS Quality, frame generation off and a 60 FPS cap, the session averaged **26.39 FPS** from world entry at 19:27:49 to the last logged present at 19:47:25 (UTC+8). The log then records the window closing and the title suspending.

| Measurement window | Average FPS | 1% low FPS | P99 frame time |
|---|---:|---:|---:|
| Adapt · full in-world session (19 min 36 s, 30,973 sampled intervals) | **26.39** | **8.73** | 92.40 ms |
| Adapt · after the first 60 s | 26.42 | 8.66 | 92.75 ms |
| Adapt · final 5 min | 25.05 | 6.23 | 112.03 ms |
| Earlier Stable8M session · after the first 60 s | 19.91 | 4.12 | 169.24 ms |

Frame pacing still deteriorated late in the Adapt run. Of its 167 intervals above 100 ms, **150 occurred in the final five minutes**. The two sessions used different routes and durations. FPS is calculated from successful application presents, and the in-world window includes any later menus or transitions. [Session data](benchmarks/adapt-session.json) · [Calculation script](benchmarks/summarize-world-session.py)

## Story progress and scene performance · November 29, 2026

**The latest named checkpoint we verified is 垂钓 (“Fishing”).** Both the manual save and the autosave carry that label. The manual save loads on a waterfront terrace. In a recorded replay the character moved past the house and reached a residential street on foot, with the HUD and minimap visible. Completing the fishing mission or a later named mission has not been verified on this fork.

### From the Prologue to the waterfront

These samples are from the 9950X / RTX 5090 at **4K output, DLSS Quality, frame generation off**. The rows come from separate saves and diagnostic runs. We matched saved frame captures to visible application-present intervals to isolate each scene. The story and on-foot captures used the optional compact lighting grid. The swim used the texture-queue diagnostic build.

| Save or route | What happened on screen | Sample | Average FPS | 1% low FPS |
|---|---|---:|---:|---:|
| 序幕 (“Prologue”) replay · outdoor dialogue | The character stands by the water. Several Chinese subtitle lines advance as the speakers change. The audio capture contains sound during the exchange. | 18.0 s | **25.89** | 6.88 |
| Same replay · Lucia's indoor conversation | After the transition, the camera cuts between Lucia and the other speaker. The conversation and close-ups continue. | 62.2 s | **36.42** | 10.51 |
| Same replay · fishing boat | After the bridge sequence, two men appear on a small boat. The camera alternates between the speakers and the open water. | 29.6 s | **26.07** | 7.40 |
| 垂钓 (“Fishing”) save · terrace to residential street | The character starts at the waterfront house, passes its side wall and reaches the road on foot. This route still feels uneven when the view opens onto the street. | 95.5 s | **16.86** | 5.76 |
| Same replay · roadside view | The white-shirted character is at the edge of the road with houses, trees and parked vehicles in view. This is the last 15 seconds of the row above. | 15.2 s | **16.76** | 5.67 |
| Waterfront long session · swimming near the pier | The character swims in open water near the pilings, with the shoreline and docks visible as the camera turns. | 108.6 s | **24.65** | 6.64 |

**Across the 38-minute session**, 23 min 33 s qualified as 3D gameplay: **21.93 FPS average, 7.29 FPS 1% low**. Sampled frames showed localized red blocks in dark areas. The player-reported full-screen whiteout during fast movement was not reproduced conclusively on that route. The **40.08 / 40.32 FPS** figures below belong to two short coastal-save runs.

### Combat, landing and driving

| Scenario | Result | What the measurement covers |
|---|---|---|
| Rescue the teammate after leaving the boat | The player identified this shootout as a repeatable trouble spot. An early combat log recorded **15.7 FPS** in one interval, with **28.7 ms per frame** spent on resource copies. | The combat log has no matching objective marker for that interval. The shore benchmark ends before the firefight. A rescue-only average is still open. |
| Aircraft approach and landing · Stable64 | **34.19 FPS** before landing (520 frames, ~15 s), falling to **16.69 FPS** during landing (624 frames, ~37 s). The 1% low fell from **11.13 to 3.90 FPS**. | The player identified the landing during the run. P99 rose from 61.11 to 100.91 ms. At the two sampled points, pending pipeline count was zero and CPU preparation rose from 20.7 to 46.1 ms per frame. |
| Driving or fast traversal | An earlier drive fell to **about 7 FPS** with intermittent audio. The player also reported white flashes or missing dialogue during fast movement. | The later on-foot roadside sample above verifies street rendering. A sustained high-speed driving average and a night-driving result still need separate runs. |

<details>
<summary>Frame ranges used for the scene table</summary>

The three story rows use `mission-visual` frames 1581–2046, 2170–4433 and 5270–6045. The on-foot route and its roadside subset use `road-manual` frames 1748–3358 and 3105–3358. The swimming segment uses `soak` frames 55304–57980. Sample duration is the sum of recorded visible intervals in each range. The 1% low converts the mean of the slowest 1% of those intervals to FPS. [Whole-run counters](benchmarks/late-runs.json) · [Long-session filtering](benchmarks/README.md)

</details>

## 4K benchmarks

**Test system:** Windows 11, Ryzen 9 9950X, GeForce RTX 5090, NVIDIA driver 621.24. All runs below used the Series X profile, 3840 × 2160 output, DLSS Quality, a 60 FPS cap and frame generation off. FPS and frame times come from the application's present intervals.

| Scene | Build or preset | Average FPS | 1% low FPS | P99 frame time | Frames over 100 ms |
|---|---|---:|---:|---:|---:|
| Coast after loading, ~37 s | Quality60, two runs | 33.81 / 36.37 | 4.02 / 4.40 | 62.34 / 55.30 ms | 7 / 8 |
| Same coastal save, ~36 s | 80% texture budget, batched refresh, 32 ms pipeline wait, two runs | **40.08 / 40.32** | **18.88 / 19.60** | **42.09 / 42.66 ms** | **0 / 0** |
| First 120 s in the world | Stable7 reference | 34.24 | 7.30 | 91.8 ms | 31 |
| First 120 s in the world | Stable8M, range across five runs | 35.09–44.41 | 9.88–13.09 | 62.5–79.8 ms | 3–13 |
| 3D gameplay during a 38-minute fullscreen session | Texture queue diagnostic build, 30,993 frames | 21.93 | 7.29 | 101.2 ms | 314 |

The coastal preset changed three settings together. In the five Stable8M runs, time before world entry varied from 39.6 to 170.8 seconds, giving pipeline compilation different head starts. The long-session row covers 1,413 seconds of 3D gameplay after filtering menus and loading. Three frames exceeded 250 ms and the longest took 711.6 ms.

[All 11 coastal runs](benchmarks/shore.json) · [Five world-entry runs](benchmarks/world-entry.md) · [Long-session filtering and queue measurements (中文)](benchmarks/README.md)

## What this fork changes

| Stage | Implementation | Verification |
|---|---|---|
| 4K presets and Stable2–6 | Compared texture budgets, synchronization waits and resource refresh settings. Narrowed the ranges checked for CPU writes and GPU readback, reused audio decode buffers and logged slow-frame context. | Repeated runs from the same coastal save. Kept the 64 KiB buffer setting. |
| Stable7–10 & texture queue | Indexed pending write ranges, prebuilt host pipelines in first-use order, added static sampler replay, per-frame CPU splits, lock-reduced contiguous texture queue, and optional 80 × 46 compact lighting grid. | Five world-entry prewarm runs, RTX 5090 sampler probe, 48 queue tests, and 23-window queue-lock comparison (`55 → 30 ms` median wait, `605 → 67 ms` max). |
| Indoor rendering & diagnostics (Indoor-V2/V3) | Separated read-only depth/stencil tests from DSV writers (`writes_dsv`), added inline material depth sync (`VICTORY_INLINE_MATERIAL_DEPTH`), self-copy preservation, resolved reflection cap (`VICTORY_SCREEN_REFLECTION_CAP=2`), stale tiled specular/GI UAV clears (`VICTORY_CLEAR_STALE_SPECULAR`), and scene/display readback diagnostics. | Targeted depth/self-copy/display/ambient tests pass. Wardrobe floor luminance median dropped `149.35 → 105.55`; 2K DLSS Quality and Performance render 100% clean. |
| Audio DSP (`chad.dll`) & HLE | Implemented real zero-padded radix-2 RFFT/IRFFT partitioned convolution matching Xbox Scarlett `chad.dll` IR assets (`0xFFFF_ACE1` trailer), plus `VICTORY_AUDIO_TRACE`, `VICTORY_SKIP_BINK`, and batched `xmem::soft_read`. | FFT/convolution unit tests pass; enabled by default (`VICTORY_DSP_MODE=convolve`). |
| GPU aliasing, AVX2 copy & barriers | Added zero-copy castable `R9G9B9E5` alias SRVs (`CreateCommittedResource3`), 128-byte unrolled AVX2 fault-safe copy (`safecopy.rs`), enhanced-barrier group classification (`VICTORY_ENHANCED_BARRIER_FILTER`), and Resizable BAR / WC upload paths. | Castable alias SRV, AVX2 straddling-fault, and barrier-classifier unit tests pass. |
| Waves 17–22 CPU & descriptor optimizations | Lock-free `OPEN_DONE` bitmap (`-42%` protection time), `VICTORY_WRITE_SITES` pre-check patching (`-78%` VEH write faults), `VIEW_REGION` cache + `watch::published` (`texture refreshes 12.7 → 1.1–1.6 ms`), dynamic CBV raw-twin elimination (~21K/frame), per-shadow `Deferred::refreshed` merge (`-73%` refreshes), zero-alloc `stale_runs_cached`, `view_home_alt`, `mirror_with_copy`, lock-free `wide_each`, and background `sync_record` overlap. | Full unit test suite + asset policy pass; 2K DLSS Quality `preparing` broke `< 16.67 ms` (`15.4–16.3 ms`); 2K DLSS Performance reached **47.47 FPS median** across 3,400 frames. |

## Requirements and build

Use 64-bit Windows, an AVX2-capable CPU, a Direct3D 12 GPU with Shader Model 6.6 and mesh shader support, and an SSD. Install Rust and the Visual Studio **Desktop development with C++** workload with the Windows SDK. The repository pins the Rust toolchain. Supply your own lawfully obtained Xbox Series v1.0.2.1 title files. The DLSS presets also require an RTX GPU and NVIDIA Streamline. [Streamline releases](https://github.com/NVIDIA-RTX/Streamline/releases) · [DLSS setup](docs/dlss.md)

```powershell
git clone https://github.com/yfwang12/Victory_yf86.git
cd Victory_yf86
cargo build --release --locked -p victory
cargo test --release --locked -p victory-gpu --lib -- --test-threads=1
cargo test --release --locked -p victory-hle --lib modules::dsp::
cargo xtask policy
```

## Run presets

Replace the example paths with your title executable and the Streamline SDK's `bin\x64` directory. Add `-CheckOnly` to verify paths before launching.

### Wave-22 2K + DLSS (Indoor-V3 preset)

```powershell
# 2K native (2560x1440) + DLSS Performance (1280x720 -> 1440p, 47.5 FPS median in Wave-22, 100% clean)
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64' -Res 1440 -Dlss performance -V3Adapt

# 2K native + DLSS Quality (1706x960 -> 1440p, 100% clean)
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64' -Res 1440 -Dlss quality -V3Adapt
```

`-V3Adapt` enables the Wave-22 Indoor-V3 rendering and CPU optimization stack and automatically learns/applies write-site pre-checks into `<State>\cache\write-sites.txt` on the local machine.

### 4K Quality preset

```powershell
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64'
```

The default preset selects 4K output, DLSS Quality, an 80% texture budget and a 32 ms pipeline wait. It keeps settings, logs, caches and saves under `%LOCALAPPDATA%\Victory_yf86` and backs up existing title saves there before launch. Use `-State` to select a separate test directory.

### Reuse an existing Stable64V8M installation

After building the release binary, pass the existing runtime directory (containing `Frametime\Stable64V8M`, `Streamline` and `Saves`) to the Adapt launchers. Add `-Check` to print resolved paths and flags before playing.

```powershell
# Wave-22 2K + DLSS Performance (Indoor-V3)
.\SM86-Adapt-Quality\Start-Indoor-V3-2K.cmd -RuntimeDir "E:\sm86-5090" -GameExe "E:\Games\MyTitle\game_scarlett_master.exe"

# Wave-22 4K + DLSS Quality (Indoor-V3 with reflection cap)
.\SM86-Adapt-Quality\Start-Indoor-V3-4K.cmd -RuntimeDir "E:\sm86-5090" -GameExe "E:\Games\MyTitle\game_scarlett_master.exe"

# Original 4K Adapt launcher
.\SM86-Adapt-Quality\Start-SM86-Adapt.cmd -RuntimeDir "E:\sm86-5090" -GameExe "E:\Games\MyTitle\game_scarlett_master.exe"
```

## Contributors

This fork builds on [whiteh4cker-tr/VIctory_sm86](https://github.com/whiteh4cker-tr/VIctory_sm86). The credits below are reproduced from its README. [Original credits](https://github.com/whiteh4cker-tr/VIctory_sm86/blob/cbd01d5dfd4090d62e2522f3eadb4ee75ade54c9/README.md#credits) · [sm86 commit contributors](https://github.com/whiteh4cker-tr/VIctory_sm86/graphs/contributors)

> A tree of other people's work with more on top; the history is kept, and commits taken from elsewhere name the
> commit and its author.
>
> - **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its contributors: the loader, the runtime
>   services, the Direct3D 12 back end and the shader recompiler.
> - **[fxceless/victory-fork](https://github.com/fxceless/victory-fork)** and the people whose pull requests it carries.
> - **[avatarmanz/VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX)**: the submission line, write
>   guards, relay and much of the speed work this fork starts from.
> - **[codec-d/cool_fox](https://github.com/codec-d/cool_fox)**: the base this fork was taken from.
> - **[DexNom/VIctory](https://github.com/DexNom/VIctory)**: native 1440p output, the FidelityFX path on Series X,
>   ray tracing fixes.
> - **[Belobug/VIctory-Belobug-AMD](https://github.com/Belobug/VIctory-Belobug-AMD)**: the light estimate, renderer
>   ports (constants heap in place, heap records), texture upload order, the frame rate switch; ported commits name
>   their source.
> - **[FQY55kai/ZJOU-VICTORY](https://github.com/FQY55kai/ZJOU-VICTORY)**, **[myokex/victory-amd](https://github.com/myokex/victory-amd)**
>   (with Spexivus, joroyt and tightfall), Joshua Odom, **Geckomacabre** and **cxy0072019-sketch**.
> - **[XCL](https://github.com/ivall/xcl)** (GPL-2.0-only) was read for how the same title behaves under another
>   layer; no code of it is here.
> - **[trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)** and its contributors
>   (superboynick, Blitzball996, LucaruluDev): the F1 settings menu, live 2x-6x frame generation, built-in
>   `victory play`, window/input controls, PS5 pads, the stats panel in every build and the open-water fix. The
>   NVIDIA SDK downloader from that fork is not included.
> - **[sdli1995/dlssg_for_sm86](https://github.com/sdli1995/dlssg_for_sm86)** (MIT) makes DLSS Frame Generation
>   run on RTX 30 and 20; its release is loaded at run time from a folder you supply, and nothing of it is here.
> - NVIDIA Streamline, DLSS and Reflex are NVIDIA's; they are loaded at run time from a folder you supply.
> - Much of this fork's code was written with [Claude Code](https://claude.com/claude-code).

## License

Based on `VIctory_sm86@bb46747`. Code is licensed under GPL-3.0-or-later. The asset policy documents the exception for the format constant table. [License](LICENSE) · [Asset policy](docs/asset-policy.md) · [Upstream README](README.upstream.md)
