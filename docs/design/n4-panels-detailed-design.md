# N4 其余面板与数据接入详细设计

> 版本：1.0
> 日期：2026-12-03
> 状态：**详细设计（待评审）** —— N4 实现以此为准
> 上位文档：[egui-implementation-plan.md](egui-implementation-plan.md) §6/§9/§10/§12、[native-desktop-architecture.md](native-desktop-architecture.md) §8
> 前置：N1（chartdata，tag `egui-n1`）、N2（外壳，tag `egui-n2`）、N3（图表交互，egui-n3）均已完成
> 复用：[chart-rendering-architecture.md](chart-rendering-architecture.md)（数据/场景）、[frame-monitor-audit.md](frame-monitor-audit.md)（报文表）、[playback-panel-prd.md](playback-panel-prd.md)（回放）、[channel-config.md](channel-config.md)（通道）、[tab-architecture.md](tab-architecture.md)（工程结构）
> 范围：真实数据接入（解析/回放/DBC）+ 报文表格、回放、资源管理、信号树、工程/设置对话框、启动页

---

## 0. 使用说明与已确认决策

- 本文是 **N4** 的实现级设计。开发者先读上位文档 §6（表格）、§9（app-core）、§10（平台集成），以及 [n2-shell-detailed-design.md](n2-shell-detailed-design.md)、[n3-chart-detailed-design.md](n3-chart-detailed-design.md) 了解已落地结构。
- **不重新选型**：egui/eframe 0.37 + wgpu 30；领域层 `canscope-core/parser/dbc/playback` 原样复用，不重写。
- **Tauri 不再是运行路径**：legacy `canscope-app` 保留为回退基线；原生侧把其命令层能力提炼为 `canscope-app-core` 的进程内服务，UI 直接调用，无 IPC/JSON。
- **工程格式**：`.canscope` 继续使用 camelCase JSON；新增字段一律 `#[serde(default)]`，保证旧工程可读，旧版本忽略新字段。
- **设置迁移**：按 D5 接受重置；原生端在 `config_dir` 新建 JSON 设置，不读取 WebView localStorage。
- **启动页**：N2/N3 计划遗漏的 `WelcomeScreen` 纳入 N4（见 §11）。
- **框架隔离**：`app-core` / `chartdata` 不依赖 egui/wgpu；egui 只在 `canscope-desktop`。

---

## 1. 范围与目标

### 1.1 N4 目标

1. **真实数据接入**：ASC/CSV 加载与索引、DBC 解析与解码、单/多文件回放，替换 N3 的合成数据源；
2. **报文监控表**：虚拟滚动、列配置、过滤/搜索、变化字节高亮、右键菜单、DBC 信号子列；
3. **回放面板**：播放列表、播放/暂停/停止/步进/倍速/循环、时间轴与区间裁剪、通道映射；
4. **资源与通道**：DBC 资源管理、逻辑通道（CAN 1..16）、绑定/排序/冲突策略、信号树与「添加到曲线」；
5. **工程与设置**：新建/打开/保存 `.canscope`、最近工程、应用设置、启动页；
6. **回放 → 图表数据管线**：解码样本写入 `canscope-chartdata`，图表/测量沿用 N3；
7. **可量化验收**：10 万行滚动、500MB 加载、回放帧率、解码吞吐、冷启动。

### 1.2 N4 不做（留给 N5 / 后续）

- 安装包、更新、三平台 CI、文件关联/单实例（N5）；N4 只用 `rfd` 做基础打开/保存；
- 实时硬件接入（SocketCAN/PCAN）、录制、BLF/TRC（需求 Phase 2/3）；
- 多曲线图表面板/联动（**本次 egui 迁移不做**，见 N3 §6）；
- 富文本、无障碍完善、运行时字体子集（后续）；
- 长期归档层（N1b）。

### 1.3 现状与差距

| 能力 | N3 现状 | N4 需要 |
|---|---|---|
| 数据源 | 合成线程写 `chartdata` | `AscReader` 索引/分页 + 解码后写入 `chartdata` |
| app-core 状态 | 工程名、面板、单图表视图 | 会话、回放引擎、DBC 注册表、工程、设置、过滤器 |
| 桌面 app | `SyntheticRuntime` + `ChartDataClient` | `SessionRuntime`（回放 tick + 解码） + 面板 UI |
| 面板 | Ribbon/Sidebar/Statusbar 骨架 + 单图表 | 报文表、回放、资源/通道、信号树、对话框、启动页 |
| 持久化 | `ui-layout.json` | `.canscope` 工程 + 最近工程 + `settings.json` |

---

## 2. 技术基线与领域层复用

| 领域 crate | 复用的关键 API | 说明 |
|---|---|---|
| `canscope-core` | `CanFrame`、`CanFrameStream`、`StreamMetadata`、`SourceType/FileFormat` | 帧与流抽象 |
| `canscope-parser` | `AscReader::open/open_with_cache/open_with_cache_and_progress`、`read_page`、`query_page`、`for_each_frame`、`frame_count` | SQLite 索引分页；`INDEX_SCHEMA_VERSION` 变更需重建缓存 |
| `canscope-playback` | `PlaylistEngine<AscReader>`：`add_entry/remove_entry/toggle_entry/reorder/set_entry_offsets`、`next_batch_timed`、`seek_to`、`step_forward/back`、`set_speed/set_loop/set_playback_mode/set_loop_scope`、`set_dbcs`、`set_file_channel_mapping`、`state/progress` | 回放状态机与串接时间轴 |
| `canscope-dbc` | `parse_dbc`、`Dbc::decode_frame/get_message_for_frame/merge_messages`、`Dbc/DbcMessage/DbcSignal/DecodedSignal` | 解码与冲突合并 |
| `canscope-chartdata` | `register/append_batch/pin_range/value_at/query_window` | 图表数据服务（N1） |

- **不搬迁** legacy `get_chart_data`（查询时 min/max）：图表 LOD 由 `chartdata` 承担。
- **不搬迁** legacy 前端 `frames()` 全量数组：改由「回放日志环形缓冲 + 分页查询」承载（§6）。
- 依赖新增（desktop）：`rfd`（文件对话框）、`directories`（已有）。解析/回放/DBC 作为 `app-core` 依赖引入（此前 app-core 只依赖 chartdata）。

---

## 3. 架构与模块

### 3.1 crate 结构

```
canscope-app-core（无 egui）
  session.rs      // SessionState：当前工程/源/回放引擎/过滤器/播放驱动
  source.rs       // FrameSource trait + AscSource（封装 AscReader）+ 元数据
  playback.rs     // PlaybackDriver：tick(now) → 解码批次；状态机封装；seek/stop 语义
  dbc.rs          // DbcRegistry：资源、每通道绑定、冲突策略、合并解码
  frames.rs       // FrameFilter/FrameRow/FramePage、过滤匹配、时间格式化、通道映射
  project.rs      // ProjectConfig（兼容 camelCase）、normalize、最近工程
  settings.rs     // AppSettings（帧表/图表/缓存/日志）
  persistence.rs  // ui-layout（已有）+ 工程/设置的纯 serde 结构
  command.rs      // 新增会话/回放/DBC/工程/设置命令
  state.rs        // AppState：ui/panels/chart + session 快照
  tasks.rs        // 后台任务（索引/加载）进度与结果回传（std::sync::mpsc）
```

