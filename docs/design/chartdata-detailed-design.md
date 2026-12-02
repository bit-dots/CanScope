# canscope-chartdata 详细设计（N1）

> 版本：1.0
> 日期：2026-12-01
> 状态：**详细设计（待评审）** —— N1 实现以此为准
> 上位文档：[egui-implementation-plan.md](egui-implementation-plan.md) §8、[native-desktop-architecture.md](native-desktop-architecture.md) §4
> 范围：仅 `canscope-chartdata` crate；不含 UI、渲染器、回放接入（后者在 N2/N3）

---

## 1. 范围与目标

### 1.1 目标

为原生版曲线提供进程内数据服务：

1. **追加式存储**：按信号保存解码后的 `(timestamp, value)`，写入时增量维护 LOD；
2. **多级 LOD**：渲染查询只需返回与像素宽度匹配的 min/max 桶；
3. **内存预算**：按可用内存淘汰最旧数据，支持暂停/测量 pin；
4. **精确点查**：游标/测量/枚举读取原始样本，不走聚合；
5. **可测试、可基准**：准确性与性能均有自动化验证。

### 1.2 非目标（N1）

- 不做磁盘持久化（曲线历史是会话数据）；
- 不做 UI/渲染（N2/N3）；
- 不做跨进程/跨窗口 IPC（单进程直接调用）；
- 不在本期实现多线程分片/无锁结构（先用简单锁，基准后决定）。

---

## 2. 数据模型

### 2.1 标识与元数据

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SeriesKey {
    pub bus_id: u8,
    pub can_id: u32,
    pub is_extended: bool,
    pub signal_name: Box<str>,   // 与 chartSignalKey 一致；支持任意 Unicode
}

#[derive(Clone, Debug)]
pub struct SeriesMeta {
    pub unit: Box<str>,
    pub physical_min: Option<f64>,
    pub physical_max: Option<f64>,
    pub precision: Precision,    // 默认 F32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    F32, // 默认：值 f32，时间戳相对毫秒 f32
    F64, // 高精度：值 f64，时间戳相对毫秒 f64
}
```

- 键与前端 `chartSignalKey(busId, canId, isExtended, signalName)` 语义一致；
- 信号名可能包含任意中文/特殊字符，不假设字符集；
- `SeriesMeta` 在首次 append 时注册，后续不一致返回错误。

### 2.2 分块（Chunk）

```rust
const CHUNK_CAPACITY: usize = 16_384;        // 2^14，便于 LOD 对齐
const CHUNK_TIME_SPAN_MS: f64 = 164_000.0;   // 164s，限制 f32 相对毫秒误差

