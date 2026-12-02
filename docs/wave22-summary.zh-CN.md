# Wave-22（Indoor-V3）阶段总结与全流程 60 FPS 突破路线图

[English](wave22-summary.md) · 简体中文

- **记录日期**：2026-12-02
- **基准硬件**：AMD Ryzen 9 9950X（16C/32T，双 8 核 CCD）+ NVIDIA GeForce RTX 5090（32 GB GDDR7，575–600 W TDP，Resizable BAR）
- **核心目标**：在 **2K 原生输出（`2560 × 1440`，`VICTORY_NATIVE_1440P=1`）+ DLSS 开启（关闭帧生成）** 下实现**全流程稳定实际帧 60 FPS（≤ 16.67 ms/帧）**，同时保持光照接近原生，无崩溃、无闪烁、无白块/条纹等画质异常。
- **截至 Wave-22 最新实测进展**：
  - **2K + DLSS Performance（`1280 × 720 → 2560 × 1440`）**：稳态中位帧率创下 **`47.47 FPS`**（`21.07 ms/帧`，`f ≥ 3000` 平均 `43.90 FPS`、1% low `16.27 FPS`），**画面 100% 无瑕疵**，距 60 FPS 仅差约 `4.4 ms` CPU 耗时。
  - **2K + DLSS Quality（`1706 × 960 → 2560 × 1440`）**：提交线程 `preparing` 首次压进 **`15.4–16.3 ms`**（`< 16.67 ms`），明确暴露 RTX 5090 的 GPU 管线气泡瓶颈（94–97% 忙碌但功耗仅 ~257 W，不足 575 W TDP 的 45%），**画面 100% 无瑕疵**。
- **原始结构化测量数据**：[benchmarks/wave22-2k-dlss.json](../benchmarks/wave22-2k-dlss.json)

---

## 一、自 SM86 Adapt（`86a9d9d`）至 Wave-22 的核心代码改动

共涉及 38 个源码文件（`+11,278 / -1,634` 行），覆盖五大方向：

### 1. 室内渲染、光照修正与阶段诊断
- **精确深度/模板写入判定（`crates/victory-gpu/src/pipeline/host.rs`）**：新增 `writes_dsv`，将只做深度/模板测试的管线与真正写入 DSV 的管线区分开，避免只读绘制误记写入。
- **材质深度内联同步与同资源自复制保护（`draw.rs`、`host.rs`、`list.rs`）**：通过 `VICTORY_INLINE_MATERIAL_DEPTH=1` 在材质生产者（`f0c91b4d2578f5bf`）写入后、计算消费者（`2cc4c197ee29e291`）读取前完成同步；整资源自复制保留源上传并维持上一真实写入者状态。
- **室内反射抑制与陈旧瓦片高光/GI 清理（`ambient.rs`、`indirect.rs`）**：
  - 新增已解析屏幕空间反射上限（`VICTORY_SCREEN_REFLECTION_CAP=2`），在 4K 室内衣柜固定机位测试中将地板灰度中位数从 `149.35` 降至 `105.55`，恢复眼部虹膜与鱼缸内细节；
  - 新增 `VICTORY_CLEAR_STALE_SPECULAR=1`，在间接分块 GI/高光计算前按命令列表清零未写入的全分辨率 UAV 目标（`R11G11B10_FLOAT`、压缩 `R9G9B9E5` / `R32_UINT`、`R16G16B16A16_FLOAT`），防止未活跃瓦片残留旧场景辐亮度；
  - 修正环境反射深度 SRV 的场景分辨率与浮点平面匹配。
- **场景与显示输出读回诊断（`capture/scene.rs`、`capture/scene/display.rs`）**：支持按帧采集场景浮点色、10 位合成与 8 位显示输出（`VICTORY_SCENE_TRACE`、`VICTORY_EXPOSURE_TRACE`）。

### 2. 音频 DSP（`chad.dll`）真实分区 FFT 卷积与 HLE 改进
- **真实频域分区卷积（`crates/victory-hle/src/modules/dsp.rs`）**：实现匹配 Xbox Scarlett `chad.dll` 硬件 IR 格式（预变换 `2F` 点分区 + `0xFFFF_ACE1` 调度尾块）的补零基-2 实数 FFT/逆 FFT 分区卷积器，零附加延迟恢复室内混响及电视/收音机/手机等场景扬声器声学效果；默认开启（`VICTORY_DSP_MODE=convolve`，可用 `passthrough` 或 `off` 覆盖）。
- **APU / Bink / Media 诊断与 XMem 批量读（`apu.rs`、`audio.rs`、`bink.rs`、`media.rs`、`xmem.rs`）**：新增 `VICTORY_AUDIO_TRACE=1`、`VICTORY_SKIP_BINK=1`，优化 `xmem::soft_read` 批量视图拷贝。