```
canscope-desktop
  session_runtime.rs   // 每帧驱动 PlaybackDriver、把解码样本写入 chartdata
  frame_cache.rs       // 报文表分页缓存（UI 侧，小 LRU）
  ui/
    ribbon.rs
    sidebar.rs         // 左侧栏：资源/网络树或图表信号列表
    frame_table.rs     // TableBuilder + 虚拟滚动 + 列/过滤/上下文菜单
    playback.rs        // 播放列表 + 控制 + 双时间轴
    resource.rs        // 项目资源树 / 网络树（含搜索；点击信号设为过滤）
    signal_picker.rs   // AddSignalDialog 信号树 + 图表信号列表联动
    dialogs/           // new_project / channel_config / dbc_manager / settings / add_signal / confirm
    welcome.rs         // 启动页
    statusbar.rs
  platform/files.rs    // rfd 打开/保存、拖放、最近工程
  data/
    client.rs          // 图表查询（已有）
    synthetic.rs       // 仅 --bench/开发用
  config.rs            // ui-layout + settings + recent 读写
```

### 3.2 线程与状态

- **UI 线程 owning 全部应用状态**；不做跨线程共享 `AppState`。
- **命令桥接**：UI 通过 `AppState::apply` 产生的 `PlaybackCommandRequested` / `DbcCommandRequested` 事件，由 desktop 的单一 dispatcher 转发到 `SessionRuntime`/`PlaybackDriver`；命令成功后再同步 session snapshot。工程变更也必须更新 driver 的 `SessionState.project`，不能只改 `AppState`。
- **`ProjectConfig` 双副本的字段所有权**：`AppState` 中的是编辑/展示镜像，不允许整对象无条件覆盖另一副本。`PlaybackDriver` 拥有数据源路径、播放列表/通道映射、DBC 资源/绑定/冲突策略/逻辑通道和播放位置；项目编辑命令拥有名称/时间戳、过滤器、图表信号、图表视图与 UI 布局。运行时快照只合并运行时拥有的字段，UI 使用带字段范围的命令更新其字段；打开工程时才允许以完整配置初始化两侧。dirty 为两侧修改的聚合状态。当前运行期同步按字段所有权合并；N4d 工程加载/保存接入时必须保留该规则。
- **索引/加载放后台**：`AscReader::open_with_cache_and_progress` 在 worker 线程执行，经 `mpsc` 回传进度（替换 legacy `frame-index-progress` 事件）；完成后再构建 `PlaylistEngine`。
- **回放不另起线程**：`PlaybackEngine` 基于 wall clock，UI 每帧 `PlaybackDriver::tick(now)` 调用 `next_batch_timed`，按帧率追赶（§5）。解码与 `chartdata` 写入默认在 UI 线程，N4 基准若超预算再下沉到 worker。
- 请求重绘：播放中每帧 `ctx.request_repaint()`；空闲时按需。

### 3.3 数据流

```
文件 → AscReader(SQLite 索引) ─┐
                              ├→ PlaylistEngine.next_batch_timed(now)
DBC 资源 → DbcRegistry ───────┘        │
                                       ▼
                           每帧解码 DecodedSignal
                                       │
                     ┌─────────────────┴─────────────────┐
                     ▼                                   ▼
          chartdata.append_batch(signals)        FrameLog 环形缓冲（报文表）
                     │                                   │
              ChartDataClient（N3）               FrameTable（虚拟滚动）
```

---

## 4. 会话与数据源（`app-core`）

### 4.1 FrameSource

```rust
pub trait FrameSource: Send {
    fn metadata(&self) -> &StreamMetadata;
    fn frame_count(&self) -> u64;                 // 单文件帧数
    fn read_page(&mut self, start: u64, limit: usize) -> Result<Vec<CanFrame>, ParseError>;
    fn query_page(&mut self, offset: u64, limit: usize, filter: &FrameFilter)
        -> Result<(u64, Vec<CanFrame>), ParseError>; // (匹配总数, 页)
    fn for_each_frame(&mut self, start: f64, end: f64,
        visit: &mut dyn FnMut(CanFrame) -> bool) -> Result<(), ParseError>;
}
```

- `AscSource` 包装 `AscReader`，构造时传入 `cache_dir`（`directories` 的 cache 目录）与进度回调。
- `AscReader` 将支持的 ASC `date` 头标准化为 ISO-8601 `StreamMetadata.start_time`（含 `T` 分隔符）；回放驱动据此提取时分秒作为 `time_origin`。
- 播放列表由 `PlaylistEngine<AscReader>` 持有；`FrameSource` 用于报文表的显式查询（`playlist` 的每个启用条目各一个）。
- 通道映射：`logical_bus_id(source_bus, mapping)`（复用 legacy 语义：仅显式映射的源通道重编号，不过滤报文）。

### 4.2 SessionState

```rust
pub struct SessionState {
    pub project: ProjectState,          // §9
    pub engine: Option<PlaylistEngine<AscReader>>,
    pub dbc: DbcRegistry,               // §8
    pub filter: FrameFilter,            // 报文表过滤
    pub source_meta: SessionMetadata,   // 总时长/帧数/启用文件/时间原点
    pub playback: PlaybackSnapshot,     // state/time/progress/speed/loop/mode
    pub load: LoadState,                // Idle/Indexing{progress}/Ready/Error
    pub revision: u64,                  // 会话版本（UI 判断刷新）
}
```

- `ProjectState`：`name/path/dirty/channels/dbc_resources/playlist/chart_signals/filters/last_position/layout`。
- 逻辑通道 0..15，显示 CAN 1..16；通道启用/绑定顺序/冲突策略见 §8。

---

## 5. 回放驱动（`app-core::playback`）

### 5.1 状态机与语义（沿用 legacy）

- `PlaybackState::{Stopped, Playing, Paused}`；`Continuous|Single` 播放模式；`LoopScope::{All,Single}`。
- **播放**：`Stopped → Playing` 时若此前是 Stopped（新一轮）→ **清空 chartdata**（图表从新起点重画）；`Paused → Playing` 仅恢复时钟。
- **暂停**：冻结时钟，报文/图表保留。
- **停止**：`engine.stop()`；**清空报文监控日志**；图表保留（与 chart PRD 一致）。
- **Seek**：`engine.seek_to(t)`；**清空 chartdata 与报文日志**；若原本播放中则**暂停在目标位置**，再次播放才继续绘制（chart PRD 语义）。
- **步进**：`step_forward/back` 返回单帧并追加到报文日志，更新播放头；不写 chartdata，避免回退打破每信号时间戳单调性并清空已绘历史。回退后恢复播放时，先跳过早于现有图表尾时间的样本，追上后再继续追加；显式 Seek 仍按上面的语义清空图表与日志。自动循环回绕仍清空 chartdata 并从新一轮开始。
- 倍速 0.1..32、循环、模式：直接调用引擎 setter；要求 Stopped 的配置变更（通道/DBC/映射）在 UI 禁用并提示。