pub struct Chunk {
    pub base_ts: f64,              // 绝对时间（秒），块内时间基准
    pub len: usize,                // 已写入样本数
    pub raw: RawColumn,            // F32/F64 原始列（见 §2.4）
    pub lod: Vec<LodLevel>,        // 见 §3
    pub pin_count: u32,            // 暂停/测量 pin 计数
}
```

- **时间戳**：绝对秒 `f64` 作为块基准，块内用 `f32` 毫秒（相对）。
  - 精度：16,384 样本、100Hz ≈ 164s 块；`f32` 在 164s（164,000ms）处的 ULP ≈ 0.02ms；对 10ms 级信号足够。
  - 单块时间跨度上限约 164s @100Hz；更高采样率（1kHz）约 16s，精度更好。
  - `Precision::F64` 时使用 `Vec<f64>` 存 `ts_ms` 与 `values`（实现为一个枚举或独立字段，见 §2.4）。
- **容量**：上限 16,384 样本，但**按需懒增长**，不在建块时预分配满容量。慢速/稀疏信号会在时间封块下产生很多小块，满容量预分配会浪费大量内存（1Hz 信号的实测差异可达数十倍）。
- **时间跨度**：除样本数上限外，块时间跨度超过 **164s** 也封块，保证块内 `f32` 相对毫秒误差不超过约 0.02ms。
- **追加顺序**：要求同一信号时间戳单调不降（回放保证）。乱序样本返回错误并计数；允许相等时间戳（重复采样）。
- **块边界**：块满或超过时间跨度后 seal，创建新块，新块 `base_ts = 下一个样本时间`。

### 2.3 精度取舍

| 项 | 默认 | 说明 |
|---|---|---|
| 值 | `f32` | 相对误差 ~1e-7；CAN 物理值量程足够 |
| 时间戳 | `f32` 相对毫秒 | 块内误差 ≤ ~0.02ms（100Hz、164s 块） |
| 高精度信号 | `Precision::F64` | 值 f64 + 相对毫秒 f64；用于对测量精度极敏感的信号 |

- 游标读数、ΔT、枚举解析一律查**原始样本**；
- 文档化误差上界，验收时以真实信号量程验证。

### 2.4 高精度存储策略

为保持主路径简单，N1 采用：

```rust
enum RawColumn {
    F32 { ts_ms: Vec<f32>, values: Vec<f32> },
    F64 { ts_ms: Vec<f64>, values: Vec<f64> },
}
```

`Precision::F32` 为默认；`F64` 仅对显式标记的信号启用。LOD 桶始终使用 f32（渲染精度足够），但桶时间来自原始时间戳。

---

## 3. LOD（多级 min/max）

### 3.1 层级定义

- 每块独立维护 LOD（块级金字塔）：
  - level 0：原始样本；
  - level `l ≥ 1`：桶大小 `B_l = 4^l`（4, 16, 64, 256, 1024, 4096, 16384）。
  - 最大层级由 `CHUNK_CAPACITY` 决定（level 7 = 16384 = 1 桶/块）。
- 桶结构：

```rust
#[repr(C)]
pub struct LodBucket {
    pub start_ms: f32, // 桶内第一个样本相对块基准的毫秒
    pub min: f32,
    pub max: f32,
}
```

- 桶按样本索引对齐：块内第 `i` 个样本属于 level `l` 的桶 `i / B_l`；
- 桶的 `start_ms` 取桶内第一个样本时间（渲染时可据此定位；桶宽由层级/采样分布推导，渲染器可用相邻桶间隔或固定像素宽）；
- 部分桶（当前块末尾）只包含已写入样本，查询时按现有数据返回。

### 3.2 增量维护

append 第 `i` 个样本后，对每个 level `l`：

- `bucket_idx = i / B_l`；
- 若该桶为新建（`bucket_idx * B_l == i`）：`min = max = v`，`start_ms = ts_ms`；
- 否则：`min = min(min, v)`，`max = max(max, v)`。

复杂度 O(log₄ capacity) ≈ 7 次/样本；10k 样本/s 下开销可忽略。

### 3.3 查询与选层

- 查询请求按信号给出 `max_points`（该信号最多返回的桶数）与可选 `level`：

```rust
pub struct WindowRequest<'a> {
    pub series: &'a [SeriesKey],
    pub t0: f64,
    pub t1: f64,
    pub max_points_per_series: u32,
    pub level: Option<u8>, // None：按 max_points 自动选层
}
```

- 自动选层：对每个与 `[t0, t1]` 相交的块，计算各级在当前范围内的桶数；选择**满足"每条信号的最大桶数 ≤ `max_points`"的最细层级**（不是所有信号桶数求和）；若无满足，取最粗层级。
- 实现上每层的可见桶数用**上下界二分**直接计算，不逐桶遍历；查询结果也只拷贝窗口内的桶。
- 返回结构：

```rust
pub enum SeriesWindow {
    /// 原始样本；ts_ms 相对 WindowData.base_ts（= 请求 t0）
    /// values 使用 f64，保证 Precision::F64 信号不丢精度
    Raw { ts_ms: Vec<f32>, values: Vec<f64> },
    /// LOD 桶；start_ms 相对 WindowData.base_ts（= 请求 t0）
    Lod { buckets: Vec<LodBucket> },
    Empty,
}

