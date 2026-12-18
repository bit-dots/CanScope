# ASC 流式加载改造设计（去掉 SQLite）

> 状态：P0 已实现并验证；P1-P5 待评审后实施
> 目标文件：`crates/canscope-parser/src/asc.rs`（核心）、`crates/canscope-parser/src/asc_fast.rs`（P0 快速解析）、`crates/canscope-desktop/src/data/session_runtime.rs`（指标日志）、`crates/canscope-playback/src/engine.rs` + `playlist.rs`（批量上限修复）

## 1. 背景与目标

当前加载 ASC/CSV 的方式是把解析结果写入磁盘 SQLite 索引，之后按页读。实测（CDC_VHR.asc，222.9 MB / 2,446,403 帧）冷加载拆解如下：

| 阶段 | 耗时 | 占比 |
|---|---|---|
| `sqlite_insert_ms`（488 万次双表 INSERT） | 51.9s | 61% |
| `source_processing_ms`（纯解析） | 19.3s | 23% |
| `index_clear_ms`（重建前 DELETE 两张表） | 14.1s | 16% |
| `index_commit_ms`（落盘） | 0.16s | 0.2% |

**结论：SQLite 相关（insert + clear）占 77%，解析只占 23%。** 冷加载 46–85s 的绝大部分是 SQLite 的写入放大，而非解析。

### 目标（可量化）

- 冷加载（首次/文件变更）显著快于现状的 **46–85s**，目标为接近纯解析耗时（约 2–5s），**不设硬性 ≤3s 门槛**。
- 打开后拖时间轴 / 反复步进 / seek 做到**亚毫秒级**（用户确认此为高频操作）。
- 播放期内存 O(1)（不随帧数增长），每文件仅常驻 ~几十 KB 稀疏索引。
- 磁盘写归零。
- 对外行为不变：`CanFrameStream` / `TraceRecordStream` / `AscSource` 公开接口、过滤语义、DBC 解码、图表数据流全部保持，`PlaybackDriver` 及以上层不动。
- 不需要跨重启持久化（用户确认：快 > 下次免解析）。
- 顺带修复高倍速下 1024 帧/批上限跑不满 32x 的问题（见第 11 节）。

## 2. 总体方案

把 `AscReader` 内部的 `Mutex<Connection>`（SQLite）替换为三样东西：

1. **流式解析器**：持有 `BufReader<File>` 的游标，`next_record()` 从当前字节偏移现解析下一行，不物化任何帧。
2. **稀疏索引** `Vec<(timestamp, byte_offset)>`：打开时单遍扫描建好，供 seek 二分定位。
3. **单遍打开扫描**：打开时读一遍文件，只提取「时间戳 + 帧类型 + 通道号」算元数据并采样稀疏索引，**不解码数据字节**。

这三者取代现在 `build_index`（解析 + 双表 INSERT + 4 个索引 + DELETE + commit）整套逻辑。

## 3. 核心数据结构（Rust 伪码）

```rust
struct SparseEntry { timestamp: f64, offset: u64 }   // 16 B/条

struct StreamCursor {
    reader: BufReader<File>,      // 独立文件句柄，互不干扰
    offset: u64,                  // 当前字节偏移
    seq: u64,                     // 已消费记录数（progress 用）
    pending: Option<TraceRecord>, // seek 后预读对齐到的一帧
}

pub struct AscReader {
    metadata: StreamMetadata,
    timestamp_origin: f64,
    total_records: u64,
    can_frame_count: u64,
    lin_frame_count: u64,
    sparse_index: Vec<SparseEntry>,   // 2.44M/512 ≈ 4770 条 ≈ 76 KB
    source_path: PathBuf,
    trace: StreamCursor,   // TraceRecordStream 用（播放走这里）
    can: StreamCursor,     // CanFrameStream 用（CAN-only）
}
```

两个独立游标各自持有一个 `File` 句柄，seek 互不干扰；文件第一次扫进 OS page cache 后重复读是内存速度。这自然消灭了 `frames` / `trace_records` 双表 + 双游标 + 4 个索引的冗余。

## 4. 打开流程（单遍扫描）