### 5.2 tick 与解码

```rust
pub struct PlaybackTick { pub frames: Vec<CanFrame>, pub decoded: Vec<DecodedBatch>, pub state_changed: bool }

impl PlaybackDriver {
    pub fn tick(&mut self, now: Instant) -> PlaybackTick;
}
```

- `tick`：若 `Playing`，`next_batch_timed(MAX_BATCH, now)`；每帧经通道映射与 `DbcRegistry::decode_frame` 得到样本；按信号汇总为 `(SeriesKey, ts, value)` 批次。
- **写入 chartdata**：每 tick 一次 `append_batch`（先校验后写入，N1 保证无部分写入）；信号首次出现时 `register`（F32 默认）。
- **解码范围策略（D-N4-2 已定）**：只将「当前工程图表信号集合 ∪ 已注册信号」写入 chartdata；新加入的信号**不做自动回填**，曲线从加入时刻开始，UI 标注「自加入起有数据」（见 §8.5）。当前 `Dbc::decode_frame` 会先解码匹配报文内的全部信号，再由回放驱动过滤未选信号；N4b 基准需覆盖稀疏选信号场景，按测量结果决定是否实现按需解码或缓存。
- 时间轴：使用全局播放时间（串接多文件）；frame 时间戳经 `source_offset` 归一化后写入 chartdata，确保单调。

### 5.3 追赶与帧率

- `next_batch_timed` 按日志时间吐出到期帧；UI 卡顿时下一 tick 会一次追赶多帧，`MAX_BATCH`（如 4096）限制单次工作量。
- 若 tick 耗时 p95 超预算，再考虑把「解码 + chartdata 写入」移到 worker（N4 基准决策）。

---

## 6. 报文监控表（`ui/frame_table.rs`）

### 6.1 数据模型与索引空间

`FrameTableModel` 统一为「随机访问第 i 个视图行」，但必须显式区分 legacy 的三套索引（易错点）：

1. **绝对帧号**（源内序号）；
2. **视图/显示索引**（经 `frameOffset` 偏移与缓存淘汰后，表格看到的下标）；
3. **扁平行号**（展开信号子行后的行号）。

```rust
pub enum RowSource {
    PlaybackLog(FrameLog),      // 播放期间追加的环形缓冲（默认）
    SourceQuery(FrameQuery),    // 过滤/搜索时按 SQLite 分页
}
pub trait FrameRows {
    fn len(&self) -> u64;                                   // 视图总行数
    fn row(&mut self, view_row: u64) -> Option<FrameRow>;   // 内部按 512 行页缓存
}
```

- 常量沿用 legacy：`ROW_HEIGHT = 28`、`PAGE_SIZE = 512`、`OVERSCAN ≈ 20`；固定行高使虚拟化简单。
- **PlaybackLog**：播放/步进时追加的最近帧（默认上限如 200k 行，超出丢弃最旧），保持 `frameOffset`/淘汰计数不变量；自动滚动到末尾（用户滚离底部则停止跟随）。
- **SourceQuery**：激活过滤/搜索时通过 SQLite 分页；计数与分页读取可分开调用，避免仅取一页时构造并丢弃结果行。读取可见页时合并页首前项时间查询（同一源文件内）；`OFFSET` 大偏移的线性代价作为已知风险（§14）。后端页大小通常 ≤512（带 `playback_time` 时放宽到 4096）。`FrameFilter.channel` 表示逻辑通道；查询每个文件时，必须按该文件的 channel mapping 转为源 `bus_id` 集合后过滤，不能直接比较源通道号与逻辑通道号。
- `row()` 维护 1~2 页缓存；可见行绘制只读当前页缓存，滚动翻页先登记页请求，后台 worker 完成后请求 UI 重绘，再由下一次 UI 更新在行绘制前读取并更新缓存；total 与页缓存分离，翻页不丢失总数。首次名称过滤的计数扫描可能较慢，但在后台执行，不同步阻塞 UI。
- 展开帧信号子行：在视图行映射中把一帧展开为「帧行 + 若干信号子行」，统一固定行高；选择与滚动索引按帧视图行映射，不按扁平行号保存。

### 6.2 虚拟化、列与显示

- `egui::ScrollArea::show_rows`，只格式化可见帧/信号行；行高 28。使用横向滚动承载可调宽度列与最多 64 个数据字节。
- 列：时间、通道、ID、名称、类型（CAN/FD/BRS）、方向（RX/TX）、DLC、数据(Hex)、信号值；列宽可拖拽、可见性可配置，二者持久化到 `settings.json`。
- **不支持列排序**（legacy 也没有；只加载分页窗口，排序必须由后端索引/查询支持，列为 N4 之后可选增强）。
- 等宽字体（JetBrains Mono）、tabular numerals；时间列三种格式：
  - `absolute`：文件 `startTime + timestampOrigin + playStartOffset + (ts - startOffset)`，输出完整日期时间；无起始时间则 `HH:MM:SS.mmm`；
  - `relative-to-start`：`ts - timeOrigin`；
  - `relative-to-prev`：后端 `relative_time` 或相邻帧差。
- 选择：单选 / Ctrl（macOS 为 Cmd）追加 / Shift 连选；属性窗口显示信号值树与 Hex/ASCII 字节视图。
- **表格「暂停」= 冻结当前显示快照**，**不是**回放引擎暂停；与回放面板的暂停/停止是两回事。FrameLog 按 400 行分块并以 `Arc` 共享快照；暂停只复制分块引用，后续追加不会修改快照持有的分块，环形淘汰也不会提前释放快照行。
- 变化字节高亮：维护 `prev_data: HashMap<(bus,id), [u8;64]>`，新追加帧与同 ID 上一帧逐字节比较，差异字节短暂闪烁（egui 自绘背景/动画）；暂停快照不继续更新高亮状态。

### 6.3 过滤 / 搜索

- `FrameFilter`（app-core）：时间、通道、CAN ID（hex/dec）、帧类型、方向、DLC、数据 hex、名称；`matches_frame_filter` 由 legacy `matches_frame_table_filter` 平移并单测。
- **双路径**（必须对齐规则）：
  - 表格暂停态：冻结 `FrameLog` 快照；源查询模式保留当时的过滤条件、revision 与查询快照，继续分页仍读取同一源结果，暂停期间的筛选变更在恢复后生效；
  - 非暂停态：过滤变化 **200ms 防抖** 后走 `SourceQuery` 第 0 页；清除过滤回到 `PlaybackLog`。
