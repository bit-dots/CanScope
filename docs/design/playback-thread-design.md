# 播放线程化（回放与 UI 解耦）设计

> 状态：方案（待实施）
> 目标文件：`crates/canscope-desktop/src/data/session_runtime.rs`（核心）、`crates/canscope-app-core/src/playback.rs`、`crates/canscope-desktop/src/app.rs`

## 1. 背景与目标

当前「尽可能快」稳定在 ~60k 帧/s（约 40s 过完 244 万帧的 CDC_VHR），距 CPU 上限 ~180k 帧/s 还有 ~3 倍差距。瓶颈已定位为**帧时间**（`tick_us ≈ 9ms` + `render_us ≈ 12ms`），其中 tick 被 8ms 预算封顶、render 被报文表格拖累，两者都因为**播放推进绑在 UI 重绘循环上**。

线程化的目标：

1. **去掉 8ms 预算**：播放线程独立推进，不再需要「UI 响应性护栏」，达 CPU 上限；
2. **UI 保持流畅**：UI 线程只渲染 + 发命令，不被播放拖慢；
3. **后台播放**：窗口遮挡/最小化时回放继续；
4. **为「尽可能快」和未来实时回放提供正确的架构基础**。

## 2. 总体架构：Actor 模型

```
UI 线程                                    播放线程（Actor）
────────                                    ─────────────────
渲染（报文表格/图表/面板）                    loop:
读共享状态 + 快照                              drain 命令（try_recv）
发命令 ──Sender<PlaybackCommand>──▶            推进播放（driver.tick）
                                              append 图表 + 报文日志
                                              节流发布快照
                                                    │
              共享数据（Arc + RwLock）◀──────────────┘
              ChartDataStore / FrameLog / SessionSnapshot
```

- **播放线程**独占 `PlaybackDriver`；
- **UI 线程**通过 `mpsc::Sender<PlaybackCommand>` 发命令、读共享状态渲染；
- **共享数据**用 `Arc + parking_lot::RwLock`（图表已经是，其余补齐）。

## 3. 谁拥有什么

| 状态 | 归属 | 说明 |
|---|---|---|
| `PlaybackDriver`（含 `SessionState`/引擎） | 播放线程独占 | 不再被 UI 直接调用 |
| `ChartDataStore` | 共享 `Arc<RwLock<…>>` | 已是，不改 |
| `FrameLog` | 共享 `Arc<RwLock<…>>` | 从「SessionRuntime 独占」改成共享 |
| `SessionSnapshot` | 共享 `Arc<RwLock<…>>` | 播放线程节流发布，UI 读 |
| 命令通道 | `mpsc::channel<PlaybackCommand>` | UI 发、播放线程收 |

## 4. 命令通道

新增 `PlaybackCommand`（播放控制 + 状态设置统一走通道）：

```rust
enum PlaybackCommand {
    Play,
    Pause,
    Stop,
    SeekTo(f64),
    SetSpeed(PlaybackSpeed),
    SetLoop(bool),
    SetPlaybackMode(PlaybackMode),
    SetLoopScope(LoopScope),
    // DBC / 信号（解析后的数据，不在通道内做 I/O）
    ImportParsedDbc(PathBuf, Dbc),
    RemoveDbc(PathBuf),
    BindDbc(u8, bool, Vec<PathBuf>),
    SetChartSignals(BTreeSet<SeriesKey>),
    // 播放列表增删改
    AddSource(AscReader, PathBuf),
    RemoveEntry(usize),
    ReorderEntry(usize, usize),
    ToggleEntry(usize, bool),
    SetEntryOffsets(usize, f64, Option<f64>),
}
```

原则：**通道里只传已解析/已构造的数据**（DBC 已在后台解析好、`AscReader` 已建好），不在播放线程里做磁盘 I/O 或解析。

## 5. 播放线程循环

