# Victory_yf86

English · [简体中文](README.zh-CN.md)

Victory_yf86 is a Windows fork of VIctory focused on frame pacing during gameplay. It includes a 4K preset tested on a Ryzen 9 9950X and GeForce RTX 5090, changes to the texture queue and pipeline cache, and frame-time measurements from short save-point runs and a 38-minute session. The D3D12 compatibility layer, DLSS, frame generation, F1 menu and DualSense support come from [VIctory_sm86 and its upstream projects](https://github.com/whiteh4cker-tr/VIctory_sm86/tree/bb467471340b29952df0e0e424809327c987d5aa).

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

## Gameplay status · November 29, 2026

The 38-minute fullscreen test reached the street section. In a separate story test using an older save, consecutive Chinese subtitles advanced and the capture contained audio. White flashes, local color artifacts and dialogue interruptions during fast movement still need repeat runs on the same route. Sustained 30 FPS remains a target for this build. [Session data](benchmarks/late-runs.json)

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