- 匹配规则：时间/通道/ID/数据/名称大小写不敏感；类型/方向/DLC 精确；数据去空格比较；CAN ID 同时支持 `0x` 十六进制与十进制前缀。
- **搜索范围是已加载帧**（legacy）；若原生要「全文件搜索」，需新增后端查询接口，不能假设 legacy 行为。
- SourceQuery 的通道过滤使用源通道空间，必须先依据当前文件的 channel mapping 将逻辑通道展开成源通道集合。
- 通道标签统一为 `CAN N`（legacy 前端按 busType 显示 LIN/FR/ETH、后端只认 `can N`，存在不一致，N4 以 `CAN N` 为准）。
- 工具栏：查找（已加载帧范围、大小写/全字开关、上下结果导航）、表格暂停、自动跟随、变化高亮、时间格式、CAN ID 前缀、列设置、清空（2 秒内二次确认）。
- 过滤激活 → `RowSource::SourceQuery`；清除 → 回到 `PlaybackLog`。

### 6.4 右键菜单 / 属性

- 复制行 / CAN ID / Hex / Binary / 信号值（egui 剪贴板）。
- 「添加到曲线」（加入图表信号集合）、「按此 CAN ID 过滤」（写 `FrameFilter.can_id`）、「查看报文属性」。
- 信号值列按帧解码；可展开信号子行。属性窗口展示信号值树与 Hex/ASCII。

### 6.5 空状态

- 无数据源：「打开文件或工程以开始」；加载中显示索引进度；无匹配显示「无匹配报文」。

---

## 7. 回放面板（`ui/playback.rs`）

### 7.1 播放列表

- 文件行：启用勾选、文件名、时长、帧数、首帧绝对时间、当前播放高亮、通道映射入口（播放中禁用）、移除；支持 Ctrl/Shift 多选批量移除。
- 添加文件（rfd 多选）/添加文件夹（递归扫描 `.asc/.csv`）；加入后按 `start_time` 升序重排；停止状态下可拖动每行的排序手柄调整顺序，顺序随工程保存并更新播放位置/源查询偏移。
- 底部汇总：已选 N/M、总时长、总帧。
- 通道映射对话框：按文件 `bus_count` 列出源通道，逐个选择逻辑通道（0..15），默认恒等；**只保存 source≠logical 的映射**；修改要求 Stopped（UI 禁用 + app-core 校验）。

### 7.2 控制

- 播放/暂停/停止、步进前后（播放中禁用步进）、倍速下拉（0.1/0.25/0.5/0.75/1/1.5/2/4/8/16/32）、循环勾选、播放模式（continuous/single）与循环范围（all/single）。
- 与 Ribbon 快捷按钮共享同一 app-core 命令；快捷键 Space 播放/暂停、Esc 停止，**仅在面板/窗口焦点内生效，输入控件聚焦时不拦截**。
- 命令模型需覆盖 `SetPlaybackMode`、`SetLoopScope`、播放列表增删/排序/区间 offset 与通道映射；UI 命令必须经 §3.2 的 dispatcher 实际应用到 driver，不能只发出无人消费的 Event。
- 回放设置（模式/循环范围）应用后调用引擎 setter；配置类操作要求 Stopped。
- 播放面板设置另含「随工程保存播放列表」开关（默认开，见 D-N4-1）。

### 7.3 时间轴

- **全局进度条**：当前时间/总时长、点击 seek、游标跟随；拖动中只更新本地显示，松手调用 seek。播放中约 5Hz 刷新进度（legacy 200ms）。
- **单文件区间裁剪**：每文件小时间轴左右手柄设置 `play_start_offset/play_end_offset`（最小跨度 0.1s），拖动中本地预览、松手提交；起点调整可能触发全局 seek；未选区间与已播放区间用不同颜色。
- seek 语义见 §5.1（清空曲线/日志、播放中则暂停在目标位置、不自动恢复）。

---

## 8. DBC、通道与资源（`app-core::dbc` + `ui/resource.rs` + `ui/signal_picker.rs` + `ui/dialogs/`）

### 8.1 DbcRegistry

```rust
pub struct DbcRegistry {
    pub resources: Vec<DbcResource>,          // 导入的 DBC 资源（路径/名称/状态）
    pub channels: Vec<ChannelBinding>,        // 逻辑通道：enabled、按优先级的 DBC 绑定
    pub conflict: DbcConflictPolicy,          // LastWins(默认)/FirstWins
    merged: HashMap<u8, Dbc>,                 // 每通道合并后的解码库
    pub revision: u64,
}
```

- 合并：同通道多 DBC 用 `Dbc::merge_messages`，冲突按通道/ID/帧格式与策略择一；不同帧格式可并存。
- 解码：`decode_frame(logical_bus, &frame)`；停用通道不解码但报文照常显示。
- 通道 0..15、显示 CAN 1..16；无绑定通道不解码。

### 8.2 资源管理器（`ui/resource.rs`）

- 左侧固定侧栏，两个 Tab：**项目资源**（数据库 / CAN 日志 / 工作区面板）与**网络**（`CAN N → sender → message → signal`，按 busId/sender 排序）。
- 统一搜索（大小写不敏感，匹配路径/`CAN N`/ID（含 0x）/信号名/单位）；搜索时自动展开。
- 点击信号行 → 将全局 `FrameFilter.can_id` 设为 `0x<ID>`（legacy 行为）。

### 8.3 DBC 管理器与通道管理器（`ui/dialogs/`）

- **数据库管理器**：DBC/LDF 资源表（文件名/类型/通道），导入（多选、按路径去重、**导入不自动绑定**）、移除/清空/刷新、多选、展开懒加载 DBC 树（messages/nodes/signals）、按通道勾选绑定。
- **通道管理器**（channel-config.md）：最多 16 个逻辑通道；启用/停用 DBC 解析、新增（取最小可用编号）/删除（有绑定时拒绝）；每通道 DBC 绑定列表（添加/解绑/拖拽排序）；冲突策略 `lastWins|firstWins`；草稿 + 应用/确定/取消，播放中禁用。
- 冲突键：逻辑通道 + CAN ID + 帧格式；停用通道只停解析、不过滤报文。

### 8.4 信号选择与图表信号列表（`ui/signal_picker.rs`）

- **AddSignalDialog**：按通道 → DBC → message/node → signal 的树；支持信号名搜索、Ctrl/Cmd 多选、Shift 连选、已存在信号置灰；`应用`保留对话框、`确定`关闭。
- 图表信号列表（图表面板侧栏）：颜色点、信号名、`CAN N · 0xID`、显隐、当前值/游标值/单位/当前视窗 min-max；上移/下移/移除/清空。数据摘要只查询可见虚拟行，常规刷新频率最高 10Hz；信号 key 集合或游标启用状态变化时立即刷新。
- 去重键 `chartSignalKey = busId:canId:isExtended:signalName`，与 `ChartSignalRef` 一致。

### 8.5 图表信号回填

