# Victory_yf86

[English](README.md) · 简体中文

**面向 Ryzen 9 9950X 和 GeForce RTX 5090 的 VIctory 4K 实测分支。** 重点是进入游戏后的帧时间：在同一存档复测资源刷新、纹理队列和管线等待，并用长会话检查移动、剧情对白和画面。基于 [whiteh4cker-tr/VIctory_sm86](https://github.com/whiteh4cker-tr/VIctory_sm86/tree/bb467471340b29952df0e0e424809327c987d5aa)。上游提供 D3D12 兼容层、DLSS、帧生成、F1 菜单与 DualSense 支持。

## 4K 实测

Windows 11 · Ryzen 9 9950X · RTX 5090 · NVIDIA 621.24 · Series X 配置 · 3840 × 2160 输出 · DLSS Quality · 60 FPS 上限 · 帧生成关闭。下表记录应用提交的帧间隔。P99 越低越好，1% low 越高越好。

| 测试场景 | 版本或配置 | 平均 FPS | 1% low | P99 帧时间 | 长帧 |
|---|---|---:|---:|---:|---:|
| 海岸读档后，约 37 秒 | Quality60，两次 | 33.81 / 36.37 | 4.02 / 4.40 | 62.34 / 55.30 ms | 7 / 8 帧 >100 ms |
| 同一海岸存档，约 36 秒 | 80% 纹理预算、批量刷新、32 ms 管线等待，两次 | **40.08 / 40.32** | **18.88 / 19.60** | **42.09 / 42.66 ms** | **0 / 0 帧 >100 ms** |
| 进世界后 120 秒 | Stable7 参考轮 | 34.24 | 7.30 | 91.8 ms | 31 帧 >100 ms |
| 进世界后 120 秒 | Stable8M，五轮范围 | 35.09–44.41 | 9.88–13.09 | 62.5–79.8 ms | 3–13 帧 >100 ms |
| 38 分钟全屏长测中的 3D 片段 | 纹理队列诊断版，30,993 帧 | 21.93 | 7.29 | 101.2 ms | 314 帧 >100 ms¹ |

¹ 长测按下文的 3D 筛选口径统计；其中 3 帧超过 250 ms，最慢一帧为 711.6 ms。海岸两次复测同时调整了三项参数。Stable8M 五轮进世界前的等待时间相差较大（39.6–170.8 秒），不能从最高帧率单独推算预热收益。

[海岸全部 11 次采样](benchmarks/shore.json) · [预热五轮逐项对照](benchmarks/world-entry.md) · [长测与纹理队列原始统计口径](benchmarks/README.md)

## 这个分支改了什么

| 阶段 | 工作内容 | 验证 |
|---|---|---|
| 4K 配置与 Stable2–6 | 比较纹理预算、同步等待和资源刷新；缩小 CPU 写入与 GPU 回读需要比较的范围，复用音频解码缓冲，记录异常帧的上下文 | 同一海岸存档复测；保留 64 KiB 缓冲配置 |
| Stable7 | 为待处理写入范围建立索引，把 CPU 提交、资源刷新和读回耗时拆开记录 | 已采集实机场景和 120 秒参考样本 |
| Stable8 / 8M | 按首次使用顺序预建主机渲染管线，统计已完成、在途和首次绘制时仍在等待的数量 | 预热轮每次排入 4,112 条；五轮包含顺序采集、开、关、关、开 |
| Stable9 | 记录并重放静态采样器创建顺序，已重放的集合使用独立管线缓存 | RTX 5090 独立探针验证采样行为；游戏内画质及帧率收益待验证，默认关闭 |
| Stable10 | 加入逐帧 CPU 工作分解，以及每 8 秒轮换的列表翻译、刷新并行度、工作线程等待实验 | Windows release 构建及定向测试通过；默认游玩配置不启用轮换 |
| 纹理队列与光照实验 | 连续存储等待中的纹理槽位，移出队列锁后排序；间接光点阵可从 160 × 90 切到 80 × 46 | 队列相关的 48 项测试通过；光照实验默认关闭 |

同路线采集的 **23 个五秒窗口**中，纹理队列锁的累计等待中位数从 **55 降至 30 ms**，峰值从 **605 降至 67 ms**。短路线平均帧率为 21.53 → 21.10 FPS。这个改动的实测收益集中在锁竞争。[逐项结果与筛选方法](benchmarks/README.md)

## 环境与构建

Windows x64、支持 AVX2 的 CPU、支持 Shader Model 6.6 和 mesh shaders 的 D3D12 GPU、SSD。安装 Rust（版本由仓库固定）及 Visual Studio 的「使用 C++ 的桌面开发」和 Windows SDK。4K DLSS 配置需要 RTX 显卡与 NVIDIA Streamline。自行准备合法取得的 Xbox Series v1.0.2.1 标题文件及 SDK。[Streamline 版本](https://github.com/NVIDIA-RTX/Streamline/releases) · [上游 DLSS 配置](docs/dlss.md)

```powershell
git clone https://github.com/yfwang12/Victory_yf86.git
cd Victory_yf86
cargo build --release --locked -p victory
cargo test --release --locked -p victory-gpu --lib descriptor::host::tests::
```

## 运行 4K 配置

把下面两处示例路径换成本机标题文件和 Streamline 的 `bin\x64` 目录。首次可在命令末尾加 `-CheckOnly` 检查路径。

```powershell
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64'
```

脚本启用 4K 输出、DLSS Quality、80% 纹理预算和 32 ms 管线等待。默认将配置、日志、缓存和存档放在 `%LOCALAPPDATA%\Victory_yf86` 下。启动前会备份该目录中已有的标题存档。可用 `-State` 指定独立测试目录。

## 当前进度 · 2026-11-29

38 分钟全屏长测已完成。另一次旧存档剧情测试中，中文字幕连续推进，录到了声音。高速移动时的白屏、局部色块和对白中断仍需在同一路段复测，持续 30 FPS 仍是目标。[后期各轮记录](benchmarks/late-runs.json)

## Contributors

本分支基于 [whiteh4cker-tr/VIctory_sm86](https://github.com/whiteh4cker-tr/VIctory_sm86)。以下保留 sm86 的[原文署名](https://github.com/whiteh4cker-tr/VIctory_sm86/blob/cbd01d5dfd4090d62e2522f3eadb4ee75ade54c9/README.md#credits)及各自的贡献说明。[查看 sm86 提交贡献者](https://github.com/whiteh4cker-tr/VIctory_sm86/graphs/contributors)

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

## 来源与许可

本分支从 `VIctory_sm86@bb46747` 开始；原作者、贡献者及各项移植工作的署名保存在[上游 README](README.upstream.md#credits)。代码沿用 GPL-3.0-or-later，格式常量表的例外见[资源说明](docs/asset-policy.md)。[许可证](LICENSE)
