# CanScope 曲线渲染与数据架构重构方案

> 版本：1.0
> 日期：2026-12-01
> 状态：**WebView 方案（legacy / 回退）** —— 2026-12-01 决策变更，主路线已切换为 [native-desktop-architecture.md](native-desktop-architecture.md)（原生 Rust UI + wgpu）。本文保留用于回退与数据层/渲染算法参考。
> 取代：[chart-performance-optimization-options.md](chart-performance-optimization-options.md)（其中的方案 A/B 并入本文 P1/P2）

---

## 0. 使用与交接说明

本文是曲线**数据层与渲染层**重构的唯一依据，与具体实现者/agent 无关。接手者（人或 agent）请按以下顺序工作：

1. 完整阅读本文，尤其是 §1.2 需求、§1.3 当前问题、§2 架构决策、§8 实施计划；
2. 按 §8 的阶段顺序实施，每个阶段以 §7 的验收指标为准；
3. **不要重新进行技术选型**，除非触发 §2.3 的退出条件；如需变更架构，先修订本文并记录理由；
4. 更新 §10 的待定决策与本节的状态记录。

**当前状态（截至 2026-12-01）**

- 本文为评审稿；P0（基准测试）尚未开始。
- 已提交的前置修复：`5f16c28`（SignalChart 的 resize `batch` 与游标重绘保护）。该补丁属于过渡方案，P2 替换渲染器时移除。
- 已知未决问题：用户报告"最大化窗口后时间轴仍停留在原位"在实机出现过；在 Playwright WebKit/Chromium 的容器尺寸变化用例中未能复现（当时代码已含上述补丁）。接手的 agent 应在真实 Tauri 环境中按 §7.3 复测并记录步骤；无论结果如何，P2 的单引擎方案会从结构上消除该问题。
- 历史评估（为何不选 uPlot/ECharts/Lightweight/wgpu/egui）已收敛到 §2.2；Linux WebView 风险与退出条件见 §2.3。

**环境与常用命令**

```bash
cargo tauri dev                 # 仓库根目录，启动桌面应用（含前端 dev server）
cd frontend && npm run dev      # 仅前端
cd frontend && npm run build    # 前端类型检查 + 构建
cargo build -p canscope-dbc     # 构建单个 Rust crate
```

**交接提示**

- 本文当前可能是**未跟踪文件**，交接前请确保已 `git add` 并提交，否则新环境/新 agent 可能看不到。
- 新 agent 的第一条指令建议为："阅读 `docs/design/chart-rendering-architecture.md`、`CLAUDE.md` 和 `frontend/src/components/SignalChart.tsx`，按文档 §0/§8 执行，不要重新选型，除非 §2.3 条件被触发。"
- 每完成一个阶段，更新本节的状态与 §7.3 的回归记录。

---

## 1. 背景与目标

### 1.1 现状

- 桌面端基于 **Tauri（Rust 后端）+ WebView（SolidJS 前端）**，跨 macOS / Windows / Linux。
- 领域能力已在 Rust 侧：`canscope-parser`（ASC）、`canscope-dbc`（解析/解码）、`canscope-playback`（回放引擎/播放列表）、`canscope-core`。
- 曲线面板（`SignalChart.tsx`，约 3.6k 行）采用 **uPlot + 自绘 Canvas / DOM 的混合实现**：
  - 曲线、网格、X 轴用自绘 canvas；
  - 每条信号的 Y 轴用自绘 DOM 列；
  - uPlot 仅承担布局、部分事件与 legend；
  - 前端持有全量曲线历史（`Record<string, ChartDataPoint[]>`，对象数组）。
- 已有的性能优化思路见 [chart-performance-optimization-options.md](chart-performance-optimization-options.md)，尚未实施性能基准测试。

### 1.2 目标需求（硬性）

| ID | 需求 | 说明 |
|----|------|------|
| R1 | 单窗口最多约 **100 条信号** | 常见场景少量展开；目标是全部可见（分轨）。 |
| R2 | 信号更新周期可到 **10ms 或更短** | 单信号示例，需按最坏并发估算。 |
| R3 | 单次会话跨度可达 **数小时** | 历史缓存总量按系统可用内存动态决定。 |
| R4 | **分轨视图 + 每信号独立 Y 轴** | 硬性功能，不允许退化为左右两条轴。 |
| R5 | **多曲线窗口** | 支持联动（时间范围 / 光标），也支持不同窗口分别查看不同 CAN 通道的信号。 |
| R6 | 交互完整 | 缩放、平移、跟随最新、暂停快照、测量游标（T / ΔT）、吸附采样、枚举显示、时间格式（相对秒 / 相对日时 / 绝对时间）。 |
| R7 | 跨平台一致 | macOS / Windows / Linux；Linux 允许 Canvas2D 降级。 |

### 1.3 当前问题（必须解决）

| ID | 问题 | 现状根因 |
|----|------|----------|
| P1 | 最大化/还原后时间轴停留在旧位置、曲线被压缩/裁切 | uPlot 的 `setSize/setScale` 异步提交，自绘 canvas 在提交前按旧尺寸绘制；两套尺寸/比例尺状态 |
| P2 | 鼠标移动后曲线整条消失 | 非曲线绘制路径（游标）调用 `ensureSeriesCanvas` 时清空曲线画布但不重绘 |
| P3 | DPR 变化 / 图例换行等场景出现类似问题 | 同上，画布尺寸与内容状态耦合 |
| P4 | 前端全量历史对象数组不可扩展 | 对象开销大、GC 抖动，百信号 × 数小时不可能 |
| P5 | 双缓冲/增量滚动状态复杂 | `canvasTimeOrigin/Span/Offset/ViewportWidth/renderedRange/...` 多个隐式状态与 uPlot 状态需手动同步 |
| P6 | 多窗口各自持有数据、无共享视图状态 | 内存成倍、联动缺失 |