- 默认：信号加入图表时 `chartdata.register`，随后播放中持续追加。
- **回填策略（D-N4-2 已定）**：N4 **不做自动回填**——新加入信号从加入时刻开始有数据，UI 标注「自加入起有数据」；用户可 seek/重播获取历史。后续如需完整历史，再做「从会话起点重建」（清空该信号/整表后重放回填，注意 `chartdata` 单调性）。
- 图表测量/游标沿用 N3（`value_at`）。

---

## 9. 工程与最近工程（`app-core::project`）

### 9.1 `.canscope` 兼容

沿用 legacy `ProjectConfig` 字段（camelCase，`#[serde(default)]`）：

```rust
pub struct ProjectConfig {
    pub name: String,
    pub can_log_path: Option<String>,
    pub dbc_bindings: Vec<DbcBinding>,          // {bus_id, path}
    pub dbc_conflict_policy: DbcConflictPolicy, // LastWins / FirstWins
    pub dbc_resources: Vec<String>,
    pub channel_ids: Vec<u8>,
    pub disabled_channel_ids: Vec<u8>,
    pub channel_mappings: Vec<FileChannelMapping>,
    pub last_position: f64,
    pub filters: FilterConfigJson,              // can_id/time_start/time_end
    pub chart_signals: Vec<ChartSignalJson>,    // bus_id/can_id/is_extended/signal_name/unit/min/max/visible
    pub ui_layout: UiLayoutJson,                // 面板布局
    pub created_at: String, pub modified_at: String,
    // N4 新增（可选、向后兼容）：
    #[serde(default)] pub playlist: Option<Vec<PlaylistEntryJson>>, // 多文件/区间/启用/映射（默认随工程保存）
    #[serde(default)] pub chart_view: Option<ChartViewJson>,        // 图表显示设置（随工程保存，D-N4-6 已定）
}
```

- **兼容**：旧工程缺 `channels`/`dbc_resources`/`playlist` 时按 legacy `normalize_*` 规则推导；`last_position` 恢复后 seek。
- **工程只存**：`filters`、`chart_signals`（信号集合与 visible）、`ui_layout`、`last_position`、通道/DBC。
- **不落盘**（legacy 在 localStorage）：曲线采样历史；表格设置、测量/日志设置放 `settings.json`；图表显示设置随工程 `chart_view`（D-N4-6 已定）。
- **播放列表持久化（已定）**：默认随工程保存，用可选 `playlist` 字段存多文件（路径/启用/起止偏移/通道映射）；播放面板设置提供「随工程保存播放列表」开关（默认开），关闭后仅会话内有效；旧版本忽略新字段。
- 读写：`serde_json` + 原子写（临时文件 + rename）；路径由 UI 提供（rfd）。
- **dirty**：工程字段变化置 dirty；关闭/新建前提示保存。

### 9.2 最近工程

- `config_dir/recent_projects.json`，最多 10 条 `{name, path, opened_at}`；加载时剔除不存在项；打开/保存后置顶去重。

### 9.3 新建/打开/保存

- 新建：名称 + 路径（rfd 保存）→ 初始化工程（空通道/空播放列表）→ 写文件。
- 打开：解析 → normalize → 后台索引 `can_log_path`/playlist → 加载 DBC（跳过禁用/缺失）→ seek last_position → 更新会话。
- 保存/另存：写工程；`last_position`/`filters`/`chart_signals`/`ui_layout`/`playlist` 同步。

---

## 10. 设置（`app-core::settings`）

- `config_dir/settings.json`（单文件，替代 legacy 多个 localStorage 键）：
  - **帧表**：`visible_columns`（含顺序）、`column_widths`、`time_format`、`can_id_format`（no-prefix/0x）、`auto_scroll`、`monitor_refresh_rate`（1–30Hz）、`highlight_changes`；
  - **图表显示**：`time_format`（relative-seconds/relative-days/absolute）、`view_mode`（overlay/stacked）、`grid_enabled`、`sample_markers`、`snap_to_samples`、`y_auto_fit`、`y_axis_viewport_width`——**随工程保存**（`.canscope` 可选 `chart_view`，D-N4-6 已定），`settings.json` 仅存新工程默认值；分轨=`stacked` 映射到 N3 `LaneMode`；
  - **缓存/测量**：自动内存上限（沿用 `MemoryBudget::default_budget()`，按可用内存 25% 并受既有限额约束）或自定义 MB；满额策略 `evict-oldest | clear-all | stop-measurement`；
  - **运行日志**：最大显示行数、时间格式、等级多选、写文件开关/路径；所选等级应用于全局 tracing 输出过滤，日志文件输出暂不实现；最大行数/时间格式仍只持久化（尚无内置日志查看器）；
  - **启动页行为**（§11）。
- **缓存策略落地**：
  - 图表：`chartdata.set_budget(bytes)` 控制原始/LOD 上限（N1 淘汰）；
  - 报文表：`FrameLog` 行数/字节上限；`clear-all` 时清空 `FrameLog` 与 chartdata；`stop-measurement` 暂停回放并保留现有缓存（与 legacy 一致）。
- N4a 的 `SessionRuntime` 暂以 512MB 固定内存预算启动；N4d 必须把 `CacheSettings.memory_limit_mb/full_policy` 接到 `MemoryBudget`、`FrameLog` 和测量动作。
- 加载失败回退默认；D5：不迁移 WebView 设置（可选提供 legacy 导出 JSON 导入）。
- 设置页（`ui/settings.rs`）分帧表、图表默认值、缓存/测量、运行日志几节编辑并显式应用；图表默认值用于新工程，所有 `chart_view` 字段在打开时恢复、保存时回写，图表工具栏可调整网格、采样点、吸附、Y 轴自动适配与轴宽。

---

## 11. 启动页（`ui/welcome.rs`）

- 内容：品牌区、新建工程、打开工程、最近工程列表（点击/移除，显示「刚刚/N 分钟前/N 小时前/N 天前」或本地日期）、设置入口、错误提示。
- 快捷键提示按平台显示 `⌘`（macOS）或 `Ctrl`（其他）。
- 行为（D-N4-3 已定）：默认启动显示；若通过命令行参数或拖放给定文件/工程则直接加载（**命令行/拖放打开按 2026-12-04 决策延后至产品成型后**）；提供「启动时恢复上次工程」设置（默认关）。
- N4a 命令行 trace 路径曾是 demo 行为（自动绑定 bus 0、全选并播放）；N4b 已改为加载后等待用户播放，DBC 由用户在回放面板按逻辑通道绑定，信号由侧栏选择。
- 与主界面切换：`AppShell` 增加 `Screen::{Welcome, Workspace}` 状态；工程打开后进入 Workspace，关闭工程回到 Welcome。

---

## 12. Ribbon 与外壳接线（`ui/ribbon.rs`）

> **结构变更（2026-12-04，N4.5）**：本节 N4 的扁平分组 Ribbon 将由 N4.5 改为 **legacy Tab 结构（文件 Backstage + 项目/分析/… Tab）**，详见 [n45-ui-design-system.md](n45-ui-design-system.md) §5 P2。以下按钮分组仅作为功能映射参考。

