# Victory_yf86

[English](README.md) · 简体中文

> [!IMPORTANT]
> **全新基于 Foxhound 的继任项目上线（`foxhound-fps-boost`）**：欢迎前往 [**yfwang12/foxhound-fps-boost**](https://github.com/yfwang12/foxhound-fps-boost)（[**在线交互图表展示页**](https://yfwang12.github.io/foxhound-fps-boost/)）！新仓库基于上游 Foxhound `v0.8.3.3`，在 **100% 保留 Foxhound 原版着色器与光影画质（0 字节差异）** 的前提下，完整移植了本分支的 CPU 提交、内存写监控、D3D12 屏障/别名与真实 FFT 卷积音频优化，并修复 4K DLSS 底部乱码、FG 2× 计数与并发保护闪退。**4K DLSS Quality + FG 2×** 实测中位原生帧率从 **`25.0 → 34.0 FPS`**（FG 输出 **`50.0 → 68.0 FPS`**、峰值 **`102 FPS`**），`>50 ms` 卡顿暴降 **`90.8%`**、拷贝带宽降 **`83.7%`**，16 分钟连续游玩 **0 崩溃**。

**面向 Ryzen 9 9950X 与 GeForce RTX 5090 的 VIctory 实测优化分支。** 截至 **Wave-22（Indoor-V3）**，本分支在原 4K 帧时间与管线预热优化基础上，新增了真实 `chad.dll` 分区 FFT 卷积音频 DSP、室内光照/深度/反射修正、零拷贝可转换 `R9G9B9E5` 格式别名、128 字节展开 AVX2 容错拷贝、Enhanced Barrier 分类过滤，以及围绕 **2K 原生（`2560 × 1440`）+ DLSS（不开帧生成）冲击全流程稳定 60 FPS** 的 22 轮 CPU 提交、写监控与描述符堆深度优化。基于 [whiteh4cker-tr/VIctory_sm86](https://github.com/whiteh4cker-tr/VIctory_sm86/tree/bb467471340b29952df0e0e424809327c987d5aa)。上游提供 D3D12 兼容层、DLSS、帧生成、F1 菜单与 DualSense 支持。

## 最新进展 · 2026-12-02 Wave-22（Indoor-V3）2K + DLSS 实测与 60 FPS 冲刺

在 Ryzen 9 9950X + RTX 5090、**2K 原生输出（`2560 × 1440`，`VICTORY_NATIVE_1440P=1`）、DLSS 开启、关闭帧生成、60 FPS 上限**下，Wave-22 取得以下关键成果：

- **2K + DLSS Performance（`1280 × 720 → 2560 × 1440`）创下稳态新高**：中位帧率达 **`47.47 FPS`**（`21.07 ms/帧`），`f ≥ 3000` 平均 `43.90 FPS`、1% low `16.27 FPS`，**画面 100% 无瑕疵**，距 60 FPS（`16.67 ms`）仅差约 `4.4 ms` CPU 耗时。
- **2K + DLSS Quality（`1706 × 960 → 2560 × 1440`）提交线程 `preparing` 首次压进 `< 16.67 ms`**：`preparing` 降至 **`15.4–16.3 ms/帧`**（画面 100% 无瑕疵），暴露出 RTX 5090 的 GPU 管线气泡瓶颈——**报告 94–97% 忙碌但功耗仅 ~257 W（不足 575 W TDP 的 45%）**。
- **音频 DSP 真实卷积默认启用**：实现匹配 Xbox Scarlett `chad.dll` 硬件 IR 布局（`0xFFFF_ACE1` 尾块）的补零基-2 实数 FFT/逆 FFT 分区卷积器，零附加延迟恢复室内混响及场景电视/收音机/手机扬声器声学效果。

### Wave 18–22 2K + DLSS 性能演进

以下数据来自同一海边露台存档副本的 3,400 帧自动化压测（`test_indoor.py`，呈现状态 `0x087A0001` / `142213121`，全部零崩溃、零闪烁），并通过人工复核第 `2400`、`2640`、`3360` 帧截图确认画质。

| 批次 | 配置与渲染分辨率 | `f ≥ 2400` 均 / 中位 / P95 | `f ≥ 3000` 均 / 中位 / P95 | 1% low（`f ≥ 3000`） | RTX 5090 稳态利用率 / 功耗 | 截图核验 |
|---|---|---:|---:|---:|---:|---|
| `W18-Qual` | 2K DLSS Quality（`1706 × 960`） | 40.47 / 41.97 FPS（`23.82 ms`）/ 32.93 ms | —（2,643 帧） | 15.45 FPS（`f ≥ 2400`） | ~75% 宿主 / 202 W | 完美无瑕 |
| `W20-Qual` | 2K DLSS Quality（`1706 × 960`） | 37.97 / 39.71 FPS（`25.18 ms`）/ 37.17 ms | 37.91 / 40.19 FPS（`24.88 ms`）/ 37.93 ms | 15.61 FPS | 98% / 254 W | 完美无瑕 |
| `W21-Qual` | 2K DLSS Quality（`1706 × 960`） | 38.28 / 40.75 FPS（`24.54 ms`）/ 38.36 ms | 38.94 / 41.53 FPS（`24.08 ms`）/ 38.80 ms | 10.23 FPS | 98% / 256 W | 完美无瑕 |
| `W22-Qual` | 2K DLSS Quality（`1706 × 960`） | 39.21 / 40.32 FPS（`24.80 ms`）/ 38.48 ms | 38.46 / 40.10 FPS（`24.94 ms`）/ 40.55 ms | 13.60 FPS | 98% / 257 W | 完美无瑕 |
| **`W22-Perf`** | **2K DLSS Perf（`1280 × 720`）** | **44.58 / 47.20 FPS（`21.19 ms`）/ 31.72 ms** | **43.90 / 47.47 FPS（`21.07 ms`）/ 32.58 ms** | **16.27 FPS** | **99% smi / 68–81% 宿主 / 215 W** | **完美无瑕** |
| `W22-Perf-HOT35` | 2K DLSS Perf + `GUARD_HOT=35` | 38.82 / 40.41 FPS（`24.75 ms`）/ 31.70 ms | 38.78 / 40.54 FPS（`24.67 ms`）/ 32.41 ms | 15.28 FPS | 99% / 207 W | 弃用（`-6.9 FPS`） |

**2K DLSS 分辨率与画质结论**：2K 原生（`1.0`）、2K DLSS Quality（`1706 × 960`，`2/3`）和 2K DLSS Performance（`1280 × 720`，`0.5`）均 **100% 无瑕疵**。将 `Mode::Balanced` 的 `title_ffx_mode` 映射为 `1` 后已消除天空水平条纹，但游戏渲染器在非 `{1.0, 2/3, 0.5}` 缩放比例（`0.575–0.60`）下仍会产生暗墙白色棋盘格异常；2K 游玩推荐使用 **DLSS Performance** 或 **DLSS Quality**。

**下一阶段（Wave-23+ 全流程稳定 60 FPS 四大支柱）**：
1. **拆解 GPU 管线气泡（`GPU 15 / 24.5 ms → 9 / 13 ms`）**：用原生 D3D12 Enhanced Barriers（`ID3D12GraphicsCommandList7::Barrier`）取代 752 次退化的全局遗留 `UAV(None)` 整卡清空，合并 219 次间接裁剪与 547 次 Hash/Compare 小 Dispatch，压实 5.6K–11.2K 次 `card_steps` 填充，并评估还原独立 Host Async Compute 队列。
2. **`victory-list-0..7` 录制线程开销砍半（`139 ms → < 65 ms`）**：引入 64 分片共享 L2 CPU 描述符缓存、线程私有 `HostHeap::dynamic` Slab 批量分配、脏位图增量 `victory-aside` 扫描，并补齐剩余 2 条热点写点解码。
3. **压低 `victory-submit` 串行关键路径（`19–21 ms → ≤ 11–12 ms`）**：根治 `copy_mapped` 内核缺页，以 `MEM_WRITE_WATCH` 替代热块 `PAGE_READONLY` 的 `VirtualProtect`（消除 `4.3–4.9 ms` 32 核 TLB shootdown），消除 `run_deferred` 中途提前 flush。
4. **全流程稳态与多场景验证（`P95 32.6 ms → ≤ 18 ms`）**：`ListViews` 分片渐进淘汰、高 draw 尖峰自适应 `VICTORY_TEXTURE_STAGE_MS`，并扩展至驾驶、城区高密度 NPC、战斗与室内外切换验收。

[Wave-22 完整总结与 60 FPS 路线图](docs/wave22-summary.zh-CN.md) · [English Summary & Roadmap](docs/wave22-summary.md) · [Wave 16–22 基准原始 JSON](benchmarks/wave22-2k-dlss.json)

## 早期实测 · 2026-11-29 Adapt 4K 实际游玩

玩家在 **Ryzen 9 9950X 和 RTX 5090** 上反馈，这版已经可以实际游玩。**4K 输出、DLSS Quality、关闭帧生成、60 FPS 上限**下，从 19:27:49 进入世界到 19:47:25 最后一批呈现采样，共 **19 分 36 秒，平均 26.39 FPS**。随后日志记录了关闭窗口和游戏挂起。

| 统计区间 | 平均 FPS | 1% low FPS | P99 帧时间 |
|---|---:|---:|---:|
| Adapt · 进世界后全程（19 分 36 秒，30,973 个帧间隔） | **26.39** | **8.73** | 92.40 ms |
| Adapt · 跳过进世界后的前 60 秒 | 26.42 | 8.66 | 92.75 ms |
| Adapt · 最后 5 分钟 | 25.05 | 6.23 | 112.03 ms |
| 早前的 Stable8M · 跳过进世界后的前 60 秒 | 19.91 | 4.12 | 169.24 ms |

后段仍有明显掉帧。Adapt 全程有 167 个帧间隔超过 100 ms，**其中 150 个集中在最后五分钟**。两次游玩的路线和时长不同。表中帧率按应用成功呈现的帧间隔计算，进世界后出现的菜单或转场也计入统计。时间为 UTC+8。[两局实测数据](benchmarks/adapt-session.json) · [帧率计算脚本](benchmarks/summarize-world-session.py)

## 实际游玩进度与分场景帧率 · 2026-11-29

**目前核实到的具名存档是「垂钓」。** 手动存档和自动存档都显示这个名称。读手动档后，角色站在海边住宅的露台上，随后实测绕过房子，步行到住宅街边，画面中能看到人物、HUD 和小地图。「垂钓」通关以及更后面的具名任务还没有本分支的完成记录。

### 从序幕到海边住宅

以下数据来自 9950X / RTX 5090，**4K 输出、DLSS Quality、关闭帧生成**。每行用画面采样定位场景，再从日志中抽出对应的可见帧间隔。剧情和步行录像使用了诊断版的紧凑光照点阵，游泳录像使用纹理队列诊断版。这些片段来自多次读档。

| 存档或路线 | 实际画面与表现 | 采样时长 | 平均 FPS | 1% low FPS |
|---|---|---:|---:|---:|
| 「序幕」旧档 · 水边对话 | 角色站在水边，双方轮流说话，多句中文字幕跟随说话人切换，同期音轨有声音。 | 18.0 秒 | **25.89** | 6.88 |
| 同次剧情 · 露西亚室内对话 | 转场后镜头在露西亚和对话者之间切换，多个近景和台词能连续播放。 | 62.2 秒 | **36.42** | 10.51 |
| 同次剧情 · 渔船 | 大桥镜头之后，两名男子出现在小船上。镜头在船上人物与开阔水面之间切换。 | 29.6 秒 | **26.07** | 7.40 |
| 「垂钓」存档 · 露台走到住宅街 | 白衣角色从海边住宅出发，绕过房屋侧墙，步行到街口。视野打开后仍有明显顿挫。 | 95.5 秒 | **16.86** | 5.76 |
| 同次步行 · 街边视角 | 角色站在路边，能看到街道、树木和停着的车。这是上一行最后约 15 秒的子样本。 | 15.2 秒 | **16.76** | 5.67 |
| 海滨长测 · 码头附近游泳 | 角色在码头桩柱附近游泳，转动视角时可以看到岸线、栈桥和水面。 | 108.6 秒 | **24.65** | 6.64 |

**38 分钟全屏长测**中，可计入 3D 游玩的部分为 23 分 33 秒，**平均 21.93 FPS，1% low 7.29 FPS**。部分采样画面的暗部出现过局部红色方块。这条路线还没有确切复现玩家在高速移动时遇到的整屏白屏。下文的 **40.08 / 40.32 FPS** 来自两次短时间海岸存档测试。

### 枪战、飞机降落和驾车

| 场景 | 实际表现 | 数据范围 |
|---|---|---|
| 下船后救队友的枪战 | 玩家指出这场枪战容易复现卡顿。早期战斗日志中有个采样区间为 **15.7 FPS**，每帧花在资源复制上的时间为 **28.7 ms**。 | 该日志区间缺少同步任务标记。海岸短测在枪战前结束，救援任务全程均帧仍待单测。 |
| 飞机接近地面并降落 · Stable64 | 降落前约 15 秒、520 帧，平均 **34.19 FPS**；降落时约 37 秒、624 帧，平均降到 **16.69 FPS**。1% low 从 **11.13 降至 3.90 FPS**。 | 玩家当场指出降落时间。P99 从 61.11 升至 100.91 ms。前后两个采样点待编译管线都是 0，CPU 准备时间从每帧 20.7 升至 46.1 ms。 |
| 开车或高速移动 | 早期车程中曾降到**约 7 FPS**，伴随声音断续。玩家也反馈过高速移动时画面闪白或台词中断。 | 后续街边录像确认了步行进入街区的表现。持续高速行驶的均帧、夜间驾车的表现仍待单独验证。 |

<details>
<summary>各场景对应的录像帧号与计算口径</summary>

三段剧情对应 `mission-visual` 的第 1581–2046、2170–4433、5270–6045 帧。住宅步行路线和街边子样本对应 `road-manual` 的第 1748–3358、3105–3358 帧。游泳片段对应 `soak` 的第 55304–57980 帧。采样时长取该范围内已记录的可见帧间隔之和。1% low 先取最慢 1% 帧间隔的均值，再换算为 FPS。[整次测试数据](benchmarks/late-runs.json) · [长测筛选方法](benchmarks/README.md)

</details>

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
| Stable7–10 与纹理队列 | 建立待处理写入范围索引、按首次使用顺序预建主机管线、静态采样器重放、逐帧 CPU 分解、无锁排序纹理队列及可选 80 × 46 紧凑光照点阵 | 5 轮进世界预热对照、RTX 5090 探针、48 项队列测试，23 窗口队列锁中位数 `55 → 30 ms`、峰值 `605 → 67 ms` |
| 室内渲染与诊断（Indoor-V2/V3） | 区分只读深度/模板测试与真实写入（`writes_dsv`）、材质深度内联同步（`VICTORY_INLINE_MATERIAL_DEPTH`）、同资源自复制保护、屏幕空间反射上限（`VICTORY_SCREEN_REFLECTION_CAP=2`）、陈旧瓦片高光/GI 清理（`VICTORY_CLEAR_STALE_SPECULAR`）及场景/显示输出读回诊断 | 深度/自复制/显示/环境专项回归通过；衣柜地板灰度中位数 `149.35 → 105.55`；2K DLSS Quality/Perf 均 100% 无瑕 |
| 音频 DSP（`chad.dll`）与 HLE | 实现匹配 Xbox Scarlett `chad.dll` 硬件 IR 布局（`0xFFFF_ACE1` 尾块）的补零基-2 实数 FFT/逆 FFT 分区卷积器，新增 `VICTORY_AUDIO_TRACE`、`VICTORY_SKIP_BINK` 与 `xmem::soft_read` 批量读 | FFT/卷积单元测试通过；默认启用（`VICTORY_DSP_MODE=convolve`） |
| GPU 别名、AVX2 拷贝与屏障分类 | 零拷贝可转换 `R9G9B9E5` 别名 SRV（`CreateCommittedResource3`）、128 字节展开 AVX2 容错拷贝（`safecopy.rs`）、Enhanced Barrier 分类过滤（`VICTORY_ENHANCED_BARRIER_FILTER`）及 Resizable BAR / WC 上传路径 | 可转换别名、AVX2 跨页缺页及屏障分类单元测试通过 |
| Wave 17–22 CPU 与描述符优化 | 无锁 `OPEN_DONE` 位图（写保护提速 42%）、`VICTORY_WRITE_SITES` 写点预检补丁（VEH 缺页 `-78%`）、`VIEW_REGION` 缓存 + `watch::published`（纹理刷新 `12.7 → 1.1–1.6 ms`）、砍除 ~21K/帧动态 CBV 冗余双生 SRV、`Deferred::refreshed` 按 shadow 合并（`-73%`）、无分配 `stale_runs_cached`、`view_home_alt`、`mirror_with_copy`、无锁 `wide_each` 与后台 `sync_record` 重叠 | 全量单元测试与资源策略检查通过；2K DLSS Quality `preparing` 首次 `< 16.67 ms`（`15.4–16.3 ms`）；2K DLSS Performance 3,400 帧稳态中位达 **47.47 FPS** |

## 环境与构建

Windows x64、支持 AVX2 的 CPU、支持 Shader Model 6.6 和 mesh shaders 的 D3D12 GPU、SSD。安装 Rust（版本由仓库固定）及 Visual Studio 的「使用 C++ 的桌面开发」和 Windows SDK。DLSS 配置需要 RTX 显卡与 NVIDIA Streamline。自行准备合法取得的 Xbox Series v1.0.2.1 标题文件及 SDK。[Streamline 版本](https://github.com/NVIDIA-RTX/Streamline/releases) · [上游 DLSS 配置](docs/dlss.md)

```powershell
git clone https://github.com/yfwang12/Victory_yf86.git
cd Victory_yf86
cargo build --release --locked -p victory
cargo test --release --locked -p victory-gpu --lib -- --test-threads=1
cargo test --release --locked -p victory-hle --lib modules::dsp::
cargo xtask policy
```

## 运行配置

把下面示例路径换成本机标题文件和 Streamline 的 `bin\x64` 目录。首次可在命令末尾加 `-CheckOnly` 检查路径。

### Wave-22 2K + DLSS（Indoor-V3 预设）

```powershell
# 2K 原生（2560×1440）+ DLSS Performance（1280×720 → 1440p，Wave-22 稳态中位 47.5 FPS，100% 无瑕）
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64' -Res 1440 -Dlss performance -V3Adapt

# 2K 原生 + DLSS Quality（1706×960 → 1440p，100% 无瑕）
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64' -Res 1440 -Dlss quality -V3Adapt
```

`-V3Adapt` 会启用 Wave-22 Indoor-V3 渲染与 CPU 优化参数，并在本机 `<State>\cache\write-sites.txt` 中自动学习和应用写点预检补丁。

### 4K Quality 默认配置

```powershell
.\scripts\play-yf86.ps1 -Title 'E:\Games\MyTitle\game_scarlett_master.exe' -Streamline 'E:\SDK\Streamline\bin\x64'
```

脚本默认启用 4K 输出、DLSS Quality、80% 纹理预算和 32 ms 管线等待，将配置、日志、缓存和存档放在 `%LOCALAPPDATA%\Victory_yf86` 下，启动前自动备份已有标题存档。可用 `-State` 指定独立测试目录。

### 沿用已有的 Stable64V8M 安装

编译 release 版本后，把已有运行目录（内含 `Frametime\Stable64V8M`、`Streamline` 和 `Saves`）传给 Adapt 启动器即可沿用原存档与缓存。在命令末尾加 `-Check` 可以先核对路径和参数。

```powershell
# Wave-22 2K + DLSS Performance（Indoor-V3）
.\SM86-Adapt-Quality\Start-Indoor-V3-2K.cmd -RuntimeDir "E:\sm86-5090" -GameExe "E:\Games\MyTitle\game_scarlett_master.exe"

# Wave-22 4K + DLSS Quality（Indoor-V3，含室内反射上限）
.\SM86-Adapt-Quality\Start-Indoor-V3-4K.cmd -RuntimeDir "E:\sm86-5090" -GameExe "E:\Games\MyTitle\game_scarlett_master.exe"

# 原 4K Adapt 启动器
.\SM86-Adapt-Quality\Start-SM86-Adapt.cmd -RuntimeDir "E:\sm86-5090" -GameExe "E:\Games\MyTitle\game_scarlett_master.exe"
```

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