### 1.4 设计原则

1. **单一渲染引擎、单一状态源**：同一时刻只有一个时间表示（当前窗口 range）与一套画布尺寸。
2. **绘制与布局/尺寸解耦**：渲染函数只画，不改变画布尺寸、位置或其他组件状态。
3. **数据与视图解耦**：前端只持有"当前窗口 + 当前 LOD"的切片，全量历史由 Rust 服务持有。
4. **性能可验证**：所有优化以 P0 基准的量化指标为准，不凭感觉加复杂度。
5. **渐进式落地、可回退**：新路径与旧路径并行，功能开关切换，逐阶段验收。

### 1.5 非目标

- 不更换 UI 技术栈（保留 Tauri + WebView + SolidJS）。
- 不引入 WebGPU 作为首期实现（预留接口）。
- 不做历史数据持久化到磁盘（本期只做内存缓存与淘汰）。
- 不重写 Ribbon、窗口管理、工程管理、报文表格等非曲线模块。

---

## 2. 架构决策

### 2.1 决策摘要

| 决策 | 选择 | 理由 |
|------|------|------|
| UI 技术栈 | **保留 Tauri + WebView + SolidJS** | 1.6 万行 UI 资产，重写成本远高于收益；图表瓶颈不在 WebView |
| 曲线渲染 | **WebGL2（自研渲染器）** | 百信号、数十万点/帧的可靠方案；保留 Canvas2D 降级；WebGPU 后续同接口接入 |
| 图表库 | **移除 uPlot** | 多独立 Y 轴/分轨不是其强项；双引擎是当前 bug 根因；剩余能力可自有两三百行替代 |
| 轴/文字/游标 | **DOM** | 与现有实现一致，易于排版、i18n、无障碍；不塞进 GL |
| 历史数据 | **Rust 服务持有** | 数小时 × 百信号的存储与查询不可放在前端；多窗口共享；二进制 IPC |
| 降采样 | **写入时增量维护多级 min/max LOD** | 渲染代价与数据量解耦，只与像素宽度相关 |
| 多窗口 | **共享视口状态 + 每窗口独立渲染器** | 内部窗口共享前端状态；弹出窗口经 Rust 服务与事件 |
| IPC | **二进制批量** | 避免 JSON 大数组解析与 GC |

### 2.2 备选方案取舍（结论）

| 方案 | 结论 | 原因 |
|------|------|------|
| 继续 uPlot + 自绘 | 淘汰 | 双状态源持续产生 P1~P3 类 bug；不支持多独立 Y 轴/分轨 |
| uPlot 正规用法（setData） | 淘汰 | 分轨/每信号独立轴需另起炉灶，收益不足 |
| ECharts | 淘汰 | 包体大、实时流式弱、自定义测量/时间轴受限 |
| Lightweight Charts | 淘汰 | 时间轴/价格轴模型与工程信号不匹配，无分轨 |
| Rust + wgpu 原生渲染 | 暂缓 | 需原生 surface 与 HTML UI 合成，跨平台层叠/输入/DPI 成本高；实测 WebGL 达标即无需 |
| egui | 淘汰 | 是完整 UI 框架而非图表方案，中文 IME/无障碍成熟度不足 |
| WebGPU | 预留 | 平台支持矩阵（尤其 Linux / 低版本 macOS）尚不满足，后续同接口接入 |

> 详细论证见会话记录与 [chart-performance-optimization-options.md](chart-performance-optimization-options.md)。

### 2.3 决策确认与退出条件

当前默认路线：**Tauri + WebView + WebGL2**（§2.1）。该决策成立的前提：

1. **Linux 的定位为"尽力支持"**；若转为正式交付目标，必须先完成 P0 用例 H 的实机验证（WebGL 可用性、输入法、文件对话框、帧率）。
2. WebGL2 在目标平台能达到 §7.1 指标；否则先启用 Canvas2D 降级并重新评估。
3. 团队以 Web / Rust 为主，不引入 C++/QML 技能栈。

出现以下任一情况时，重新评估原生 UI 方案（原生方向优先 Qt/QML，其次 Slint/iced；egui 不承担主产品 UI）：

- Linux 实机验证失败，且 Linux 为正式交付目标；
- WebGL2 / Canvas2D 在目标场景无法达到性能指标，且优化后仍不达标；
- 产品明确需要原生多窗口或系统级深度集成，WebView 无法满足；
- 团队技能结构发生根本变化。

无论最终是否原生化，**Rust 数据服务（P1）均为必选且可复用**，应先行实施。

---

## 3. 目标架构

### 3.1 分层