```
open(path):
  1. 读头部（ASC 的 date/base 行 → start_time；CSV 表头 → 列定位）
  2. 顺序扫全文件，逐行只解析前几个字段：
       timestamp、record_type(CAN/LIN)、bus_id/channel
       累计 min/max timestamp、max_bus、can/lin 计数
       每 N 帧 push 一条 (timestamp, 当前行字节偏移) 到 sparse_index
       跳过 data 字节不解码
  3. 组装 StreamMetadata、timestamp_origin、counts
  4. 游标 seek 回文件头，就绪
```

- 这一步不解码数据、不写盘、不建 B-tree。
- 用旧解析器约 10–15s；用第 6 节重写后的解析器约 **1–2s**。
- 进度回调 `progress(N)` 保留，`LoadState::Indexing` 进度条照常工作（文案可改为 "Scanning"）。

## 5. 各操作实现映射

| 现在（SQLite） | 流式实现 |
|---|---|
| `next_record()`（seq 顺序取一帧） | 从 `trace.reader` 当前 offset 解析下一行 → `TraceRecord`，按需解析 |
| `next()`（CAN-only） | `can` 游标同上，解析后跳过 LIN 只返回 CAN |
| `seek_record(t)` | 二分 `sparse_index` 找最后一个 `< t` 检查点 → `File::seek` → 向前完整解析 ≤ N 帧 → 首个 `>= t` 帧放进 `pending` |
| `seek(t)`（CAN-only） | 同上，再跳过 LIN 直到 CAN |
| `step_back`（引擎层） | 引擎已 `seek_record(目标时间戳)` 再取一帧，走上面 seek，亚毫秒 |
| `query_page_by_filter` / `count_by_filter` | 独立游标一次全扫 + `predicate`，边扫边计数、边收集 `offset..offset+limit`（现在 count+page 两次扫，可合并成一次） |
| `query_trace_page`（含 previous_timestamp） | 全扫时记住上一行时间戳（文件序），不需 SQL 的 `seq-1` 自关联 |
| `for_each_frame(t0, t1)` | 二分定位 `t0` → 顺序解析到 `t1`，天然流式 |

`predicate(frame) -> bool` 覆盖 `FrameQuery` 全部字段（`record_type/can_id/time/bus_ids/flags/dlc/data_hex_contains`），替换 `frame_query_where` / `trace_query_where` 两段 SQL 拼接。

## 6. 解析器重写（收益的另一半）

当前 19s 解析瓶颈在于每行都分配：`BufReader::lines()` 每行一个 `String`、`split_whitespace()` 每行一个 `Vec<&str>`、逐字节 `from_str_radix`。重写目标：

- `memchr` 找 `\n` 切行，全程 `&[u8]` 零分配；
- 字段用字节切片 + 手写 token 化，不用 `split_whitespace`；
- 十六进制解码用 256 项 LUT，替代逐字节 `from_str_radix`；
- data 数组复用临时缓冲；
- 打开扫描只解析前几个字段、跳过 data。

预期吞吐从 ~128k 帧/s 提到 **500k–2M 帧/s**，2.44M 帧完整解析落到 **1.2–5s**，打开扫描 **1–2s**。

## 7. 稀疏索引细节

- 采样间隔 N 决定 seek 后最大前向解析量；N=256~512 时 seek 后补解析几百帧 ≈ **亚毫秒**。
- seek 二分用 `partition_point(|e| e.timestamp < t)` 定位检查点，边界（t 在首帧前）回退文件头。
- **非单调时间戳回退**：车载单次记录基本单调，稀疏索引成立；若遇时间戳回跳文件，seek 语义变为「文件序第一个 `>= t` 的帧」，与 SQLite 的 `ORDER BY timestamp` 略有差别。作为已声明假设记录，遇真实反例再上「排序物化」兜底。

## 8. 兼容性与删除

**保留不动**：`CanFrameStream`/`TraceRecordStream` 两个 trait 签名、`AscSource` 及其 `metadata/timestamp_origin/next/seek/…`、`open_with_cache_and_progress_and_metrics` 调用签名（`tasks.rs`、`source.rs`、`app.rs` 不感知）。`PlaybackDriver`/`PlaylistEngine` 除第 11 节外不动。