| 分组 | 按钮（目标） |
|---|---|
| 文件 | 新建、打开、保存、另存为、最近 |
| 回放 | 添加文件/文件夹、播放、暂停、停止、步进、倍速、循环（与回放面板共享命令） |
| 报文 | 报文监控（显隐）、曲线（N3 已有） |
| DBC / 通道 | 资源管理、通道管理 |
| 视图 | 布局重置、面板显隐 |
| 工具 | 设置、运行日志 |

- 无数据源时相关按钮禁用并提示；配置类操作在播放中禁用（Stopped 约束）。
- 状态栏：帧计数、当前时间/总时长、缓存占用、总线负载（可选）、索引进度。
- **播放控制保留在回放面板，不接入 Ribbon 快捷按钮（2026-12-04 决策）**；运行日志面板未实现，日志配置仅在设置页持久化。

---

## 13. 文件对话框、拖放、剪贴板与持久化

- 打开/保存用 `rfd`（原生对话框）。`rfd` 的阻塞调用放到 UI 线程会造成卡顿：使用 `rfd::AsyncFileDialog` + 轮询 future，或 `std::thread` + channel 回传。
- 新建工程默认父目录取平台「文档」目录；预览最终路径 `<parent>/<name>/<name>.canscope` 或 `<parent>/<name>.canscope`（「创建子文件夹」语义），自动补 `.canscope` 扩展名。
- 拖放：eframe `dropped_files` → 按扩展名路由（`.asc/.csv` 加载、`.dbc` 导入、`.canscope` 打开工程）；legacy 未实现 OS 拖放，属新增能力。**按 2026-12-04 决策延后：本次 egui 重构不实现拖放/命令行打开，待产品成型后再做。**
- 剪贴板：复制行/ID/Hex/信号值用 egui 剪贴板 API（必要时 `arboard`）。
- 原子写：工程/设置/最近均为「临时文件 + rename」；写失败记录日志、不崩溃。
- 配置文件路径：`directories::ProjectDirs::from("com","canscope","CanScope")`；索引缓存放 cache 目录（`AscReader::open_with_cache`）。

---

## 14. 性能与验收

### 14.1 指标（沿用需求 §5.1）

| 指标 | 目标 |
|---|---|
| ASC 500MB 加载（索引建立） | < 3s（后台、显示进度） |
| 10 万行报文表滚动 | ≥ 55fps（只渲染可见行） |
| 回放帧率（图表刷新） | ≥ 30fps |
| DBC 解码 10 万帧 × 50 信号 | < 500ms（回放分期，按 tick 摊薄） |
| 冷启动（不含加载） | < 1s |
| 1GB ASC 加载后内存 | < 300MB（不常驻全量帧） |
| `chartdata` 查询 | 沿用 N1 p95 ≤ 4ms |

### 14.2 基准与用例

- A 报文表：合成 10 万行虚拟源，滚动 p95（页大小 512、行高 28）；
- B 加载/索引：`examples/sample_trace_5min.asc` 与 500MB 生成文件；
- C 回放+解码+chartdata：100Hz 回放，分别测量 DBC 报文含 50 个信号时仅选 1 个、选 50 个的 tick p95 与图表帧 p95；记录输入帧数、DBC 信号总数和选中信号数。tick p95 与 §14.1 的回放帧率目标对照；超出可用帧预算后再评估按需解码/缓存，不预先优化；
- D 过滤查询：10 万行 SourceQuery 翻页 p95（含 200ms 防抖后的首屏）；
- E 工程打开：加载→seek→图表有数据；
- `--bench`：保留 synthetic chart/WGPU 帧指标，并后台生成 100,000 行 ASC + 50 信号 DBC，统一 JSON 汇总 10 万行报文表 headless 滚动、30 次 SourceQuery worker 往返及 100Hz `SessionRuntime` tick（分别选 1/50 信号）；真实 tick 指标不得用 synthetic chart 帧耗时替代。
- 初始本地测量（被忽略的手动测试 `benchmark_tick_p95_with_one_and_fifty_selected_signals`）：2,000 帧 ASC、每帧 50 个 DBC 信号、100Hz；仅选 1 个 / 全选 50 个时 tick p95 为 **0.228 / 1.298ms**，`ChartDataClient` 场景构建 p95 为 **0.063 / 2.707ms**。两项 CPU 测量均低于 10ms 输入帧预算，暂不做按需解码优化。场景构建不含 egui/WGPU 渲染，完整图表帧 p95 仍待测。
- N4b SourceQuery 本地测量（手动 `benchmark_source_query_and_tick_p95`，后台化前）：100,000 帧 ASC，50 个 DBC 信号，逻辑通道与数据 Hex 过滤，分页 512 行；分离 count/read、合并页首相邻时间读取，并缓存每个源最近一次 filter count 后，SourceQuery p95（仅选 1 / 选 50 信号）为 **46.265 / 46.501ms**。相较前次 **231.650 / 231.809ms** 有明显改善，但单页读取仍扫描数据 Hex 候选帧；此数据仅是查询方法 CPU 时间，不代表后台 UI 端到端延迟。同期 tick p95 为 **0.220 / 1.296ms**、场景构建 p95 为 **0.056 / 2.731ms**。
- SourceQuery 后台化端到端手动测量（release，`benchmark_source_query_worker_end_to_end_latency`）：生成 100,000 行 ASC，CAN ID 与数据 Hex 过滤，512 行分页，30 次请求（offset 0/50k/99k）；worker 发送响应后调用 `egui::Context::request_repaint()`，移除了 UI 端固定 50ms 轮询。两次本地测量 p50 为 **10.150–10.151ms**、p95 为 **19.270–20.265ms**，相较旧单次测量 **54.603/55.299ms** 明显降低。基准使用 headless harness 最多 1ms 的等待间隔观测响应，不含 200ms 防抖；加上防抖后约为 p50 **210ms**、p95 **219–220ms**（不含真实窗口/WGPU 呈现）。
- N4b 虚拟表滚动手动基准（`benchmark_frame_table_scroll_p95_with_100k_rows`）：100,000 条已加载帧，egui harness 每次只运行一个滚轮输入帧，滚动渲染 p95 为 **8.925ms**，低于 55fps 的 **18.182ms** 单帧预算。此 headless 基准覆盖 egui 布局/可见行绘制，不含真实窗口的 WGPU 提交与显示器呈现时间。
- 统一 `--bench` 扩展基准（release，`benchmark_unified_suite_reports_all_requested_metrics`）：同一份报告覆盖表格滚动、SourceQuery worker 和真实 ASC+DBC 回放 tick。三次测量中，100k 行表格 headless 滚动 p95 **0.443–0.461ms**；SourceQuery 30 次请求 p50 **10.096–10.117ms**、p95 **20.207–23.629ms**；100Hz tick p95 在选 1/50 个信号时分别为 **0.051–0.058 / 0.169–0.191ms**。不含真实窗口/WGPU 呈现；表格与 SourceQuery 测量不含 200ms 筛选防抖。
- 暂停快照手动基准（`benchmark_frame_log_pause_snapshot_clone_at_capacity`）：FrameLog 达到 200,000 行，含常见消息名与起始时间字符串；改为 Arc 共享 400 行分块后，release 模式浅克隆 p95 为 **0.001ms**（此前深拷贝 p95 为 **11.517ms**）。追加和环形淘汰期间，已冻结快照持有的分块保持不变。
- 刷新节流：回放数据泵可沿用 legacy 的 `monitor_refresh_rate`（1–30Hz）合并刷新报文表，避免每帧重建可见行。