```
┌──────────────────────── Rust / Tauri 后端 ────────────────────────┐
│  parser / dbc / playback / core （已有）                            │
│  ┌────────────────────────────────────────────────────────────┐   │
│  │ canscope-chartdata（新增）                                  │   │
│  │  · 列式分块存储（值 Float32 / 时间 Float32 相对块基准）        │   │
│  │  · 多级 min/max LOD 金字塔（写入时增量维护）                  │   │
│  │  · 内存预算与淘汰 / 长期聚合                                 │   │
│  │  · 窗口查询（LOD 层级 + 原始值点查）                          │   │
│  └────────────────────────────────────────────────────────────┘   │
│  canscope-app：命令/事件（chart_query_* / chart_*）、会话状态、     │
│                窗口联动广播                                        │
└───────────────────────────────┬───────────────────────────────────┘
                                │ 二进制 IPC（批量，30~60Hz）
┌───────────────────────────────▼───────────────────────────────────┐
│ WebView（SolidJS）                                                │
│  · 现有 UI：Ribbon、浮动窗口、对话框、侧栏、状态栏（保持不变）        │
│  ┌────────────────────────────────────────────────────────────┐   │
│  │ chart/ 模块（新增）                                         │   │
│  │  data/     查询客户端、窗口缓存、数据版本                       │   │
│  │  render/   场景模型 + Renderer 接口 + canvas2d / webgl2 后端  │   │
│  │  layout/   绘图区、轴、分轨布局与视口裁剪                       │   │
│  │  interaction/ 缩放/平移/游标/测量/吸附                         │   │
│  │  ui/       Solid 外壳：工具栏、侧栏、状态栏、DOM 轴标签          │   │
│  └────────────────────────────────────────────────────────────┘   │
└───────────────────────────────────────────────────────────────────┘
```

**架构风格：本地前后端（进程内客户端-服务端）。**
Rust 侧是服务端，负责领域逻辑、数据存储/查询、会话状态与跨窗口广播；WebView 侧是表现客户端，负责 UI、交互、布局与渲染。两者通过 Tauri 命令/事件通信（二进制、版本化的契约），**不存在网络与远程部署**。

为保持边界可迁移：`canscope-chartdata` 等核心能力以**普通库 crate** 提供，`canscope-app` 的 `chart_*` 命令只是适配层。未来若引入原生 UI，可直接复用同一套服务与数据层，无需重写。

### 3.2 模块职责

**Rust**
- `canscope-chartdata`（crate，新增）：数据存储、LOD、预算、查询。
- `canscope-app`（已有）：暴露 `chart_*` 命令；维护会话级数据版本、联动组状态、跨窗口事件广播。
- 现有领域 crate 不感知 UI，保持无前端依赖。

**前端**
- `chart/data/ChartDataClient`：封装查询命令、二进制解码、窗口缓存、版本轮询。
- `chart/model`：视图状态（range、link group、暂停、可见信号、LOD 选择结果）与场景类型。
- `chart/render`：`ChartRenderer` 接口 + `Canvas2DRenderer` + `WebGL2Renderer`。
- `chart/layout`：绘图区/轴/分轨尺寸计算；分轨滚动视口裁剪。
- `chart/interaction`：指针、滚轮、测量游标、吸附。
- `chart/ui`：Solid 组件（保留现有外观与交互）。

### 3.3 关键数据流

1. **流式追加**：回放/采集在 Rust 中把解码后的信号值写入 `canscope-chartdata`；写入时同步更新 LOD。数据版本号递增。
2. **视图查询**：前端按脏标记/轮询调用 `chart_query_window`，拿回当前窗口、当前 LOD 层级的切片；缓存到窗口缓存。
3. **绘制**：前端根据视图状态 + 查询结果生成场景，交给渲染器；每帧最多一次。
4. **交互**：缩放/平移只改变视图状态并触发查询，不直接操作画布。
5. **暂停**：暂停快照 = 冻结视图状态 + 固定查询结果 + 钉住（pin）相关数据块；恢复时释放。
6. **多窗口联动**：联动组共享 `xRange/cursorTime`；内部窗口经前端共享 store，弹出窗口经 Rust 会话状态 + Tauri 事件（30Hz 节流）。

### 3.4 适用性评估（本地前后端）

| 使用场景 | 适配性 | 说明 |
|---|---|---|
| 本地单用户、离线分析 | ✅ | 无网络依赖，日志数据不出本机 |
| 大文件解析 / 回放 | ✅ | 重活已在 Rust；前端只消费切片 |
| 实时流式 + 暂停/测量 | ✅ | 后端按 100Hz 级写入并聚合，前端按 30~60Hz 取 LOD |
| 多窗口 / 联动 / 弹出窗口 | ✅ | 后端为单一数据源，多客户端订阅；联动状态集中管理 |
| 跨平台桌面 | ⚠️ | 架构本身与平台无关；Linux 的系统 WebView 风险见 §2.3，与本地前后端划分无关 |
| 未来 Web / 云端版本 | ✅ | 边界清晰，可将 Rust 服务化复用 |
| 亚毫秒级硬实时、逐样本同步 | ❌ | IPC 不适合；必须批量/降采样，不能逐点推送 |
| 前后端共享大对象 | ❌ | 无共享内存；只能传二进制切片 |

必须遵守的契约纪律（否则适配性会下降）：

1. **二进制 + 批量**：IPC 按 30~60Hz 合并，传 TypedArray/ArrayBuffer，禁止 JSON 大数组与逐点事件；
2. **后端不阻塞**：长任务（解析/索引/聚合）放后台线程，通过事件回报进度；
3. **前端不追全量**：只查询可见窗口 + 当前 LOD，历史归后端；
4. **契约版本化**：请求可取消、窗口关闭清理订阅、载荷带版本号；
5. **事件节流与背压**：联动广播 30Hz；消费慢时丢弃过期查询而不是排队。