**删除**（已确认无生产调用方）：
- `rusqlite` 依赖（`bundled`，含 SQLite C 编译）与全部 SQL schema；
- `open_query_index`、`query_index_path`（死代码）；
- `AscCacheStatus`、`AscIndexMetrics` 中 SQLite 字段（`index_drop/clear/rebuild/commit/sqlite_insert`）→ 换成精简 `AscLoadMetrics { source_size, total_records, scan_ms, total_ms }`；
- 热循环里每帧 `Instant::now()` 打点（已把吞吐腰斩：code.csv 53k → code3/4 29k 帧/s）。

**同步更新**：`session_runtime.rs` 指标日志字段、`LoadState::Indexing` 文案。

## 9. 边界情况

- **LIN / CAN FD / 错误帧**：沿用现有 `parse_frame_line/parse_lin_frame_line/parse_error_frame` 判定逻辑，只把「解析出的帧」从 INSERT 改为「直接返回给游标」，逻辑复用。
- **CSV**：不重要（用户确认），ASC 优先。核心引擎是行式的，覆盖简单 CSV（逗号/分号、无引号换行）；复杂 CSV（带引号/多行字段）走一个「全量物化」兜底路径，不阻塞主方案。
- **大文件内存**：223MB 文件不物化，仅稀疏索引 ~76KB；多文件文件夹不再构成内存问题。

## 10. 内存与多文件

- 播放/浏览期运行内存 O(1)：一个 8KB 级别的 `BufReader` 缓冲 + 每文件 ~76KB 稀疏索引。
- 不再有「每文件 60MB SoA」或「每文件 650MB SQLite」的顾虑；一个文件夹里多份这种量级文件同时加载也安全。
- 无冷热之分：每次打开都是同一次 ~1–2s 扫描（放弃现状 24ms 的热缓存命中，用户已确认可接受）。

## 11. 补充修复：高倍速下的批量上限

### 问题