pub struct WindowData {
    pub base_ts: f64,            // = 请求 t0，输出时间戳的相对基准
    pub level: u8,               // 实际使用的层级（全部信号统一）
    pub series: Vec<SeriesWindow>,
    // 内部另有 raw/lod 缓冲池（私有字段），用于跨查询复用 Vec 容量
}
```

- **输出时间基准统一为请求 `t0`**：块内时间戳先转绝对秒，再减去 `t0` 转回 f32 毫秒。这样在一个可见窗口内（通常秒~分钟级）`f32` 毫秒精度远高于显示需求；避免跨小时窗口的相对毫秒精度下降。

- **统一层级**：一次查询内所有信号使用同一 level，便于渲染 x 轴与预算控制；若单信号数据量差异极大，可在后续版本支持按信号层级（N1.1 可选）。
- **边界桶**：窗口边缘的桶可能只覆盖部分时间范围；渲染 min/max 时可保守包含（只增加少量像素），精确值走点查。
- **跨块合并**：按块遍历，追加到输出缓冲；块与块之间不合并桶（每块独立），渲染时按时间顺序绘制即可。
- **拷贝策略**：查询把结果复制到调用方提供的 `WindowData` 缓冲中。实现内部维护 raw/lod 缓冲池：每次 `prepare` 回收上轮结果的 `Vec`，查询时 `take_*_buffers` 复用容量，避免每帧重新分配。复制量与渲染上传量同量级（约 1.8MB/帧 @150k 点），可接受；后续若成为瓶颈再引入切片借用 API。

### 3.4 原始查询（高倍放大）

- `level = 0` 或 `max_points` 大于范围内原始样本数时返回原始样本；
- 返回 `SeriesWindow::Raw`：时间戳相对 `request.t0` 转换为 f32 毫秒（可见窗口内精度足够），值为 f64（保留 F64 信号精度）。
- 原始查询用于：高倍放大、游标吸附、测量点定位。

---

## 4. 存储与追加

### 4.1 结构

```rust
pub struct ChartDataStore {
    series: HashMap<SeriesKey, SeriesStore>,
    budget: MemoryBudget,
    pins: Vec<Pin>,
    version: u64,
}

pub struct SeriesStore {
    meta: SeriesMeta,
    chunks: VecDeque<Chunk>,
    last_ts: Option<f64>,
    total_samples: u64,
    bytes_raw: u64,
    bytes_lod: u64,
    pin_count: u32,
}
```

- `HashMap<SeriesKey, SeriesStore>`：信号数量级 ~百；查找开销可忽略；
- `VecDeque<Chunk>`：旧块在前，便于从头部淘汰；
- `version`：每次 append/evict 递增，供 UI 判断是否需要重查。

### 4.2 追加 API

```rust
impl ChartDataStore {
    pub fn register(&self, key: SeriesKey, meta: SeriesMeta) -> Result<(), AppendError>;
    pub fn append(&self, key: &SeriesKey, samples: &[(f64, f32)]) -> Result<(), AppendError>;
    pub fn append_batch(&self, batch: &[(SeriesKey, Vec<(f64, f32)>)]) -> Result<(), AppendError>;
    pub fn append_f64(&self, key: &SeriesKey, samples: &[(f64, f64)]) -> Result<(), AppendError>;
    pub fn append_batch_f64(&self, batch: &[(SeriesKey, Vec<(f64, f64)>)]) -> Result<(), AppendError>;
}
```

- 批量追加：同一帧解码出的多个信号一次加锁，减少锁竞争；
- **先校验后写入**：一批数据先完整校验（信号已注册、精度匹配、批内/跨批时间单调不降），全部通过后才写入；校验失败返回错误，**不产生部分写入**；
- f32 接口只接受 `Precision::F32` 信号，f64 接口只接受 `Precision::F64` 信号，混用返回 `PrecisionMismatch`；
- 错误：`OutOfOrder { last, got }`、`UnknownSeries`、`MetaMismatch`、`PrecisionMismatch`；乱序次数暴露在 `SessionInfo.out_of_order_count`。

### 4.3 回放接入（N2 使用）

- 回放解码每帧产生若干 `(signal, value)`；按帧批量调用 `append_batch`；
- `t` 为播放时间轴秒（与曲线/暂停/测量一致）；
- 多文件/多通道偏移在回放层已归一化，不在此层处理。

---

## 5. 内存预算与淘汰

### 5.1 预算

```rust
pub struct MemoryBudget {
    pub raw_limit_bytes: u64,   // 原始数据上限（含 LOD？见下）
    pub total_limit_bytes: u64, // 原始 + LOD + 归档
}
```

- 默认值：`min(可用内存 × 25%, 2GB)`，下限 256MB；通过 `set_budget` 覆盖；
- 可用内存来源：`sysinfo`（新增依赖）或由 app 传入；N1 先用 `sysinfo`；
- 统计口径：按**实际元素数**计费（raw/桶 `len × size_of<T>()`），追加时增量累加、淘汰时整块扣减；懒增长下 capacity 可能略高于 len（最多约 2×），因此统计会略微低估实际分配，属已知偏差。

### 5.2 淘汰策略

- 触发：每次 append 后检查 `bytes_total > total_limit`；
- 顺序：按 `chunk.base_ts` 从旧到新淘汰；跳过 `pin_count > 0` 的块；
- 淘汰单位：整块（不拆分）；
- 若所有块均被 pin，允许短暂超预算，并在 `SessionInfo` 标记 `over_budget=true`；
- 淘汰后更新 `bytes_*` 与 `version`。

### 5.3 长期聚合（N1b，可选）

- 原始块被淘汰前，可将其样本归并到 **归档序列**（每信号 1s/1min 桶），保留更长时间；
- 归档结构与 LOD 桶相同，单独占用预算；
- **N1 首版先不实现归档**，接口预留（`archive: Option<ArchiveStore>`）；若内存压力下"旧数据完全消失"不可接受，再作为 N1b 实施。

### 5.4 Pin（暂停/测量）

```rust
pub struct PinToken(u64);