---

## 4. 数据层设计（Rust：`canscope-chartdata`）

### 4.1 数据模型

```rust
pub struct SeriesMeta {
    pub id: SeriesId,          // (busId, canId, isExtended, signalName)
    pub unit: String,
    pub physical_min: Option<f64>,
    pub physical_max: Option<f64>,
    pub precision: Precision,  // Float32 默认；高精度信号可 Float64
}

pub struct Chunk {
    pub base_ts: f64,          // 块起点绝对时间（秒）
    pub len: usize,            // 有效样本数
    pub cap: usize,            // 固定容量（如 16_384）
    pub ts_ms: Vec<f32>,       // 相对 base_ts 的毫秒（Float32）
    pub values: Vec<f32>,      // 物理值（Float32）
}

pub struct SeriesStore {
    pub meta: SeriesMeta,
    pub chunks: VecDeque<Chunk>,       // 追加式
    pub lod: Vec<LodLevel>,            // 多级 min/max
    pub pinned: usize,                 // 暂停/测量引用计数
}
```

**精度说明**
- 时间戳：`ts_ms` 为相对块基准的 `Float32` 毫秒；16k 样本、100Hz 时块跨度约 164s，Float32 分辨率约 0.02ms（20µs），对 10ms 级信号足够；若测量模式对 ΔT 精度要求更高，可为单信号切换 `Float64` 时间戳。
- 值：`Float32` 相对精度约 1e-7；若某信号量程/因子需要更高精度，按信号标记 `Float64`。
- 游标读数、ΔT、枚举解析一律走**原始值点查**，不使用 LOD 聚合值。

### 4.2 LOD 金字塔

- 层级：桶大小 `1, 4, 16, 64, 256, 1024, 4096, ...`（每级 ×4，可调）。
- 每桶保存 `min, max`（物理值）与其桶起始时间；写入时增量更新当前未满桶。
- 查询按像素宽度选择层级：目标"每像素 1~2 个桶"；返回 min/max 对，渲染为竖直带 + 桶间连线。
- 高倍放大时直接返回 level 0（原始样本）。
- 内存开销：各级合计约为原始值的 1.25~1.5 倍（min/max 两列 / 4 倍桶数）。

### 4.3 内存预算与淘汰

- 预算来源：`get_available_memory_bytes`（已有命令），默认取可用内存的 25%，可配置上限/下限。
- 策略：
  1. 原始块按时间从旧到新淘汰（LRU/年龄）；
  2. 淘汰前把被淘汰区间按时段归并到**长期聚合序列**（例如 1s / 1min 桶）长期保留；
  3. 被暂停窗口/测量引用的块 `pin`，解除后参与淘汰；
  4. 超出预算时优先淘汰非可见窗口未引用的数据。
- 对外暴露 `chart_session_info`：原始/聚合占用、预算、版本号。

### 4.4 查询接口（Tauri 命令）

```rust
// 窗口查询：返回当前窗口 + 选定 LOD 层级的数据（二进制）
chart_query_window(series: Vec<SeriesKey>, t0: f64, t1: f64, level: Option<u8>, max_points: u32)
    -> BinaryPayload

// 原始值点查（游标/测量/枚举）
chart_value_at(series: SeriesKey, t: f64, direction: Direction)
    -> Option<RawSample>

// 会话信息 / 预算 / 清空
chart_session_info() -> ChartSessionInfo
chart_set_budget(bytes: u64)
chart_clear()

// 数据版本（供前端轮询判断是否有新数据；也可由事件推送）
chart_data_version() -> u64
```

**二进制载荷格式（初版）**
```
magic u32 | version u8 | level u8 | series_count u16 | reserved u32
for each series:
  series_id_len u16, series_id bytes
  point_count u32
  kind u8: 0 = raw(t, v) | 1 = lod(t, min, max)
  base_ts f64
  data:   raw -> ts_ms f32[n], value f32[n]
          lod -> bucket_ts_ms f32[n], min f32[n], max f32[n]
```
前端用 `DataView`/TypedArray 零拷贝解析；避免 JSON。

### 4.5 增量与推送策略

- 初版：前端按 `chart_data_version` 轮询 + 视图脏标记，30~60Hz 合并查询；只请求窗口内新增区间或整窗（取决于变更类型）。
- 若基准显示查询开销可忽略，保持轮询；否则后端通过事件推送新增 LOD 桶（二进制），前端追加缓存。
- 拖动/缩放期间取消过期请求（版本号/序号丢弃）。

### 4.6 暂停快照

- 前端：冻结 `xRange`、可见信号、LOD 缓存与查询结果；不复制数据。
- Rust：对窗口涉及的数据块与聚合 `pin`，直到恢复播放/解除暂停。
- 恢复：解 pin，回到跟随最新。

---

## 5. 渲染器设计（前端 `chart/render`）

### 5.1 场景模型（与后端/交互解耦）

```ts
interface ChartScene {
  window: { min: number; max: number };
  plotRect: { x: number; y: number; width: number; height: number };
  lanes: LaneScene[];            // 分轨：N 条；叠加：1 条含 N 条信号
  grid: GridScene | null;
  cursors: CursorScene[];
  measurements: MeasurementScene[];
  theme: ChartTheme;
}

interface LaneScene {
  rect: { x: number; y: number; width: number; height: number };
  yRange: { min: number; max: number };
  series: SeriesScene[];
}

interface SeriesScene {
  id: SeriesId;
  color: string;
  kind: 'raw' | 'lod';
  baseTs: number;
  ts: Float32Array;      // 相对 baseTs 的毫秒（raw）或桶起始时间（lod）
  values: Float32Array;  // raw
  mins?: Float32Array;   // lod
  maxs?: Float32Array;   // lod
  yRange: { min: number; max: number };
  visible: boolean;
}
```