### 3. GPU 零拷贝格式别名、AVX2 安全拷贝、屏障分类与 Resizable BAR
- **零拷贝可转换 `R9G9B9E5` 别名（`resource.rs`）**：利用 `ID3D12Device10::CreateCommittedResource3` 为 `R32_UINT`/`R32_TYPELESS` 资源声明 `DXGI_FORMAT_R9G9B9E5_SHAREDEXP` 可转换格式（`VICTORY_CASTABLE_ALIAS`），使单子资源 placed `R9G9B9E5` 视图免暂存拷贝直接采样；遇到同一绘制同时绑定 UAV 与 SRV 时自动降级。
- **128 字节展开 AVX2 容错拷贝（`safecopy.rs`）**：使用无栈叶函数 AVX2 拷贝（128B/32B/8B/1B 尾部），支持跨页边界缺页时的 VEH 安全回退。
- **Enhanced Barrier 分组分类与去重（`list.rs`、`indirect.rs`、`indirect/batch.rs`）**：检查游戏 `D3D12_BARRIER_GROUP` 数组（`VICTORY_ENHANCED_BARRIER_FILTER`），过滤纯无冲突屏障，通过 `uav_dirty` 合并冗余全局 `UAV(None)` 停顿，并按帧统计高频屏障模式。
- **Write-Combining / Resizable BAR 上传通道（`shadow.rs`、`host/send.rs`）**：新增 `VICTORY_WC_BAR`、`VICTORY_SEND_BAR`、`VICTORY_WINDOWS_BAR_MB` 与 `plan_copy` 打包布局。

### 4. CPU 提交链、写监控、描述符堆与多线程优化（Wave-1 ~ Wave-22）
- **Wave-17（写保护/缺页热点 + 描述符/堆扫描）**：
  - `watch.rs` 新增无锁原子位图 `OPEN_DONE` 与线程本地 `LAST_RETRY`，消除 VEH 写缺页与自旋中的 ~486 次/帧 `VirtualQuery`（`changing protections 8.7–9.2 → 5.0–5.4 ms`，提速约 42%；全线程 `waits for guards 13.35 → 8.33–10.50 ms`）。
  - `MAX_BRIDGE` 回调为 `4`；`titlewrite.rs` 为无缺页 `memcpy`/`memmove`/`memset` 增设 `MOST_COPY = 256`。
  - `draw.rs` 的 `HeapRanges` 增设 1-bit/slot 稠密位图（`HEAP_ROUND = 32`），每槽位 QPC 计时改为默认关闭（`VICTORY_BIND_SLOT_TIMERS=1` 才开）；`ListViews::CACHE_SLOTS` 翻倍（`131072 → 262144`）。
- **Wave-18（多线程重叠与 DLSS Balanced 比例对齐）**：
  - `shadow.rs` 重写 `wide_each` 为无锁 `(in_flight << 1) | closed` 协议，提高并行切分阈值（`LONG: 128 KiB → 1 MiB`，`PART: 64 KiB → 256 KiB`）。
  - `host.rs` / `host/send.rs` 通过 `Own::record_with_pass` 将 `sync_record` 重叠到后台线程（`copies in the card's memory 2.8 → 2.2 ms`）。
  - `host/card_steps.rs` 新增按 `(watch::changes(), frame >> 3)` 缓存的 `MAPPED_CACHE`（`holders_ms 0.732 → 0.537 ms`）。
  - `streamline/plan.rs` 将 `Mode::Balanced` 比例设为 `0.5802`（1440p 下精确对应 `1485 × 835`）并打印 `tex_sizes`。
- **Wave-19（写点预检补丁 + 写监控区段缓存 + 2K DLSS 画质定性）**：
  - 启用 `VICTORY_WRITE_SITES` 写点预检补丁，将游戏线程无意义 VEH 写缺页从 **240 万次/run 降至 53.2 万次（-78%）**。
  - `AHEAD_GAP` 从 `256 KiB` 恢复为 `2 MiB`（`GetWriteWatch` 系统调用 `408 → 283–309 次/帧`），新增 `WatchClass::View` / `VIEW_REGION` 区段缓存。
  - `native_1440p.rs` 验证将 `Mode::Balanced` 的 `title_ffx_mode` 改为 `1` 消除天空水平条纹（见第二节）。
