# 过帧回放（记录速率倍速）设计

> 状态：已实施并通过相关 crate 测试
> 目标文件：`crates/canscope-playback/src/playlist.rs`（核心）、`crates/canscope-app-core/src/playback.rs` 与 `session.rs`（速度类型及快照序列化）、`crates/canscope-desktop/src/ui/playback.rs`

## 1. 背景与问题

实测埋点（CDC_VHR.asc，244 万帧，32x 回放）揭示了真实瓶颈：

| 指标 | 值 | 结论 |
|---|---|---|
| `avg_driver_tick_us` | ~400µs | 8ms 预算根本没被触发，不是瓶颈 |
| `avg_append_decoded_us` | ~0.2µs | 该次未选信号，曲线为空 |
| CPU 吞吐 `frames_per_second` | ~165k 帧/s | CPU 一秒能处理 16.5 万帧 |
| 墙上发射（`frames` 字段） | ~3400 帧/s | **CPU 只用了 ~2%** |

**结论：回放不是被 CPU 卡，而是被「时间缩放保间隙」卡。** 反推文件：发射 ~3400 帧/s ÷ 32x ≈ 平均密度 ~106 帧/s，即 CDC_VHR 是约 6.4 小时、稀疏、有大量空闲间隙的录制。当前时间缩放模型把间隙也按倍速等过去，32x 仍需 ~12 分钟。

## 2. 根因：语义错位

- **当前实现**：时间缩放——媒体时间 = 墙钟 × 倍速，保留帧之间的真实间隙。稀疏长文件在 32x 下依然慢。
- **用户模型**：过帧——一条一条处理记录，不看原始时间戳，空隙直接跳过；倍速 = 每秒处理多少帧。

两者只在密集流量下近似，稀疏文件下天差地别。

## 3. 设计决策（已与用户确认）

1. **过帧**：播放位置 = 记录序号，逐条处理，跳过间隙，不等空时段。
2. **倍速 = 帧率**：`1x = 10 帧/s`（看清每一帧的基准速率，可调）；`Nx = 10 × N 帧/s`。
3. **取消 <1x**：速度范围从 `0.1..32.0` 改为 `1.0..32.0`，删除 0.1 / 0.25 / 0.5 / 0.75。
4. **「尽可能快」独立档**：不限速，按 CPU 上限过帧，与 32x 语义分开。
5. **不丢帧**：每一帧仍解析 + 解码 + 记 raw + 进 trace，只是推进节奏改变。
6. **内存满独立**：内存满三策略（丢最旧/清空/停止）与倍速无关，不做改动。

## 4. 最终语义

| 档位 | 帧率 |
|---|---|
| 1x | 10 帧/s |
| 2x | 20 帧/s |
| 4x | 40 帧/s |
| 8x | 80 帧/s |
| 16x | 160 帧/s |
| 32x | 320 帧/s |
| **尽可能快** | CPU 上限，不限速 |

## 5. 数据模型改动

```rust
// 替换 speed: f64（0.1..32.0）
enum PlaybackSpeed {
    Rate { multiplier: f64 },  // 1.0..32.0，帧率 = 10 × multiplier 帧/s
    Max,                       // 尽可能快
}

struct PlaylistEngine {
    speed: PlaybackSpeed,               // 原 speed: f64
    rate_accumulator: f64,              // 分数帧累积，平滑帧率
    last_rate_sample: Option<Instant>,  // 上一次速率采样时刻
    // 删除：playback_clock: Option<(Instant, f64)>（时间缩放锚点）
    // 保留：pending_frame / prefetched_frames / source_exhausted / global_time / global_frame_count / ...
}
```

## 6. 核心逻辑：`next_batch_timed` 按帧数发射

```rust
fn next_batch_timed(&mut self, max_count, now) {
    if state != Playing || max_count == 0 { return empty; }

    // 1. 算本 tick 该发多少帧
    let target = match self.speed {
        PlaybackSpeed::Max => usize::MAX,   // 不限速
        PlaybackSpeed::Rate { multiplier } => {
            let rate = 10.0 * multiplier;   // 帧/s
            if let Some(last) = self.last_rate_sample {
                self.rate_accumulator += (now - last).as_secs_f64() * rate;
            }
            self.last_rate_sample = Some(now);
            let n = self.rate_accumulator.floor() as usize;
            self.rate_accumulator -= n as f64;
            n
        }
    };

    // 2. 按帧数发射，不再判断 frame.timestamp <= playback_time
    let started = Instant::now();
    let mut batch = Vec::with_capacity(target.min(256));
    while batch.len() < target
        && batch.len() < max_count
        && started.elapsed() < TIMED_BATCH_BUDGET
    {
        let Some(frame) = self.take_next_frame()? else { break };
        self.global_time = Some(frame.timestamp);
        self.global_frame_count += 1;
        batch.push(frame);
    }
    // source_exhausted / 跨文件 / 循环收尾不变
    Ok(batch)
}
```

### 由此删除/简化的逻辑

- `playback_clock` 时间锚点与首帧初始化；
- `clock_time(now)`（媒体时间推进）；
- 时间戳回退的 `rebase`（按记录序推进后不再有意义）。

## 7. 不变的东西（不碰）

- **seek / 拖时间轴**：仍按时间戳，稀疏/排序索引不变；
- **进度显示**：仍用「最后发射帧时间戳 / 时长」，时间轴保持时间轴；
- **预取 + 8ms 预算 + 跨文件推进 + 循环**：保留，仅发射门槛从「时间」换成「帧数」；
- **无损**：每帧仍 parse + decode + 记 raw + 进 trace。

## 8. 「尽可能快」档的预算

`target = usize::MAX`，实际发射量被 `TIMED_BATCH_BUDGET`（8ms）封顶，保证 UI 不长时间卡死。若需更快，可单独放大该档预算（如 30ms 或不限），接受一定 UI 停顿——先按 8ms 做，留作可调旋钮。

## 9. 改动文件清单

| 文件 | 改动 |
|---|---|
| `canscope-playback/src/playlist.rs` | 新增 `PlaybackSpeed`；`rate_accumulator` / `last_rate_sample`；`next_batch_timed` 按帧数发射；`set_speed` 简化为改档 |
| `canscope-playback/src/engine.rs` | 清理残留的 `speed` 时间逻辑（若有） |
| `canscope-app-core/src/playback.rs` | `set_speed` / `tick` 传 `PlaybackSpeed`；snapshot 的 speed 表示 |
| `canscope-app-core/src/session.rs` | PlaybackSnapshot 的 speed 序列化可区分「尽可能快」，并兼容旧的数字倍速 |
| `canscope-desktop/src/ui/playback.rs` | 速度菜单：删 <1x，加「尽可能快」档 |

## 10. 验证

- 单测：1x ≈ 10 帧/s；32x ≈ 320 帧/s；「尽可能快」单 tick 能发 >1000 帧、不丢帧、顺序正确；
- 回归：seek / 循环 / step_back / 跨文件既有测试全过；
- 实测：CDC_VHR 用「尽可能快」跑，埋点日志 `frames`（墙上发射）应跳到几十万帧/s，整个文件十几秒过完。

## 11. 不做的事（明确排除）

- **不丢帧 / 不抽稀**：提速不靠跳过帧；
- **不改内存满**：内存满三策略独立；
- **不上独立播放线程（Plan B）**：先按 UI 重绘驱动 + 8ms 预算做，实测不够再评估。