### 5.2 渲染器接口

```ts
interface ChartRenderer {
  resize(width: number, height: number, dpr: number): void; // 仅布局变化时调用
  render(scene: ChartScene): void;                          // 只读场景，不产生副作用
  dispose(): void;
}
```

- **Canvas2D 后端（降级/兜底）**：沿用现有绘制思路（路径 + 抽稀后数据），不做双缓冲/增量滚动。
- **WebGL2 后端**：主力实现。
- **选择**：启动时探测 `webgl2` + 平台白名单/黑名单；失败或 context lost 无法恢复时降级 Canvas2D，并提示一次。

### 5.3 渲染循环

- 全局单 rAF 调度器；脏标记：`view | data | layout | style | cursor`。
- 一次 flush 内：合并查询 → 生成场景 → 渲染一次。
- **禁止**在渲染路径中改画布尺寸、改 DOM 尺寸、触发查询以外的状态更新。

### 5.4 布局与视口裁剪

- `chart/layout` 计算：内容区、绘图区（over）、X 轴区、legend 区、分轨 lane 高度、Y 轴列宽。
- 分轨：内容高度 = lane 高度 × 轨数；容器滚动；**只渲染与滚动视口相交的 lane**（含上下各 1 轨缓冲）；Y 轴列同样只渲染可见轨。
- 叠加：单 lane；Y 轴列按"主/选中信号"策略展示（见 §10 待定决策）。
- 坐标：每信号独立线性 Y 比例尺；X 线性时间比例尺；刻度"nice"算法沿用现有 `TIME_AXIS_INCREMENTS` / `getNiceYAxisStep`。

### 5.5 LOD 选择与每帧点数预算

- 活跃窗口预算：**≤ 150,000 点/帧**（初始值，P0 校准）。
- 选择规则：按 lane 可见宽度与信号数分配预算 → 每信号选择满足"点数 ≤ 预算/信号数"的最粗层级；若仍超，统一再降一级。
- 非活跃/联动窗口：更粗预算（如 ≤ 50,000 点、≤ 15fps）。
- 层级别逐信号缓存，避免每帧重复选择。

### 5.6 WebGL2 实现要点

- **线宽**：`gl.LINES` 宽度不可靠；用**实例化四边形**在顶点着色器中做屏幕空间扩展，或几何体三角带。每信号一次 draw call（百条信号 = 百次 draw，可接受）。
- **LOD 表示**：每桶一个实例化竖直四边形（min→max），再加桶间连接线；顶点数 ≈ 2~4/桶。
- **原始表示**：三角带/instanced segment。
- **缓冲管理**：预分配 VBO，`bufferSubData` 更新；每窗口缓存；避免每帧 realloc。
- **文字/轴/游标标签**：DOM 叠加，不做 GL 文字。
- **上下文管理**：
  - 每窗口一个 canvas/context；懒创建；
  - 窗口隐藏/最小化时挂起渲染；长时间隐藏可释放 context；
  - 处理 `webglcontextlost/restored`：重建资源并从场景重绘；
  - 限制同时活跃 context 数量（例如 ≤ 8），超出时挂起最久未用窗口。
- **DPR**：`resize` 时按 `devicePixelRatio` 设置 backing store；窗口跨显示器时监听 DPR 变化重建。

### 5.7 正确性约束（防呆）

1. 渲染器不负责 canvas 尺寸/位置，只负责像素内容。
2. 画布尺寸变化只由 `resize()` 触发，且随后必然完整重绘。
3. 任何交互（移动鼠标）不得改变数据层或清除画布；游标为独立叠加层。
4. 视图状态（range、lane 布局）为唯一来源；绘图数据由它推导。
5. 开发构建中增加断言：渲染前检查 canvas 尺寸 == layout 尺寸，视图变更必须标记脏。

### 5.8 DOM 叠加层策略

- **应用外壳**（Ribbon、侧栏、状态栏、对话框、浮动窗口）继续保持 DOM，不在本次重构范围内。
- **图表内部分工**：
  - 渲染器负责：曲线、LOD 竖带、网格、刻度线、测量虚线、光标竖线、选区；
  - DOM 负责：刻度标签、轴名称/单位、时间上下文标签、游标读数、测量标签、图例。
- 理由：文字质量 / DPI / i18n / 无障碍 / 对齐都远优于自建字形图集；可见标签数量受视口裁剪限制（分轨约 9 轨 × 5 刻度 + 名称，约数十到上百个节点），每帧只更新位置，开销可忽略。**不推荐把文字塞进 WebGL。**

DOM 叠加层约束：

1. **Passive**：除可拖拽手柄外 `pointer-events: none`；不得在渲染路径中发起查询或修改布局尺寸。
2. **位置只写 transform**：位置由场景/布局输出决定；rAF 内更新 `transform: translate3d(...)`（合成层），不触发 reflow。
3. **元素复用**：刻度 / 信号按稳定 key 复用 DOM 节点，仅在文本或刻度集合变化时更新 `textContent`。
4. **文字测量**：使用离屏 Canvas 2D 的 `measureText`（现状已如此），避免 `getBoundingClientRect` 造成布局抖动。
5. **分层**：canvas（图形）< 光标/选区 < DOM 文本 < 交互手柄。
6. 若未来出现导出/截图需求或标签数量爆炸，可增加"文字图集渲染"后端，场景接口保持不变。