### 14.3 功能验收

- 加载 ASC/CSV 与 DBC，报文表/信号树/曲线数据正确；
- 播放/暂停/停止/步进/倍速/循环/seek/区间裁剪语义符合 PRD；
- 通道映射、通道/DBC 冲突策略生效，配置变更要求 Stopped；
- 新建/打开/保存工程，最近工程、启动页；
- 设置持久化；（拖放/命令行打开按决策延后至产品成型后）；
- 索引进度、错误提示（行号/格式）。

---

## 15. 测试计划

- **app-core 单测**：工程 round-trip 与旧字段兼容、`normalize_*`、最近工程；DBC 合并/冲突策略/解码；回放驱动（注入 fake clock）验证 play/pause/stop/seek/step 的 chartdata 清空与暂停语义；`FrameFilter` 匹配与时间格式化；通道映射。
- **kittest**：报文表滚动（假 `FrameRows`）、列配置、回放按钮、通道草稿应用、工程对话框、启动页最近列表。
- **集成测试**：`examples/sample_trace.asc` + `sample.dbc` 端到端：索引→播放→解码→chartdata 查询非空。
- **基准回归**：§14.2；N4b 必须执行 C 项并保存稀疏选信号与全量选信号两组 tick p95。
- **手工回归**：legacy 回放/报文/工程行为对照（功能对照表）。

---

## 16. 工作包与排期

| 工作包 | 内容 | 验收 |
|---|---|---|
| N4a | `app-core` 会话/数据源/回放驱动/DBC 注册表/工程/设置模型；替换合成源（保留 bench 开关）；单测 | app-core 单测通过；可加载 ASC 并解码写 chartdata |
| N4b | 回放面板（播放列表/控制/时间轴）+ 报文表（虚拟滚动/列/过滤/搜索/高亮）+ Ribbon 回放接线；SourceQuery 通道映射、命令桥接、真实回放 tick 基准 | 10 万行滚动达标；回放语义符合 PRD；加载后等待用户播放；记录稀疏/全量选信号下的 tick p95，并依据帧预算决定是否优化；绝对时间显示完整日期 |
| N4c | DBC/通道资源管理 + 信号树 + 添加到曲线 + 图表数据回填策略 | AddSignalDialog 仅展示已启用且绑定的 DBC 信号；DBC 移除命令生效；通道配置生效、曲线随回放绘制 |
| N4d | 工程/设置对话框 + 启动页 + rfd（拖放/CLI 延后） + 持久化/最近工程 + 字段级工程配置同步 + bench/验收调优 | 工程往返、启动页、设置与缓存策略生效、双副本按字段所有权同步、性能达标；拖放/CLI 与日志文件输出延后 |

> **N4a 实施状态：已完成。** 普通桌面启动支持通过命令行加载 ASC/CSV 与 DBC，索引在后台执行，回放解码样本写入 chartdata；合成数据仅用于 `--bench`。N4b 已移除启动自动绑定/全选/自动播放，并加入回放、报文面板与基础信号选择。SourceQuery 翻页/映射过滤、完整播放列表、报文列设置、GPU 图表帧基准和文件选择入口仍未完成。

> **N4b 实施状态：已完成（功能与手工验收）。** 当前支持虚拟化帧表、已加载帧过滤、SourceQuery 分页/逻辑通道映射/最近查询计数缓存、200ms 过滤防抖、绘制前页请求调度与 total 缓存、名称过滤总数缓存、回放控制/seek/倍速/循环范围、播放列表文件/文件夹导入、多选移除/汇总与停止状态下拖拽排序、单文件区间时间轴拖拽手柄、DBC 绑定、已绑定信号添加到曲线与命令桥接，以及列设置持久化、表格暂停快照、行选择和属性面板。SourceQuery 已移至后台线程，使用独立只读 SQLite 连接、限长请求队列，并按 filter/revision/offset 拒绝过期结果；worker 响应后请求 UI 重绘，release 下 100k 行 ASC 的后台查询 UI 端到端 p50/p95 为 10.150–10.151/19.270–20.265ms（两次 headless 测量，最多 1ms 等待，不含 200ms 防抖），名称过滤仍可能扫描候选帧，但不再同步阻塞 UI。`--bench` 已统一输出 100k 行表格滚动、后台 SourceQuery 与 100Hz 实际回放 tick 的 headless 基准；真实窗口/WGPU 呈现测量仍待完成。

> **N4c 实施状态：已完成（功能与手工验收）。** 已增加资源面板与异步 DBC 多文件导入（解析在后台 worker，结果回到 UI 线程注册）、去重/移除确认和错误提示；工程打开时的 DBC 解析也在后台完成。通道绑定迁入资源面板，支持最多 16 个逻辑通道、最小编号新增、绑定限制删除、绑定顺序、冲突策略以及草稿应用/取消/关闭时丢弃。信号选择为按通道/DBC/报文/信号分层的可搜索、多选虚拟列表，已选信号置灰；候选目录只包含启用且已绑定资源的有效信号，并按 DBC revision 缓存。图表信号列表支持颜色、通道/ID、显隐、顺序、移除/清空和基于可见行 chartdata 查询的当前/游标值与视窗 min-max，摘要最高 10Hz 刷新；新增信号仅从加入时起采集，不回填历史。运行中禁止资源配置变更，DBC/通道改动同步至内存工程配置。桌面端手工验收已完成；工程文件的资源/通道持久化已在 N4d 落地。

> **N4d 实施状态：已完成（功能与手工验收）。** 已增加工程 JSON 原子读写（含旧格式 normalize）、最近工程列表的最多 10 项限制/路径去重/失效路径清理，以及设置保存的显式错误返回。Ribbon 已接入新建/打开/保存/另存为；新建通过异步保存对话框选择工程名与路径，创建并持久化空工程，遇到脏工程时提供保存/放弃/取消保护。播放中打开或新建工程会先询问是否停止并继续，再进入脏工程保存/放弃/取消保护；普通打开和关闭窗口前也会对脏工程提供保存/放弃/取消选择。关闭时保存成功或明确放弃后才退出。启动页默认显示，提供新建/打开、最近工程打开/移除，以及持久化的「启动时恢复上次工程」选项；配置开启且无显式启动输入时，会异步恢复最近工程。工程解析在后台执行，打开时恢复过滤、DBC/通道、已选信号、播放列表与播放位置，ASC 索引仍由后台 worker 执行。保存会合并运行时字段并写入帧过滤、图表信号/显示设置、窗口布局与播放位置。设置页已接入帧表选项、图表新工程默认值、缓存预算/满额策略、运行日志配置与启动恢复；帧表刷新率按设置节流，缓存按系统默认预算或自定义值配置；应用日志设置后，所选等级即时过滤全局 tracing 输出，文件输出暂未接入。五项图表显示字段均在工程加载时恢复、保存时回写，并可通过图表工具栏设置；关闭 Y 轴自动适配时保留当前可见范围。按 2026-12-04 决策：**日志文件写入暂不实现**（设置保留）；**命令行 `.canscope`/拖放打开延后至产品成型后再做**；字段所有权在工程加载生命周期的手工验收已完成。