impl ChartDataStore {
    pub fn pin_range(&mut self, series: &[SeriesKey], t0: f64, t1: f64) -> PinToken;
    pub fn release_pin(&mut self, token: PinToken);
}
```

- pin 记录 `(token, series, t0, t1)`；对与范围相交的块 `pin_count += 1`；
- 释放时递减；pin 块不能被淘汰；
- 暂停视图、测量游标持有 pin，恢复/关闭时释放；
- Pin 只影响淘汰，不影响查询/追加。

### 5.5 SessionInfo

```rust
pub struct SessionInfo {
    pub series_count: usize,
    pub total_samples: u64,
    pub raw_bytes: u64,
    pub lod_bytes: u64,
    pub archive_bytes: u64,
    pub budget_bytes: u64,
    pub over_budget: bool,
    pub version: u64,
    pub out_of_order_count: u64,
}
```

供状态栏显示缓存占用与告警。

---

## 6. 查询与点查

### 6.1 窗口查询 API

```rust
impl ChartDataStore {
    pub fn query_window(
        &self,
        request: &WindowRequest<'_>,
        out: &mut WindowData,   // 复用缓冲，避免每帧分配
    ) -> Result<(), QueryError>;

    pub fn value_at(
        &self,
        key: &SeriesKey,
        t: f64,
        direction: Direction,   // Before / After / Nearest
    ) -> Option<Sample>;
}