---

## 6. 多窗口与联动

### 6.1 窗口形态

- **内部浮动窗口**：同一 WebView，共享前端 store、数据客户端与 rAF 调度；各自独立渲染器与视图状态。
- **弹出窗口（`panel-popout.html`）**：独立 WebView，独立渲染器；数据查询与联动状态经由 Rust。

### 6.2 联动模型

```ts
interface ViewLinkGroup {
  id: string;
  linkedX: boolean;        // 时间范围联动
  linkedCursor: boolean;   // 光标时间联动
  xRange: { min: number; max: number };
  cursorTime: number | null;
}
```

- 每个窗口可加入一个联动组，或独立。
- 默认只联动 X 范围与光标时间；Y 范围、可见信号集合保持独立（满足"CAN1 / CAN2 分窗查看"）。
- 拖动时联动广播节流至 30Hz；各窗口按自己的预算渲染。
- 弹出窗口：Rust 维护联动组状态，广播事件；新窗口订阅后按当前范围初始化。

### 6.3 查询与缓存

- 同 WebView：共享窗口缓存，按 (series, range, level) 复用。
- 弹出窗口：各自持有窗口缓存，查询走 Rust；不复制全量数据。

---

## 7. 性能目标与验收

### 7.1 指标（初始预算，P0 校准）

| 指标 | 目标 |
|------|------|
| 活跃窗口单帧（CPU + 提交 GPU） | ≤ 8ms |
| 活跃窗口每帧点数 | ≤ 150,000 |
| 联动非活跃窗口单帧 | ≤ 3ms / ≤ 15fps |
| 100 信号窗口查询（可见窗口） | ≤ 4ms |
| 内存 | 原始 + 聚合 ≤ 预算；无持续 GC 抖动 |
| 最大化/还原/拖动侧栏 | 一帧内内容正确，无错位/空白 |

### 7.2 P0 基准用例

| 用例 | 数据 | 观察项 |
|------|------|--------|
| A 分轨滚动 | 100 信号 × 100Hz × 10min，分轨 | 滚动帧耗时、Y 轴列渲染、无空白轨 |
| B 叠加常用 | 20 信号 × 100Hz × 1h | 缩放/平移帧耗时、LOD 切换 |
| C 叠加极端 | 100 信号 × 100Hz × 1h | 点数预算生效、帧耗时、可读性 |
| D 数小时缩略 | 100 信号 × 3h（或按内存上限） | 全窗口浏览、LOD 层级、查询延迟 |
| E 联动拖动 | 3 个窗口同组联动，拖动 10s | 广播延迟、各窗口帧率 |
| F 弹出联动 | 2 个 popout 窗口联动 | IPC 延迟、数据一致性 |
| G 暂停/测量 | 暂停后悬停 100 信号 | 原始值查询延迟、精度 |
| H 平台降级 | Linux WebKitGTK | WebGL 可用性、Canvas2D 降级表现 |

### 7.3 回归清单

- 最大化/还原、拖动窗口边缘、拖动侧栏分隔条、切换分轨/叠加；
- 连续缩放/平移、跟随最新、恢复实时；
- 暂停快照、ΔT 测量、吸附采样、枚举值显示；
- 时间格式切换（相对秒 / 日时 / 绝对）、网格/采样点开关；
- 多窗口联动、弹出窗口关闭/重开；
- DPR 变化（跨显示器）、窗口隐藏/恢复、context 丢失恢复。

---

## 8. 实施计划

### 8.1 阶段划分

| 阶段 | 内容 | 交付物 | 验收 | 预计 |
|------|------|--------|------|------|
| P0 | 基准与原型 | WebGL2 线渲染原型；合成数据生成器；基准报告 | 用例 A~H 数据；确定 Canvas2D/WebGL 分界与预算 | 1~2 周 |
| P1 | Rust 数据服务 | `canscope-chartdata` + `chart_query_*` 命令；二进制协议；预算淘汰 | 单测覆盖追加/查询/LOD/淘汰/精度；查询延迟达标 | 3~4 周 |
| P2 | 渲染器收敛 | `chart/` 模块；场景模型；Canvas2D/WebGL2 后端；移除 uPlot/双缓冲 | 用例 A~D 达标；回归清单通过 | 4~6 周 |
| P3 | 交互与多窗口 | 缩放/平移/测量/吸附迁移；联动组；popout 数据路径与节流 | 用例 E~G 达标 | 2~3 周 |
| P4 | 优化与预留 | WebGPU 后端接口验证（可选）；内存/GPU 调优；Linux 验证 | 性能预算内稳定 | 按需 |

### 8.2 迁移策略

1. **并行运行**：`chart.renderer = 'legacy' | 'canvas2d' | 'webgl2'`、`chart.dataSource = 'legacy' | 'rust'` 两个功能开关；默认保持现状，按阶段切换。
2. **数据先行**：P1 完成后先用 rust 数据源替换历史读取（UI 渲染可暂用 Canvas2D），验证数值与交互一致。
3. **渲染后行**：P2 用新渲染器替换绘制；逐用例对照视觉与交互。
4. **删除旧路径**：全部用例通过并观察一个版本后，移除 uPlot、双缓冲、旧绘制函数。
5. **回退**：任一阶段保留开关，可一键回到上一实现；数据结构版本号保证升级后可清空重来（本期不做磁盘持久化）。