> **N4 收尾决策（2026-12-04）**：① 命令行/拖放打开延后至产品成型后，本次 egui 重构不做；② 运行日志暂不写文件（仅保留设置）；③ 手动验收已完成；④ 播放控制保留在回放面板，不加 Ribbon 快捷按钮。播放中打开工程的停止确认、全局 tracing 等级过滤和 `--bench` 三项基准统一汇总已补齐；最近 `cargo check` 与桌面测试通过，真实窗口/WGPU 手工测量仍未覆盖。

> **N4 后续核对（2026-12-04）：** 已修复循环回绕在同一 tick 或相邻 tick 跨越时只清 chartdata、不清 FrameLog 的问题：两者现在同步重建，帧日志只保留回绕后的周期；步进回退仍保留已有曲线与帧日志历史。暂停表格时保留当前源查询过滤条件、revision 与查询快照，继续分页仍显示该源结果；暂停期间修改的筛选在恢复后应用。100k 行帧表滚动与 200k 行暂停快照浅克隆（Arc 分块共享）的 headless/release 手动基准均低于各自单帧预算。单文件区间现支持左右拖拽手柄，播放列表在停止时支持拖拽排序；DBC 资源/通道当前仅作用于会话，工程持久化待 N4d；`monitor_refresh_rate` 已按设置接入帧表刷新节流，`time_format` 与 `can_id_format` 已接入帧表显示；Ribbon 播放快捷按钮尚未接线。

合计约 **8~12 周**（与上位计划一致）。

---

## 17. 风险与待定决策

| 编号 | 事项 | 建议/缓解 |
|---|---|---|
| R1 | SQLite `OFFSET` 大偏移线性代价 | 先复用 `query_page`；基准超预算改 keyset 分页或命中索引 |
| R2 | 回放 tick 中全量 DBC 信号解码 + chartdata 写入阻塞 UI | N4b 比较稀疏/全量选信号的 tick p95；超出可用帧预算后再评估按需解码/缓存，若主要耗时仍在写入则考虑下沉 worker（channel 回传） |
| R3 | 工程格式无版本号 | 只用 `#[serde(default)]` 向后兼容；新增可选字段；不破坏旧字段 |
| R4 | `rfd` 阻塞 UI | 异步对话框或子线程 + channel |
| R5 | 索引缓存与解析逻辑升级 | 遵循 `INDEX_SCHEMA_VERSION`，升级需重建缓存 |
| R6 | 图表信号历史回填 | 先标注「自加入起有数据」（方案 A）；必要时再做回填 |
| R7 | 报文表三套索引（绝对/视图/扁平行）与淘汰 offset 不变量 | 建立 `FrameTableView` 单一映射，UI 只读；单测覆盖页边界/展开/淘汰 |
| R8 | 过滤规则前后端不一致（通道标签、大小写、0x/十进制） | 匹配逻辑收敛到 `app-core::frames`，UI 与查询共用同一函数；通道统一 `CAN N` |
| R9 | 每帧生成 session snapshot 会克隆整个 ProjectConfig | N4d 基准量化工程规模与 snapshot 成本；若占用明显，再按 revision 惰性生成或同步变化字段 |
| D-N4-1 | 工程是否持久化播放列表 | **已定**：默认持久化（可选 `playlist` 字段）；播放面板设置提供「随工程保存播放列表」开关（默认开），关闭后仅会话内有效 |
| D-N4-2 | 解码/回填范围 | **已定**：只将图表信号集合写入 chartdata；现阶段 `decode_frame` 仍会先解码匹配报文内的全部信号，N4b 基准测量后再决定是否按需解码/缓存；N4 不做自动回填，信号加入后曲线从加入时刻开始，UI 标注；后续可选「从会话起点重建」 |
| D-N4-3 | 启动页显示策略 | **已定**：默认显示启动页；提供「启动时恢复上次工程」设置（默认关）；**命令行/拖放打开延后至产品成型后（2026-12-04）** |
| D-N4-4 | 报文表默认数据源 | **已定**：沿用回放面板驱动的播放日志；过滤/搜索时走源查询 |
| D-N4-5 | 是否在 N4 引入 rfd | **已定**：是（打开/保存必需），N5 再处理打包/更新 |
| D-N4-6 | 图表显示设置（网格/采样点/吸附/Y 轴宽）存哪 | **已定**：随工程保存（`.canscope` 可选 `chart_view`），`settings.json` 仅作新工程默认值 |
| D-N4-7 | 报文表列排序 | **已定**：不做（legacy 无；需后端索引/查询支持），仅保留列宽/可见性 |
| D-N4-8 | 搜索范围 | **已定**：沿用 legacy，仅覆盖已加载帧；全文件搜索列为后续增强 |
| D-N4-9 | `ProjectConfig` 双副本冲突 | **已定并接入运行期同步**：按字段所有权合并，见 §3.2；工程打开时整对象初始化，运行期禁止无差别整对象覆盖；N4d 需延续该规则接入持久化与工程编辑命令 |

---

## 附录 A：与上位文档对应

| 上位要求 | 本设计 |
|---|---|
| 报文表格（N3 约束/需求 F04） | §6 |
| 回放控制（F06–F09） | §5/§7 |
| DBC/通道（F03/F13、channel-config） | §8 |
| 工程/设置对话框 | §9/§10 |
| 信号列表/树 | §8.4 |
| 启动页（计划遗漏项） | §11 |
| plan §9 app-core 命令模式 | §3/§4 |
| plan §10 平台集成（rfd/配置/拖放） | §13 |
| 需求 §5.1 性能 | §14 |

## 附录 B：术语

- **会话（Session）**：一次工程打开后的运行时（源 + 回放引擎 + DBC + 过滤器）。
- **播放日志（FrameLog）**：播放期间追加的最近帧环形缓冲，供报文表默认显示。
- **源查询（SourceQuery）**：过滤/搜索时对 `AscReader` 的 SQLite 分页查询。
- **逻辑通道**：工程内 CAN 1..16 的逻辑编号，独立于回放文件的来源通道；来源→逻辑由通道映射决定。
- **合并解码库**：同一逻辑通道多 DBC 按冲突策略合成的解码 `Dbc`。