- **Wave-20（预取批量化 + 提交线程卸载 + 并行拷贝调优）**：
  - 新增 `watch::unchanged_since`，将 `front_due` 批量并入 `ask_once_with_views`；将 `Own::list` 重置移出 `victory-submit` 关键路径；`shadow.rs` `base_threads` 调为 `clamp(2, 8)`、`LONG = 4 MiB`（`moves 12.97 → 9.72 ms`）；新增 `make_twinned_with_copy`。
- **Wave-21（修复 12.7 ms 软视图 `VirtualQuery` 瓶颈 + 砍除 ~21,000 次/帧动态 CBV 冗余双生 SRV）**：
  - 公开 2 ns 原子位图 `watch::published`，并在 `watch_region_class` 将 `info.State != MEM_COMMIT` 的软视图区间缓存为 `VIEW_REGION`：**`texture refreshes` 从 `12.7 ms` 降至 `1.1–1.6 ms`（提速近 9×）**，`GUARDS` 等待 `1.3 → 0.3 ms`。
  - 依据 `victory-shader/src/emit/lower.rs` 严格证明动态表槽位 CBV 永不访问 `raw_twin`，跳过 ~21,000 次/帧冗余 SRV 创建、`CopyDescriptors` 与 `GetGPUVirtualAddress()`，并缓存 `(scratch_start, scratch_step)` 消除 ~15,000 次/帧 TLS 借用。
- **Wave-22（Deferred 按 Shadow 合并 + 无分配脏页扫描 + Buffer SRV/UAV 快路径）**：
  - `Deferred::refreshed` 改为按 `shadow_ptr` 原地合并 `(min_from, max_to)`，每帧 `refreshes` 次数从 **32,065 → 8,713（-73%）**，`run_deferred 2.55 → 1.74 ms`。
  - 新增无分配 `watch::stale_runs_cached`（单次 `JOURNAL.read()` 锁直算 4 KiB 脏页区段）与 `Shadow::desc_info: OnceLock<(u64, bool)>`（消除每次 buffer UAV miss 的 2 次 COM `GetDesc()`）。
  - 新增 `view_home_alt(&Shadow)`（消除 10,877 次/帧 `Arc::clone/drop`）、跳过 ~10,700 次/帧无用 `GetGPUVirtualAddress()` 与非 staging 视图创建、新增 `HostHeap::mirror_with_copy` 并将 `device_removed()` 移出 256 槽循环。
  - **实测效果**：`victory-list` `bind_tables 79.4 → 71.6–73.2 ms`，`lists' steps 9.6 → 5.8 ms`，2K DLSS Quality 下 `preparing` 首次压进 **`15.4–16.3 ms`**（`< 16.67 ms`），**2K DLSS Performance 达到 `47.47 FPS` 中位帧率新高**。

---

## 二、2K 原生（`2560 × 1440`）+ DLSS 画质定性结论

通过对 7 组以上对照批次的 `frame-2400` / `frame-2640` / `frame-3360` 截图人工核验，明确了 2K 下各 DLSS 档位的画质表现：

| 渲染分辨率 | 缩放比例 | `title_ffx_mode` | DLSS 档位 | `render == optimal` | 画质核验结果 |
|---|---:|---:|---|---|---|
| `2560 × 1440` | `1.0` | 无（renderer 6） | OFF | N/A | **100% 完美无瑕** |
| `2560 × 1440`（4K 输出） | `2/3` | `1` | Quality | 是 | **100% 完美无瑕** |
| **`1706 × 960`（2K 输出）** | **`2/3`** | **`1`** | **Quality** | 近似（`1707 × 960`） | **100% 完美无瑕** |
| **`1280 × 720`（2K 输出）** | **`0.5`** | **`3`** | **Performance** | **是** | **100% 完美无瑕** |
| `1472×828` / `1484×835` / `1485×835` / `1536×864` | `0.575–0.60` | `2` | Balanced | 否与是均测 | 白色棋盘格块 + 天空水平条纹 |
| `1485 × 835`（Wave-19 验证） | `0.5802` | `1` | Balanced | 是 | 天空条纹**已消除**，暗墙棋盘格块在 `ambient=0` 下仍存在 |