```rust
loop {
    // 1. 排空命令（非阻塞）
    while let Ok(cmd) = receiver.try_recv() {
        driver.apply(cmd)?;
    }

    // 2. 推进播放（若在播放）
    if playing {
        let tick = driver.tick(Instant::now())?;   // 无 8ms 预算（或预算大幅放大）
        store.write().append_batch(&group_decoded(&tick.decoded))?;  // 图表
        frame_log.write().append_batch(&tick.frames, &driver);       // 报文
        apply_memory_pressure_policy();              // 内存满策略
    }

    // 3. 节流发布快照（~60Hz，不每 tick 发）
    if last_publish.elapsed() >= PUBLISH_INTERVAL {
        *snapshot.write() = driver.session.snapshot();
        last_publish = Instant::now();
    }

    // 4. 睡眠/等待（避免忙等）
    let sleep = match speed {
        Max => Duration::ZERO,          // 尽可能快：紧循环（CPU-bound 是预期）
        Rate { multiplier } => Duration::from_millis(1),  // 固定速率：短睡，速率由 rate_accumulator 控制
    };
    if !playing {
        // 不播放时阻塞等命令（recv_timeout），避免空转
        let _ = receiver.recv_timeout(Duration::from_millis(50));
    } else if !sleep.is_zero() {
        std::thread::sleep(sleep);
    }
}
```

- `next_batch_timed` 的 `TIMED_BATCH_BUDGET`（8ms）在 `Max` 档下**去掉或大幅放大**，因为 UI 已解耦；
- `Rate` 档的精确帧率由现有 `rate_accumulator` + `last_rate_sample` 控制，循环短睡即可。

## 6. UI 改造

- `SessionRuntime` 拆成「UI 门面」：持 `Sender<PlaybackCommand>` + 共享 `ChartDataStore`/`FrameLog`/`SessionSnapshot`；
- 命令方法（`play/pause/stop/seek/speed/...`）改为 `sender.send(cmd)`；
- 渲染读共享数据：报文表格读 `frame_log.read()` 的 clone、图表读 `store.read()`、状态读 `snapshot.read()`；
- `app.rs` 里删除 `if playing { session.tick(now) }` 这行——播放不再由 UI 驱动。

## 7. DBC 与项目状态（关键难点）

`PlaybackDriver` 里的 DBC 注册表与引擎的 `dbcs` 深度耦合，且解码发生在 `driver.tick` 内。处理方式：

- **DBC 解析仍留在 UI/后台**（现状已是后台解析 `parsed_dbcs`）；
- 解析结果通过 `ImportParsedDbc/BindDbc/SetChartSignals` 等命令发给播放线程，由线程应用到引擎；
- 好处：DBC 状态单一所有权（播放线程），无并发写。

## 8. 内存满策略归属

`apply_memory_pressure_policy`（淘汰最旧/清空/停止）既碰图表又碰报文日志，且要能 `pause()` 回放——**移到播放线程**，在每次 append 后检查一次（采样节流沿用现状）。

## 9. 报文表格渲染

线程化后 UI 仍要渲染报文表格。当前 O(n) 已修复、`table_body ≈ 4.8ms` 仍存在；若 UI 目标 60fps，需给报文表格加**刷新节流**（`refresh_display_snapshot` 已有 `refresh_rate` 上限 30Hz，可继续下调或虚拟化）。此点与线程化并行，但非阻塞项。

## 10. 改动文件清单

| 文件 | 改动 |
|---|---|
| `canscope-desktop/src/data/session_runtime.rs` | 拆成 UI 门面 + 播放 Actor；`FrameLog` 改共享；命令方法改发通道 |
| `canscope-app-core/src/playback.rs` | 抽取 `PlaybackCommand` + `driver.apply(cmd)`；tick 去掉/放宽 8ms 预算 |
| `canscope-app-core/src/session.rs` | `SessionSnapshot` 共享化（若需要） |
| `canscope-desktop/src/app.rs` | 删除 UI 驱动的 `session.tick`；改读共享快照 |

## 11. 风险与回退

- **并发正确性**：图表/报文日志/快照三处共享，需保证锁粒度（用 `parking_lot::RwLock`，读多写少）；
- **命令延迟**：seek/暂停等命令有通道往返延迟（<1ms），对交互可忽略；
- **DBC 耦合**：DBC 命令化是最易出错处，需单测覆盖「导入→绑定→解码」链路；
- **回退**：改动集中在 `session_runtime.rs`，公开 UI 接口尽量不变；若线程化引入竞态，可整体回退到「UI 驱动 tick」版本。

## 12. 验证

1. 单测：命令通道 round-trip、快照节流发布、DBC 命令化链路、暂停/停止/seek 响应正确；
2. 实测：「尽可能快」发射速率从 ~60k 提到 ~180k（CPU 上限），UI 保持 60fps，窗口遮挡时播放继续；
3. 回归：内存满三策略、报文表格、图表解码、播放列表增删改全过。
