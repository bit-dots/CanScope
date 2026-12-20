内存压力管理 · 完整设计
目标文件：crates/canscope-desktop/src/data/session_runtime.rs（核心）、crates/canscope-app-core/src/settings.rs、crates/canscope-chartdata/src/*（补一个淘汰方法）、crates/canscope-desktop/src/ui/statusbar.rs + ui/settings.rs（文案/接线）

1. 背景与问题
当前「内存满」是三套彼此冲突的东西：

曲线满 = raw+lod >= 3/4 预算（字节）
trace 满 = 行数 >= 200_000（行数）
「自动」预算 = 启动时取一次 系统可用/4 快照，之后不再变
两个单位、两个阈值、静态快照，却都叫「内存满」。真实情况是应用整体内存占用（RSS）随播放增长，外界只关心这一个数。

2. 设计原则
应用作为整体：对外唯一表现是本进程内存占用；内部怎么划分不对外暴露。
单一概念：「内存压力」= 内存占用越过某条线；只有这一个判定。
单一动作：压力来了就淘汰「丢了还能重算」的最旧数据（曲线 + trace）。
信号按设置选：手动档看本进程 RSS，自动档看系统可用内存。
mmap 先不做：留作「淘汰不降 RSS」时的补丁。
3. 统一模型

内存压力（唯一概念）
  ├─ 手动档（memory_limit_mb = Some(x)）：信号 = 本进程 RSS >= x
  └─ 自动档（memory_limit_mb = None）  ：信号 = 系统可用内存 < 低水位（实时）

动作（full_policy，唯一）
  ├─ evict-oldest（默认）：淘汰最旧曲线 + 最旧 trace，直到压力解除
  ├─ clear-all           ：清空曲线 + trace
  └─ stop-measurement    ：暂停回放
对外永远只说一件事：内存占用涨到线了，就丢最旧的数据把它压回去。

4. 信号（按设置二选一）
实现备注：当前进程 RSS 读取复用项目已有的 sysinfo 依赖；曲线淘汰按最旧时间顺序跳过 pinned chunk。
设置	信号	需要的能力
手动 Some(x)	本进程 RSS ≥ x MB	新增 current_process_rss_bytes()
自动 None	系统可用内存 < 1GB（低水位）	现有 available_system_memory_bytes()，改成实时周期采样
手动档：current_process_rss_bytes() 跨平台实现，与现有 available_system_memory_bytes() 同套路（macOS mach_task_basic_info.resident_size / Linux /proc/self/statm / Windows GetProcessMemoryInfo）。
自动档：删掉 MemoryBudget::default_budget() 的「启动快照」语义，改成压力判定时实时读一次系统可用内存（statusbar 已有 SYSTEM_MEMORY_WARNING_BYTES = 1GB 低水位）。
5. 动作（淘汰什么）
只有「可重算」数据能淘汰：

曲线采样：新增 ChartDataStore::evict_before(timestamp)（或 evict_oldest(fraction)），丢掉最旧时间段的采样。
trace 帧：FrameLog::evict_oldest() 已有，补一个按条数批量淘汰的版本。
不可淘汰（动作不碰）：稀疏/排序索引、DBC 注册表、播放列表/项目状态——它们是工作状态，碰了功能就退化。若实测发现「可淘汰数据已清空但 RSS 仍高」，说明是索引/DBC 占的，那是另一个独立问题（索引压缩/mmap），不走这条淘汰路径。

6. 自调节（内部软顶，非「满」信号）
曲线 LOD 解耦和 trace 滑动窗口继续各自自封顶，防止无限增长：

曲线：store.set_budget(...) 仍保留，作为「追加时增量解耦」的软目标——手动档 = x MB，自动档 = 可用/4（实时）。它不是「满」信号。
trace：固定 FRAME_LOG_LIMIT = 200_000 滑动窗口，自行逐条淘汰。不再按 1/4 预算折算。
删除 3/4 + 1/4 切分。frame_log.set_limit(...) 那行删掉，FrameLog 保持默认 200k。

7. 防抖
采样频率：压力信号不要每帧测（RSS 读取有开销），每个固定周期（如 500ms–1s）或每 N tick 测一次。
滞回：触发与解除用两条线，避免在阈值附近反复抖动——手动档 触发 RSS≥x、解除 RSS<0.9x；自动档 触发 可用<1GB、解除 可用>1.2GB。
单次淘汰量：evict-oldest 每次淘汰最旧约 10–25% 的时间段（不是一次清空），逐步压回，避免波形突变。
8. 具体改动
① session_runtime.rs

configure_cache：只存 cache_limit_mb 与 full_policy；store.set_budget（曲线软顶）按上面第 6 节；删除 3/4–1/4 与 frame_log.set_limit；cache_limit_bytes() 保留供 statusbar。
新增 fn memory_pressure(&self) -> bool：按档判定（RSS / 系统可用），含采样节流与滞回。
重写 apply_cache_full_policy：if !memory_pressure() return；再按 full_policy 执行 evict_oldest / clear / pause。
新增/复用 cache_used_bytes()（曲线 raw+lod + trace 字节），供 statusbar 展示（现状 statusbar 已经这么算，收敛到这一个方法）。
② canscope-chartdata

新增 evict_before(timestamp)（丢弃早于某时间戳的采样及其 LOD），供 evict-oldest 调用。
③ settings.rs（app-core）

字段保持 memory_limit_mb（语义已是「内存上限」，命名不再改）；full_policy 不变。
④ UI（ui/settings.rs / ui/statusbar.rs）

设置面板文案："内存使用" → "内存使用" 保持，"自定义内存上限" 保持，说明 "配置报文和曲线数据的内存缓存行为" → "达到内存上限时，淘汰最旧的报文与曲线数据"。
statusbar 已有「缓存占用 + 低系统内存告警」，接线到统一的 cache_used_bytes()/cache_limit_bytes() 即可，文案微调为「内存占用」。
⑤ 删除/简化

CacheFullPolicy::from_setting 保留（三策略不变）。
删除 frame_log.is_full() 作为「满」信号的用法（保留方法给自封顶用）。
MemoryBudget::default_budget() 的启动快照不再作为压力信号来源，仅作为自动档曲线软顶的实时取值。
9. 需要更新的既有测试
custom_cache_settings_configure_budgets_and_full_policy（session_runtime.rs:1302）：删掉 3/4 预算、frame_log.limit == 16384 的旧断言，改为断言 cache_limit_bytes() == 16MB、frame_log.limit == FRAME_LOG_LIMIT、memory_pressure() 在手动档下按 RSS 判定。

10. 不做的事（明确排除）
mmap：先不做，作为「淘汰后 RSS 不降」的后续补丁。
索引内存：稀疏/排序索引的 117MB 不在本设计范围，后续单独评估压缩/mmap。
跨进程/多实例：只考虑单进程内。
11. 验证
手动档设小上限（如 64MB），持续播放，观测：RSS 到达上限 → evict_oldest 触发 → 曲线最旧段被丢 → RSS 回落并滞回，波形不抖动。
自动档：模拟系统低内存（或调低低水位），观测触发淘汰。
clear-all / stop-measurement 两策略行为不变。
statusbar 显示与统一口径一致。