**结论**：将 `Mode::Balanced` 的 `title_ffx_mode` 改为 `1` 消除了天空水平条纹，但游戏自身渲染器对非 `{1.0, 2/3, 0.5}` 的中间缩放比例（`0.575–0.60`）仍会产生暗墙棋盘格异常。2K 下追求无瑕疵画质应选用 **DLSS Performance（`1280 × 720`，0.5）** 或 **DLSS Quality（`1706 × 960`，2/3）**。

---

## 三、Wave 18–22 实测性能演进矩阵（2K 原生、DLSS 开、帧生成关）

以下数据来自同一海边露台存档副本的自动化 3,400 帧压测（Ryzen 9 9950X + RTX 5090，Series X 配置，60 FPS 上限，关闭帧生成，全部零崩溃、零闪烁）：

| 批次 | 配置与渲染分辨率 | `f ≥ 2400` 均 / 中位 / P95 | `f ≥ 3000` 均 / 中位 / P95 | 1% low（`f ≥ 3000`） | RTX 5090 稳态利用率 / 功耗 | 截图核验 |
|---|---|---:|---:|---:|---:|---|
| `W18-Qual` | 2K DLSS Quality（`1706 × 960`） | 40.47 / 41.97 FPS（`23.82 ms`）/ 32.93 ms | —（2,643 帧） | 15.45 FPS（`f ≥ 2400`） | ~75% 宿主忙碌 / 202 W | 完美无瑕 |
| `W20-Qual` | 2K DLSS Quality（`1706 × 960`） | 37.97 / 39.71 FPS（`25.18 ms`）/ 37.17 ms | 37.91 / 40.19 FPS（`24.88 ms`）/ 37.93 ms | 15.61 FPS | 98% / 254 W | 完美无瑕 |
| `W21-Qual` | 2K DLSS Quality（`1706 × 960`） | 38.28 / 40.75 FPS（`24.54 ms`）/ 38.36 ms | 38.94 / 41.53 FPS（`24.08 ms`）/ 38.80 ms | 10.23 FPS | 98% / 256 W | 完美无瑕 |
| `W22-Qual` | 2K DLSS Quality（`1706 × 960`） | 39.21 / 40.32 FPS（`24.80 ms`）/ 38.48 ms | 38.46 / 40.10 FPS（`24.94 ms`）/ 40.55 ms | 13.60 FPS | 98% / 257 W | 完美无瑕 |
| **`W22-Perf`** | **2K DLSS Perf（`1280 × 720`）** | **44.58 / 47.20 FPS（`21.19 ms`）/ 31.72 ms** | **43.90 / 47.47 FPS（`21.07 ms`）/ 32.58 ms** | **16.27 FPS** | **99% smi / 68–81% 宿主 / 215 W** | **完美无瑕** |
| `W22-Perf-HOT35` | 2K DLSS Perf + `GUARD_HOT=35` | 38.82 / 40.41 FPS（`24.75 ms`）/ 31.70 ms | 38.78 / 40.54 FPS（`24.67 ms`）/ 32.41 ms | 15.28 FPS | 99% / 207 W | 弃用（`-6.9 FPS`） |

### 已证伪 / 不应启用的配置
- **`VICTORY_GUARD_HOT=35`**：热块 35 ms 不加写保护导致无法快速判净，缓冲拷贝量暴涨近 2×（`57.9 → 100.6 MB`）、`TEX` 暴涨 5.7×（`1.6 → 9.1 ms`），帧率回退 `-6.9 FPS`。
- **`VICTORY_THIN_THREADS=12`**：跨 9950X 双 CCD 触发 `HostHeap::dynamic` 锁争抢翻倍（`4.2 → 9.1 ms`），反而变慢 ~30%；需维持 8 线程（单 CCD 友好）。
- **`VICTORY_GUARD_REST=10000`**：当前帧间隔 21–24 ms > 10 ms，几乎无收益。
- **`VICTORY_SLOT_HOLDS=0`**：会导致 scratch chunk 提前释放引发 GPU 缺页或设备丢失，不可关闭。

---

## 四、Wave-23+ 全流程稳定 60 FPS 四大突破支柱