回放 tick 由 UI 重绘驱动（[app.rs:480-485](crates/canscope-desktop/src/app.rs#L480)，约 60Hz）。`next_batch_timed` 每 tick 内层被钳在 `min(1024)` 帧（[engine.rs:245](crates/canscope-playback/src/engine.rs#L245)、[playlist.rs:622](crates/canscope-playback/src/playlist.rs#L622) 与 [playlist.rs:732-734](crates/canscope-playback/src/playlist.rs#L732)），而 `tick` 传入的 `MAX_BATCH = 4096`（[playback.rs:19](crates/canscope-app-core/src/playback.rs#L19)）被这个 1024 钳死。

因此最大可持续回放速率 ≈ 1024 × 60 ≈ 61k 帧/s。密集流量（如 4000 帧/s 的真实总线）在 32x 下需要 ~128k 帧/s，实际只能跑到 ~15x，「跑不满 32x」。

### 修复

1. **去掉固定帧数上限，改为时间预算背压**：`next_batch_timed` 每 tick 发射「媒体时间已到」的全部帧，只受一个墙钟时间预算（默认 ~8ms）约束，而非 1024/4096 帧。预算耗尽即停，未发射的帧仍在源中、下一 tick 继续（不丢帧）。
2. **收紧逐帧拉取的调用链**：当前 `next_batch_timed` 每帧走一遍 `next_batch(1)` → `engine.next_batch(1)` → `next_record()` 的深层调用。改为一次拉取较大内批（如 256）后在本地循环，摊薄每帧开销，避免发射几千帧时被调用开销主导。
3. **保留既有语义**：`playback_time` 门控、时间戳回退重定基准、循环回绕、跨文件推进、`pending_frame` 全部不变，只把发射上限从「帧数」改成「时间预算」。
4. **预算边界**：`next_batch_timed` 看不到下游 chart append（`session_runtime.tick` → `append_decoded`），因此预算要保守（~8ms），或把预算上提到 `session_runtime.tick` 层包住 `driver.tick + append_decoded`，保证单 tick 总耗时在一个重绘帧内。
5. **语义澄清**：预算耗尽时回放变为 **CPU-bound**——媒体时间仍按墙钟 × 倍速前进，发射速率受限于解码 + 画图吞吐。这是正确的上限；若 CPU 能解 128k 帧/s，32x 即达成；否则回放按 CPU 上限运行，帧不丢。

### 验证

- 密集合成 trace 在 32x 下单 tick 能发射 >1024 帧、媒体时间跟上墙钟 × 32；
- 跨多个 tick 帧不丢失；
- 1x 行为与现有测试完全一致（`timed_playback_releases_frames_by_timestamp` 等仍通过）。

> 该修复与 SQLite→流式改造正交，可独立落地；因已涉及 reader 与引擎，一并排入。

## 12. 实施步骤（每步可验证）

| 阶段 | 内容 | 验证 |
|---|---|---|
| P0 | 独立快速行解析器（memchr + 零分配 + LUT） | 已完成：差分/扫描器测试通过；Release 合成行解析基准约 11.8M 行/s（旧解析约 4.49M 行/s） |
| P1 | `AscReader` 换成「File + 稀疏索引 + 双游标」，实现 `TraceRecordStream`/`CanFrameStream`/metadata | 现有 playback 相关单测通过 + 新增 seek/步进/循环测试 |
| P2 | 重写 query 方法为流式 `predicate` 扫描 | 现有过滤/分页/`previous_timestamp` 单测通过（SQLite 特化断言需改写，过滤语义必须一致） |
| P3 | 批量上限修复（第 11 节） | 新增高倍速密集流量测试，1x 回归测试 |
| P4 | 清理：删 rusqlite/schema/死代码/每帧打点，更新 metrics 日志 | 全量测试 + CDC_VHR.asc 实测加载耗时 |
| P5（可选） | CSV 全量物化兜底、非单调时间戳兜底 | 按需 |

P0 基准仅重复解析一条经典 CAN 合成行，不包含 ASC 文件读取、SQLite 写入或 LIN/CAN FD 错误帧；错误帧仍回退到原解析器。因此该结果证明行解析快路径超过 500k 行/s，不代表整文件冷加载已达到目标。

## 13. 风险与回退

- **seek 语义在非单调文件上的差异**（第 7 节）：低概率，有兜底。
- **复杂 CSV**（第 9 节）：不重要，ASC 优先。
- **预算参数调优**（第 11 节）：需在真实机 + 真实 trace 上标定，避免 UI 卡顿或跑不满。
- **回退**：改动集中在 `asc.rs` 一个文件 + 引擎少量改动，公开接口不变，随时可 `git` 回退；P1 前保留现有 SQLite 实现作对照基准。

## 14. 成功标准（验收）

1. CDC_VHR.asc 冷加载显著快于现状（当前 46–85s），目标为纯解析耗时（约 2–5s），不设硬性 ≤3s 门槛。
2. 打开后拖时间轴、反复步进每次操作 < 1ms。
3. 播放期内存不随帧数增长；多文件文件夹加载不 OOM。
4. 32x 高倍速 + 密集流量下媒体时间跟上墙钟（或达到 CPU 上限），帧不丢。
5. 现有 playback / 过滤 / DBC 解码 / 图表测试全部通过。

## 15. 附：对后续格式（BLF/TRC）的影响与预留

BLF/TRC 是二进制格式（`FileFormat::Blf/Trc`，Phase 2），本方案只重写**文本** reader，不涉及其解析路径，二者互补而非冲突：

- **可复用**：`CanFrameStream` / `TraceRecordStream` trait 是格式无关的；「流式 + 稀疏索引做 seek」的模式对 BLF 同样适用（BLF object header 自带时间戳与长度，object 边界即天然检查点，比 ASC 按行采样更规整）；`FrameQuery`/过滤/分页/`for_each_frame` 作用在 `CanFrame`/`TraceRecord` 上，BLF 直接复用。
- **待 BLF 接入时补的一步**：当前 `SessionState.engine` 硬编码 `PlaylistEngine<AscSource>`，`AscSource` 是唯一具体文件源。加 BLF 需引入 reader 抽象 + 按 `FileFormat` 分发——把 `AscSource` 变成 `enum FileSource { Asc(AscReader), Blf(BlfReader), .. }`（或 `Box<dyn TraceRecordStream>`），在 `open_source(path)` 按格式构造。这样 `PlaybackEngine` 泛型签名不动。
- **边界约定**：本方案不要让 `AscReader` 理解 BLF；格式分发留在 `AscSource::open` / 新 `open_source` 入口。BLF 落地只是新增一个 reader 实现 + 一个分发分支。
