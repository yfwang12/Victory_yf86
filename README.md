# Victory_yf86

English · [简体中文](README.zh-CN.md)

Victory_yf86 is a Windows fork of VIctory focused on frame pacing during gameplay. It includes a 4K preset tested on a Ryzen 9 9950X and GeForce RTX 5090, changes to the texture queue and pipeline cache, and frame-time measurements from short save-point runs and a 38-minute session. The D3D12 compatibility layer, DLSS, frame generation, F1 menu and DualSense support come from [VIctory_sm86 and its upstream projects](https://github.com/whiteh4cker-tr/VIctory_sm86/tree/bb467471340b29952df0e0e424809327c987d5aa).

## Adapt gameplay test · November 29, 2026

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

**Earlier local adaptation test (19:02–19:12, UTC+8).** On the same 92-second input route, the median FPS reported by the renderer across five-second log windows was 20.7 for Stable8M (11 windows), 18.9 for the first adaptation (11), and 24.1 for the next candidate (12). All three runs recorded zero visible present samples. These are local development measurements; the later foreground Adapt session above provides visible frame intervals.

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
| Stable7 | Indexed pending write ranges and recorded CPU submission, resource refresh and readback time separately. | Captured gameplay timings and a 120-second reference run. |
| Stable8 / 8M | Prebuilt host pipelines in first-use order and counted which were ready or still pending at first draw. | Each prewarm run queued 4,112 pipelines. The five runs recorded first-use order, then tested prewarm on, off, off and on. |
| Stable9 | Recorded and replayed static sampler creation order, with a separate pipeline cache for replayed sets. | A standalone RTX 5090 probe verified sampling behavior. Replay is off by default pending in-game image and performance checks. |
| Stable10 | Added per-frame CPU timings and eight-second trials for command-list translation, refresh parallelism and worker wait time. | Windows release build and targeted tests passed. Trials are opt-in. |
| Texture queue and lighting | Stored pending texture slots contiguously and moved sorting outside the queue lock. Added an optional 80 × 46 indirect-light sampling grid alongside the default 160 × 90 grid. | All 48 targeted queue tests passed. The smaller lighting grid is off by default. |

On the same short route, each build recorded **23 five-second windows**. Median cumulative queue-lock wait per window fell from **55 to 30 ms**, and the maximum fell from **605 to 67 ms**. Average frame rate was 21.53 FPS on the baseline and 21.10 FPS on the candidate. [Benchmark data](benchmarks/late-runs.json)

## Requirements and build

Use 64-bit Windows, an AVX2-capable CPU, a Direct3D 12 GPU with Shader Model 6.6 and mesh shader support, and an SSD. Install Rust and the Visual Studio **Desktop development with C++** workload with the Windows SDK. The repository pins the Rust toolchain. Supply your own lawfully obtained Xbox Series v1.0.2.1 title files. The DLSS preset also requires an RTX GPU and NVIDIA Streamline. [Streamline releases](https://github.com/NVIDIA-RTX/Streamline/releases) · [DLSS setup](docs/dlss.md)

```powershell
git clone https://github.com/yfwang12/Victory_yf86.git
cd Victory_yf86
cargo build --release --locked -p victory
cargo test --release --locked -p victory-gpu --lib descriptor::host::tests::
```

## Run the 4K preset

Replace the example paths with the title executable and the Streamline SDK's `bin\x64` directory. Add `-CheckOnly` to verify both paths before launching.

```powershell
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64'
```

The launcher selects 4K output, DLSS Quality, an 80% texture budget and a 32 ms pipeline wait. It keeps settings, logs, caches and saves under `%LOCALAPPDATA%\Victory_yf86` and backs up existing title saves there before launch. Use `-State` to select a separate test directory.

### Reuse an existing Stable64V8M installation

After building the release binary, pass the existing runtime directory (containing `Frametime\Stable64V8M`, `Streamline` and `Saves`) to the Adapt launcher. It imports the saved menu settings, seeds the pipeline cache, backs up the saves and writes session logs to `SM86-Adapt-Quality\profile\logs`. This is the launcher configuration used for the session above. Add `-Check` to print the resolved paths before playing.

```powershell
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