pub struct Sample { pub timestamp: f64, pub value: f64 }
pub enum Direction { Before, After, Nearest }
```

- `query_window` 在 `RwLock` 读锁下执行；`out` 由调用方持有并复用（内部 raw/lod 缓冲池）；
- `value_at` 在原始样本上二分查找（跨块 + 块内二分），不查 LOD；
- 返回的时间均为绝对秒（`base_ts + ts_ms/1000`），由调用方用于坐标/显示。

### 6.2 并发模型

- `ChartDataStore` 由 `parking_lot::RwLock` 保护（或 `std::sync::RwLock`）：
  - UI 线程：`query_window` / `value_at`（读锁）；
  - 回放线程：`append_batch`（写锁）；
  - 管理操作（预算、pin）：写锁。
- 写锁持有时间目标 < 1ms（批量追加）；读锁下查询目标 ≤ 4ms；
- N1 先测量；若写锁导致回放抖动，再考虑：
  - 每信号分片锁；或
  - 单写线程 + `arc-swap` 快照；或
  - 双缓冲。

---

## 7. 精度与边界语义

- 时间单调不降；相等时间戳视为两次采样，查询 `nearest` 规则定义为优先较早样本（与前端 `nearestChartPoint` 的 `<=` 语义一致）；
- `value_at(Before)`：返回 `t` 之前（含相等）最近的样本；`After`：之后（含相等）；`Nearest`：距离相同取较早；
- 窗口边界：`t0`/`t1` 闭区间；level 桶按块内样本索引，跨块不合并；
- 窗口查询若某信号无数据返回 `SeriesWindow::Empty`；
- 时间戳转换：内部 `chunk.base_ts + ts_ms as f64 / 1000.0`；查询输出统一减去 `request.t0` 再转 f32 毫秒；误差在可见窗口内远小于显示精度；
- 原始查询的**值**始终为 `f64`；时间戳为相对 `t0` 的 `f32` 毫秒。

---

## 8. 内存与性能估算

### 8.1 数据量

- 100 信号 × 100Hz × 1h = 36M 样本；
- 原始：`f32` 值 + `f32` 相对毫秒 = 8B/样本 → 288MB；
- LOD：桶总量约为原始样本的 `1/4 + 1/16 + … = 1/3`；桶 12B → 约 144MB；
- 合计约 432MB/小时（不含块/结构开销）；3h 约 1.3GB → 需要预算淘汰或归档。

### 8.2 查询成本

- 2000px 窗口、100 信号、每信号 ~2000 桶：
  - 返回数据约 100 × 2000 × 12B = 2.4MB（复制 + GPU 上传）；
  - 遍历：每块/每层二分 + 线性拷贝；目标 p95 ≤ 4ms；
- 追加：10k 样本/s × 7 层级更新 ≈ 70k 次小操作/s，远低于预算。

### 8.3 基准目标

| 项 | 目标 |
|---|---|
| `query_window` 100 信号 × 2000 桶 | p95 ≤ 4ms |
| `value_at` | p95 ≤ 20µs |
| `append_batch`（单批 1000 样本） | p95 ≤ 1ms |
| LOD 正确性 | 与暴力 min/max 完全一致 |
| 淘汰/pin | 不淘汰 pinned 块；预算恢复 |

### 8.4 实测结果（2026-12-02，Release，本机）

> 使用临时独立计时程序（不依赖 criterion）验证；场景为 100 信号 × 100,000 样本（100Hz × 1000s），2GB 预算。

| 项 | 结果 |
|---|---|
| 追加 | 1,000 万样本 674ms ≈ **1,480 万样本/s** |
| 远端全窗查询（level 3，15.6 万桶） | p50 1.06ms，**p95 1.33ms**，p99 1.49ms |
| 60s 窗口查询（level 1） | p50 0.46ms，**p95 0.51ms** |
| `value_at` | p50 0.54µs，**p95 0.62µs** |
| 稀疏场景（100 信号 × 1Hz × 3h） | raw 8.4MB + LOD 4.6MB = **13MB**（懒增长生效） |

结论：查询、追加、点查与稀疏内存均满足 N1 验收目标。criterion 基准在当前 CLI 沙箱环境启动会阻塞（`Criterion::default → Command::output`），需在普通终端运行。

---

## 9. 模块与代码结构

```
crates/canscope-chartdata/
  Cargo.toml
  src/lib.rs        // 导出 API
  src/key.rs        // SeriesKey / SeriesMeta / Precision
  src/chunk.rs      // Chunk、append、LOD 增量维护
  src/lod.rs        // LodLevel/LodBucket、选层
  src/store.rs      // ChartDataStore、SeriesStore、append/query
  src/query.rs      // WindowRequest/WindowData、缓冲复用
  src/budget.rs     // 内存预算、淘汰、Pin
  src/error.rs      // AppendError/QueryError
  tests/            // 属性测试（LOD vs 暴力）
  benches/          // criterion 基准