### 8.3 代码映射

| 现有 | 去向 |
|------|------|
| `SignalChart.tsx`（3.6k 行：UI + 绘制 + 交互） | 拆为 `chart/ui`（Solid 外壳）、`chart/interaction`、`chart/layout`、`chart/render`、`chart/data` |
| `ensureSeriesCanvas` / `drawSeriesWindow*` / `drawAddedChartPoints` / `rebaseRollingCanvases` / 双缓冲状态 | 删除，由新渲染器替代 |
| `buildChartSeriesPoints`（抽稀） | LOD 化后由 Rust/查询层承担；前端仅对 raw 级别做像素抽稀 |
| `App.tsx` 中的曲线历史聚合、缓存淘汰 | 下沉到 `canscope-chartdata` |
| uPlot 依赖、布局/事件胶水 | 删除；布局由 `chart/layout` 接管，事件由 `chart/interaction` 接管 |
| 面板布局/图表设置的 localStorage | 保留（UI 偏好仍可本地存储）；曲线数据设置（LOD/预算）移至会话配置 |
| `useWindowManager` | 增加联动组 API；内部窗口共享 store |

建议的文件结构：

```
crates/canscope-chartdata/src/
  lib.rs
  model.rs        # SeriesMeta / Chunk / Sample
  store.rs        # append / pin / evict / budget
  lod.rs          # 金字塔构建与查询
  query.rs        # 窗口查询 / 原始点查 / 二进制编码
  binary.rs       # 载荷编解码（前后端共享约定）

frontend/src/chart/
  data/ChartDataClient.ts
  data/binary.ts
  model/view.ts   # 视图状态、link group、暂停
  layout/layout.ts
  render/renderer.ts
  render/canvas2d.ts
  render/webgl2.ts
  render/scene.ts
  interaction/zoomPan.ts
  interaction/cursor.ts
  interaction/measurement.ts
  ui/ChartPanel.tsx
  ui/YAxis.tsx
  ui/ChartToolbar.tsx
```

### 8.4 风险与缓解

| 风险 | 影响 | 缓解 |
|------|------|------|
| Linux WebKitGTK WebGL 不可用/异常 | 渲染降级 | Canvas2D 后端 + 启动探测；P0 用例 H 提前验证 |
| 多窗口 GL context 数量/显存 | 新窗口无法渲染 | 懒创建、隐藏挂起、上限 + LRU 释放 |
| Float32 精度不满足测量 | 数值误差 | 原始点查 + 按信号切换 Float64 |
| 查询延迟/带宽 | 拖动卡顿 | LOD 缓存、增量查询、取消过期请求、必要时事件推送 |
| 内存预算策略争议 | 丢失历史 | 长期聚合保留、UI 展示占用与淘汰策略 |
| 重构期间功能回退 | 用户体验 | 功能开关、逐用例对照、回归清单 |
| 联动广播开销 | 多窗口掉帧 | 30Hz 节流、非活跃窗口降级 |

### 8.5 工作量估算（参考）

> 假设：1 名熟悉本代码库与 WebGL 的工程师全职；不含 UI 视觉调整；不含 Linux 以外的平台专项。P0 结果可能显著调整 P2/P4 的范围。

| 阶段 | 主要内容 | 估计（人周） |
|------|----------|--------------|
| P0 | 基准测试与 WebGL 原型 | 1 ~ 2 |
| P1 | Rust 数据服务（存储/LOD/预算/查询） | 3 ~ 4 |
| P2 | 渲染器收敛 + Canvas2D/WebGL2 后端，移除 uPlot/双缓冲 | 4 ~ 6 |
| P3 | 交互迁移 + 多窗口联动 | 2 ~ 3 |
| 稳定期 | 回归、三平台验证、性能调优 | 2 ~ 4 |
| **合计** | | **12 ~ 19 人周（单人约 3 ~ 5 个月）** |

- P1（Rust）与 P2（前端渲染器原型）可部分并行；2 人团队约 2.5 ~ 3.5 个月。
- **精简路线**（降低首次改动量）：只做 P0 + P1 + P2 的单一 Canvas2D 引擎（暂不接 WebGL、不做多窗口联动），约 6 ~ 8 人周。可先解决 P1~P3 类 bug 与数据可扩展性；WebGL 与联动依据基准结果后续追加，接口不变。
- 与"整体转原生（wgpu/Qt）"相比：本方案改动集中在曲线数据/渲染路径，UI 与领域层保留；原生化需重写约 1.6 万行前端 UI 与平台集成，周期显著更长。

---

## 9. 测试策略

- **Rust 单测/属性测试**：分块追加、LOD 正确性（与暴力计算对照）、淘汰与 pin、二进制编解码、时间戳精度。
- **前端单测**：布局计算、LOD 选择/预算、场景生成、刻度格式化。
- **端到端**：Playwright（WebKit/Chromium）覆盖 resize、缩放平移、暂停/测量、多窗口联动；保留可用的测试桩（Tauri invoke stub）。
- **性能测试**：合成数据生成器 + 基准脚本，输出用例 A~H 的帧耗时、查询延迟、内存；纳入回归。
- **平台验证**：macOS（WKWebView）、Windows（WebView2）、Linux（WebKitGTK）各跑一遍用例 H。