露台稳态仅约 6,200 draws/帧，而切镜头、流式加载、室外驾驶与战斗会让 CPU 和 GPU 负载同时上冲 **+35%~50%**（如 `W22-Perf` 第 ~3450 帧尖峰已测到 `9,104 draws`、`19.7 MB` 纹理、`31.8 ms`）。要实现全流程稳定 60 FPS，稳态必须预留至 **`CPU ≤ 11–13 ms` 且 `GPU ≤ 10–12 ms`**（75–85 FPS 潜能）。

最关键的底层诊断是：**RTX 5090 功耗仅 215–257 W（不足 575 W TDP 的 45%）却报 94–99% 忙碌**——证明显卡并非算力不足，而是被每帧 **1,500+ 次全管线清空屏障与零散小 Pass** 制造的管线气泡饿死：
- **`752`** 次游戏细粒度 Enhanced Barrier 退化成的全局遗留 `UAV(None)` 屏障（NVIDIA 驱动下整卡清空 170 个 SM）；
- **`219`** 次间接命令裁剪 × 前后各 1 次全局 UAV 屏障（**`438`** 次额外整卡 Drain）；
- **`138`** 次 GPU 哈希 Pass + **`409`** 次 GPU 比较 Pass（**`547`** 次零散小 Dispatch + 同步）；
- **`5,586`（Perf）~ `11,170`（Qual）** 次 `card_steps` 小拷贝/填充；
- 游戏原本的 Async Compute 队列被全部串行塞入单一 Direct 队列。

### 四大架构突破支柱
1. **支柱一：拆解 GPU 管线气泡与全局 Drain（目标 GPU `15 / 24.5 ms → 9 / 13 ms`）**
   - 先采 GPU 时间戳明细（`copystat` / `VICTORY_TIMELINE`），量化原生渲染、`ambient.rs`、Hash/Compare、Indirect Clamp、`card_steps` 与屏障各自耗时；
   - 用原生 D3D12 Enhanced Barriers（`ID3D12GraphicsCommandList7::Barrier`）发射 `COMPUTE → COMPUTE` 同步，摆脱遗留全局 `UAV(None)` 整卡清空；
   - 合并间接命令裁剪（`indirect/batch.rs`）及 547 次 Hash/Compare 为提交级 Mega-Dispatch，压实高频 `card_steps` 小填充；
   - 用 `ClearUnorderedAccessView*`/合并 Clear Shader 优化 `ambient.rs`，并评估还原独立 Host Async Compute 队列。
2. **支柱二：将 `victory-list-0..7` 工作线程开销砍半（`139 ms → < 65 ms` / 8 线程）**
   - 新增 64 分片全局 `SharedBufferViews` L2 CPU 描述符缓存，削减 8 线程重复触发的 ~10,223 次/帧 placed buffer miss；
   - 将 `HostHeap::dynamic` 全局互斥锁改为每线程 256–512 槽位 Slab 批量预领；
   - 将 `victory-aside` 从全量 83K 槽位扫描改为脏位图增量扫描（`5.0 ms → < 1.5 ms`）；
   - 补齐 `write_sites.rs` 剩余 2 条热点指令解码（`18849c` / `4e31e9b`）。
3. **支柱三：将 `victory-submit` 串行关键路径从 `19–21 ms` 压至 `≤ 11–12 ms`**
   - 合并小 flush 唤醒并根治 `copy_mapped` / `read_pieces` 每帧 `665–1,312` 次内核缺页；
   - 对高频局部脏热块用 `MEM_WRITE_WATCH` 替代 `PAGE_READONLY` 的 `VirtualProtect`（消除 `4.3–4.9 ms` 32 核 TLB shootdown 且保持 4 KiB 脏页精度）；
   - 消除 `run_deferred` 中途提前 flush，去热路径 `Arc` 克隆/SipHash，将 `send_take` 与 `sync_record` 进一步重叠。
4. **支柱四：全流程防卡顿与多场景压测（`P95 32.6 ms → ≤ 18 ms`）**
   - `ListViews` 全量清空改为分片渐进淘汰，消除 256 帧周期毛刺；
   - 按高 draw / 流式尖峰动态收紧 `VICTORY_TEXTURE_STAGE_MS`；
   - 扩展至室外驾驶、城区高密度 NPC、战斗与室内外切换多场景验收：先以 **2K DLSS Performance** 突破全流程稳定 60 FPS，待支柱一释放 RTX 5090 真实算力后再冲击 **2K DLSS Quality** 全流程 60 FPS。