```

依赖：

- `parking_lot`（锁）、`sysinfo`（可用内存）、`proptest`（dev）、`criterion`（dev）；
- 不依赖 egui/wgpu/回放 crate（保持可独立测试）。

---

## 10. 测试计划

### 10.1 单元 / 属性测试

1. 追加与分块：容量边界、跨块查询、空块、重复时间戳；
2. 乱序检测：返回错误并计数，数据不被破坏；
3. LOD 正确性（属性测试）：随机样本序列，逐层与暴力 min/max 对照；
4. 选层：不同 `max_points` 返回桶数 ≤ 上限且尽量细；
5. 窗口边界：`t0/t1` 落在样本/桶边缘、仅覆盖部分块；
6. `value_at` 三种方向与相等时间戳；
7. 预算淘汰：写入超预算、最旧块被淘汰、版本递增；
8. pin：pin 范围不被淘汰，释放后可淘汰；
9. 精度：`F32`/`F64` 信号的时间戳/数值误差在文档范围内。

### 10.2 基准（criterion）

- 合成数据（复用 spike 的生成思路）：
  - 100 信号 × 100Hz × 1h；
  - `query_window` 在 2000 桶/信号；
  - `value_at` 随机点；
  - `append_batch` 10k 样本/s 持续写入。
- 记录 p50/p95、内存（`SessionInfo`）。

---

## 11. 实施步骤（建议顺序）

| 步骤 | 内容 | 验收 |
|---|---|---|
| 1 | `key.rs` + `chunk.rs`：追加、分块、原始数组 | 分块/边界单测通过 |
| 2 | `lod.rs` + 增量维护 | LOD 属性测试与暴力一致 |
| 3 | `query.rs`：窗口查询、选层、缓冲复用 | 查询正确性 + 基准雏形 |
| 4 | `store.rs`：多信号、批量追加、版本号 | 多信号/乱序/元数据单测 |
| 5 | `budget.rs`：预算、淘汰、pin | 淘汰/pin 单测 |
| 6 | 基准与调优 | 达到 §8.3 目标 |
| 7 | （可选）归档层 N1b | 按需 |

---

## 12. 待定决策

| 编号 | 决策点 | 建议 |
|---|---|---|
| C1 | 块容量 | 16,384 样本（2^14）；基准后调整 |
| C2 | LOD 比例 | 每级 ×4（4,16,64…）；基准后调整 |
| C3 | 查询是否统一层级 | N1 统一；若单信号差异大再加按信号层级 |
| C4 | 拷贝 vs 切片 API | N1 拷贝到复用缓冲；瓶颈后再切片 |
| C5 | 归档层（N1b） | 首版不做；内存压力/长期概览需要时再加 |
| C6 | 锁策略 | 先用 RwLock；基准显示写锁抖动再优化 |
| C7 | 高精度信号判定 | 由 app 按信号配置 `Precision::F64`；默认 F32 |
| C8 | 预算默认值 | `min(可用×25%, 2GB)`，下限 256MB |

---

## 附录 A：与上位文档的对应

| 上位文档要求 | 本设计 |
|---|---|
| 列式分块存储 | §2.2 |
| 时间戳/值精度 | §2.3/§2.4 |
| 多级 min/max LOD | §3 |
| 预算淘汰/长期聚合 | §5（归档为 N1b） |
| 原始点查 | §6.1 |
| 暂停 pin | §5.4 |
| 进程内查询 API | §6 |
| 性能预算 | §8 |

## 附录 B：术语

- **块（Chunk）**：固定容量的连续样本段，独立维护 LOD；
- **层级（Level）**：LOD 桶大小的指数，0 为原始；
- **Pin**：暂停/测量期间阻止块被淘汰的引用；
- **WindowData**：一次窗口查询的输出缓冲，跨帧复用。