---

## 10. 待定决策（需在 P0/P1 前确认）

| 编号 | 决策点 | 建议 |
|------|--------|------|
| D1 | 叠加模式 100 信号的轴展示策略 | 默认只给主/选中信号显示独立轴列；其余共享量程或隐藏；分轨承担"全部可见" |
| D2 | 内存预算默认值与可配置范围 | 可用内存 25%，上限 2GB；UI 可调并显示占用 |
| D3 | 长期聚合保留粒度与时长 | 原始 + 1s/1min 聚合；保留时长按用户设置 |
| D4 | 轮询 vs 推送增量 | 先轮询（30~60Hz）；P0 数据显示瓶颈再转推送 |
| D5 | Float32 精度验收标准 | 以实际信号量程验证；必要时按信号切 Float64 |
| D6 | WebGPU 接入时机 | 最低 macOS 26 / Chromium WebView 矩阵满足后再评估 |
| D7 | 弹出窗口联动延迟目标 | ≤ 50ms（30Hz 节流下） |

---

## 附录 A：需求—方案—验收对照

| 需求 | 方案 | 验收 |
|------|------|------|
| R1 百信号 | 分轨视口裁剪 + LOD 预算 | 用例 A/C |
| R2 10ms 级 | Rust 列式 + 增量 LOD | 用例 A/B |
| R3 数小时 | 预算淘汰 + 长期聚合 | 用例 D + 内存指标 |
| R4 独立 Y 轴/分轨 | 自研渲染器 + 布局裁剪 | 用例 A + 回归 |
| R5 多窗口联动 | 共享视口状态 + Rust 广播 | 用例 E/F |
| R6 交互完整 | `chart/interaction` 迁移 + DOM 叠加 | 回归清单 |
| R7 跨平台 | WebGL2 + Canvas2D 降级 | 用例 H |
| P1~P3 bug | 单引擎、单一入口、尺寸/绘制解耦 | 回归清单 + 断言 |

## 附录 B：术语

- **LOD**：Level of Detail，多分辨率聚合（此处为 min/max 金字塔）。
- **场景（Scene）**：渲染器输入的数据描述，与 DOM/GL 无关。
- **联动组**：共享 X 范围与光标时间的窗口集合。
- **Pin**：暂停/测量期间阻止数据块被淘汰的引用计数。

## 附录 D：原生化（Rust + wgpu）评估与决策流程

> 状态：**评估中**。除非完成本文的 Go 决策，主方案（§2.1）保持不变。

### D.1 概念澄清

- **wgpu 不是 UI 框架**，只是 GPU 渲染后端。选择"纯 Rust"真正的决策是 **UI 框架**：egui、iced、Slint 为纯 Rust 候选；Qt/QML 成熟但不是纯 Rust。
- 原生化 = 产品级重写：UI、交互、平台集成、渲染管线全部重做，而非"替换图表库"。

### D.2 潜在收益

- 单一语言与进程模型，数据直达 GPU（无 IPC、无 WebView 差异）；
- 原生多窗口与系统集成能力上限更高；
- 不受系统 WebView（尤其 Linux WebKitGTK）行为差异影响；
- 长期性能上限更高（可做多线程渲染、零拷贝）。

### D.3 代价与风险

- 约 1.6 万行前端 UI 及交互细节重写；Tauri 命令层重构为原生应用层；
- 中文 IME、文本编辑/选择/剪贴板、无障碍、虚拟化表格/树、菜单/文件对话框/拖放等需逐项验证或自建；
- egui/iced/Slint 生态较年轻（egui 仍为 0.x），API 演进与长期维护风险；
- 周期与不确定性显著高于本方案；功能中断期可能达数月。

### D.4 Go / No-Go 条件（全部满足才建议 Go）

1. Linux 是正式交付目标，且 P0 用例 H 的 WebKitGTK 实机验证失败；
2. 团队具备或可招聘 Rust 原生 UI 经验，并接受 IME/无障碍成熟度风险；
3. 产品路线图以"高性能实时分析平台"为核心，且可承受 6~12 个月的功能增量放缓；
4. 已通过 Spike 验证候选框架满足：中文输入、虚拟化表格、多窗口、百信号曲线。

### D.5 Spike 计划（2~3 周，可丢弃原型）

用同一组用例对比候选框架（Qt/QML、egui、Slint 或 iced 中选 2~3 个）：

- 中文 IME 输入框（候选窗定位、编辑、粘贴）；
- 10 万行虚拟化表格 + 树形资源；
- 两个原生窗口 + 联动；
- 100 信号 wgpu 自绘曲线（复用 LOD 数据接口）；
- 记录：帧率/内存、实现工作量、缺陷清单、开发体验。

### D.6 若 Go：迁移策略

- 保留 Tauri 版本作为 legacy 可运行基线，直到功能对照通过；
- 新增 `canscope-desktop` crate，复用现有领域 crate 与 `canscope-chartdata`；
- 逐面板迁移（图表 → 报文表格 → 回放 → 工程管理），双轨期维护功能对照清单；
- 每阶段以 §7 的指标和回归清单验收；保留回滚到 legacy 的能力。

### D.7 无后悔路径（当前建议）

在 Go 决策前，先实施 **P1（Rust 数据服务）**：它与 UI 技术栈无关，原生与原方案都可复用；同时完成 P0 的 Linux 实机验证。这样无论最终选择哪条路，投入都不会浪费，且决策基于实测而非预期。
