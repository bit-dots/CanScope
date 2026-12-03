# N3 图表交互与分轨详细设计

> 版本：1.0
> 日期：2026-12-03
> 状态：**详细设计（待评审）** —— N3 实现以此为准
> 上位文档：[egui-implementation-plan.md](egui-implementation-plan.md) §7/§9/§12、[native-desktop-architecture.md](native-desktop-architecture.md) §3/§6/§9
> 前置：N1 `canscope-chartdata`（tag `egui-n1`）、N2 应用外壳与图表原型（tag `egui-n2`）均已完成
> 复用基线：[chart-rendering-architecture.md](chart-rendering-architecture.md) §5（场景/渲染/布局/交互算法）、§6（联动模型）、§7（性能与验收）
> 范围：图表交互完整、分轨/每信号独立 Y 轴、暂停/测量/吸附/时间格式、单面板设备/资源重建（**多曲线图表面板与联动组不在本次 egui 迁移范围，留待未来产品升级**）

---

## 0. 使用说明与已确认决策

- 本文是阶段 **N3** 的实现级设计。开发者先读上位文档 §7（图表模块）、§9（app-core）与 [n2-shell-detailed-design.md](n2-shell-detailed-design.md)（N2 已实现的外壳与单图表原型）。
- **术语澄清（编号冲突）**：本仓库同时存在「阶段 N3」与「约束 N3」。约束 N3 指 [native-desktop-architecture.md](native-desktop-architecture.md) §1.3 的「虚拟化表格」；本文件的 **N3 一律指阶段**「图表交互完整」。该阶段在上位计划中原含多窗口联动，但本决策为**单面板**：多曲线图表面板与联动不在本次 egui 迁移范围（见 §0 范围裁剪）。
- **不重新选型**（继承既定决策）：
  1. egui/eframe 0.37 + wgpu 30，不引入新的 UI/GPU 依赖；
  2. 仅内部浮动面板，不启用独立 OS 窗口；
  3. N3 继续使用**合成数据源**，不接回放（回放接入属 N4）；
  4. `canscope-app-core` / `canscope-chartdata` 不依赖 egui/wgpu；视图/交互/布局**数学**以纯函数实现（入参/出参为基础类型，便于单测），egui 绘制仅出现在 `canscope-desktop` 的胶水层；
  5. `app-core` 不依赖 egui（沿用 N2 框架隔离约定）。
- **范围裁剪（2026-12-03 决策）**：
  - **本次 egui 迁移不做多曲线图表面板**（同一时间只保留 1 个 Chart 面板，沿用 N2 限制）；
  - **多曲线图表面板、联动组、每面板 GPU 资源分桶、非活跃窗口降级均不在本次迁移范围，留待未来产品升级**（设计草稿保留在 §6，供未来参考）；
  - 因此本项目只需单份视图状态、单份 GPU 资源、单份数据客户端。
- **与 N2 的行为差异**：
  - N2 的「单 lane 叠加 + 共享 Y 轴 + 固定跟随 60s」升级为「叠加/分轨 + 每信号独立 Y 轴 + 缩放/平移/暂停」；
  - 图表面板数量仍为 1，`OpenPanel(Chart)` 行为不变（已存在则聚焦）。

---

## 1. 范围与目标

### 1.1 N3 目标

1. **完整交互**：X 缩放/平移、每信号 Y 缩放/平移、跟随最新、暂停/恢复、双击重置（需求 R6）；
2. **分轨视图 + 每信号独立 Y 轴**（需求 R4，硬性）；
3. **暂停 / 测量 / 吸附 / 时间格式**：暂停冻结视图并 pin 数据；T/ΔT 测量；读数吸附到样本；相对/时钟时间格式；
4. **单面板设备/资源重建**：target 格式变化重建、面板关闭释放、设备丢失的最小可用处理；
5. **可量化验收**：沿用上位文档 §9 与旧文档 §7 的指标，扩展 `--bench` 覆盖交互路径。

> 多曲线图表面板与联动组（需求 R5）**不在本次 egui 迁移范围，留待未来产品升级**；设计草稿保留在 §6。

### 1.2 N3 不做（留给 N4/N5）

- 回放/采集接入、真实工程与 DBC 信号（N4；N3 仍用合成数据）；
- 报文表格、资源管理、工程/设置对话框等业务面板（N4）；
- 文件对话框、安装包、更新、三平台 CI（N5）；
- **多曲线图表面板与联动组**（本次 egui 迁移保持单图表限制，留待未来产品升级，见 §6）；
- 长期归档层（N1b）、按信号 LOD 层级、无障碍完善（后续）。

### 1.3 现状与差距（基于 N2 代码）

| 模块 | N2 现状 | N3 需要 |
|---|---|---|
| `app-core/chart.rs` | 单 `ChartWindowState`（signals/visible/follow_span/y_range），无交互状态 | 在同一 `ChartWindowState` 上扩展 `ChartViewState`（X/Y/分轨/光标/测量/时间格式） |
| `app-core/state.rs` | `chart: Option<ChartWindowState>`（全局单例） | **保持单例**（本次迁移不做多面板，见 §6） |
| `data/client.rs` | 单一全局 client；固定 60s 跟随；无暂停 | 单 client；查询参数来自 view；暂停 pin 生命周期 |
| `chart/renderer.rs` | `CallbackResources` 存单个 `ChartRendererResources` | **维持单资源**（多面板分桶留待未来升级，见 §6） |
| `chart/scene.rs` | 单 `y_range` + 扁平 `series` | `lanes: Vec<LaneScene>`，每 lane/每信号独立 `y_range` |
| `chart/layout.rs` | 单 lane 网格/刻度 | lane 布局、虚拟化、Y 轴列、时间格式 |
| `workspace/mod.rs` | 单图表限制 | **保持单图表限制**（本次迁移不做多面板，见 §6） |

---

## 2. 技术基线与约束

- 依赖不变：`eframe/egui/egui-wgpu 0.37`、`wgpu 30`；无新增第三方 crate。
- 复用 `canscope-chartdata` 已有能力（N1，勿重造）：
  - `ChartDataStore::query_window(&self, request, out) -> Result<(), QueryError>`：窗口 LOD/原始查询；
  - `value_at(&self, key, t, Direction) -> Option<Sample>`：原始点查（读数/吸附/测量，精度保证）；
  - `pin_range(&self, series, t0, t1) -> PinToken` / `release_pin(&self, token)`：暂停/测量期间阻止淘汰；
  - `data_version() -> u64`、`session_info() -> SessionInfo`。
- 渲染表示不变：LOD 竖条以**实例化四边形**绘制；场景在 CPU 归一化为 NDC，`renderer` 只消费场景（详见 §5.4）。
- 时间单位约定：`app-core` 与 `chartdata` 用**绝对秒 f64**；桌面场景层沿用现状折算为**毫秒**（`ChartScene.x_range` 与 `LodPoint.x_ms` 为绝对毫秒，`x_ms = t_sec * 1000.0`）。

---

## 3. 视图状态模型（`app-core`，不依赖 egui）

### 3.1 数据结构

```rust
// crates/canscope-app-core/src/chart.rs（扩展）

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartWindowState {
    pub signals: Vec<ChartSignalRef>,
    pub visible: BTreeSet<SeriesKey>,
    pub view: ChartViewState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartViewState {
    pub x: XView,
    pub lanes: LaneMode,
    pub y: YOverride,          // 每信号手动 Y 范围；空 = 自动
    #[serde(default)]
    pub primary_signal: Option<SeriesKey>, // 叠加模式主轴；空时回退到首个可见信号
    pub time_format: TimeFormat,
    #[serde(skip)]             // 暂停态只在当前会话有效
    pub paused: bool,          // 暂停与否的唯一状态源
    #[serde(skip)]
    pub cursor: Option<f64>,   // 光标绝对秒
    #[serde(skip)]
    pub measurements: Vec<f64>,// T 与 T2 游标时间（0..2 个）
    #[serde(skip)]             // 运行期计数，不持久化
    pub revision: u64,         // 视图版本：任何影响映射的变更 +1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum XView {
    /// 跟随最新：范围 = [latest - span - padding, latest + padding]
    FollowLatest { span_secs: f64, padding_secs: f64 },
    /// 手动/冻结：固定范围（暂停即 Frozen）
    Manual { lo: f64, hi: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaneMode {
    /// 单 lane 叠加：所有可见信号同屏，各自独立 Y 比例尺
    Overlay,
    /// 每可见信号一条独立 lane，各自 Y 比例尺并裁剪
    Split,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct YOverride(pub BTreeMap<SeriesKey, (f64, f64)>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[default]
    RelativeSecs, // 12.34s
    RelativeMmSs, // 01:12.34
    Clock,        // 14:03:27.123（基于会话起点）
}

impl Default for ChartViewState {
    fn default() -> Self {
        Self {
            x: XView::FollowLatest { span_secs: 60.0, padding_secs: 0.0 },
            lanes: LaneMode::Overlay,
            y: YOverride::default(),
            primary_signal: None,
            time_format: TimeFormat::default(),
            cursor: None,
            measurements: Vec::new(),
            revision: 0,
        }
    }
}
```

- `XView::Manual` 同时承担「用户平移/缩放后的手动范围」与「暂停冻结」；`ChartViewState.paused` 是暂停状态的唯一真值源，workspace 只持有与之同步的 pin token。
- `YOverride` 按信号存手动范围；缺省信号使用自动范围（由当前窗口数据计算）。分轨模式下同一结构按 lane 内信号生效。
- `primary_signal` 记录叠加模式的主轴信号；隐藏该信号时回退到首个可见信号。叠加图例与分轨 lane 标题均可选择主轴信号。
- `revision` 是**视图版本**：任何影响像素映射的变更（X 范围、Y 覆盖、分轨模式、可见集合、主轴信号）都 +1；仅影响标签的变更（时间格式）不 +1（不触发 GPU 重传）。
- **与 N2 的字段迁移**：N2 `ChartWindowState` 上的 `follow_span_secs`、`y_range` 折叠进 `view`（`XView::FollowLatest.span_secs`、`YOverride`）。

### 3.2 视图数学（纯函数，可单测）

交互数学全部放到 `app-core/src/chart/view.rs`，输入/输出均为基础类型，不触碰 egui：

```rust
pub const MIN_SPAN_SECS: f64 = 0.001;   // 最小可见跨度
pub const MAX_SPAN_SECS: f64 = 24.0 * 3600.0 * 10.0;

/// 跟随窗口：latest 为主轴，右侧留 padding，左侧 span。
pub fn follow_range(latest: f64, span: f64, padding: f64) -> (f64, f64);

/// X 缩放：以 anchor_frac（0..1，相对当前范围）为锚点，按 factor 缩放。
pub fn zoom_range(lo: f64, hi: f64, anchor_frac: f64, factor: f64) -> (f64, f64);

/// X 平移：delta_frac 为相对当前跨度的位移（正=向未来）。
pub fn pan_range(lo: f64, hi: f64, delta_frac: f64) -> (f64, f64);

/// 夹紧：跨度限制在 [MIN_SPAN, MAX_SPAN]，且 t >= 0。
pub fn clamp_range(lo: f64, hi: f64) -> (f64, f64);

/// Y 缩放/平移（对单信号手动范围）。
pub fn zoom_y(range: (f64, f64), anchor_frac: f64, factor: f64) -> (f64, f64);
pub fn pan_y(range: (f64, f64), delta_frac: f64) -> (f64, f64);
```

- **状态转移**：在 `FollowLatest` 下发生平移/缩放时，先以「当前跟随窗口」为基准计算新范围，再切换到 `Manual`（即离开跟随）；`Manual` 下继续平移/缩放保持 `Manual`。
- **自动 Y**：由场景生成阶段（desktop）从查询结果计算 min/max 加余量；`YOverride` 存在时以手动范围为准。自动 Y 不写入 `app-core`（避免 UI 回写脏状态），但需要每帧确定，故放在 `data/client` 的场景计算里（与 N2 一致）。

### 3.3 版本/重查契约（核心）

`data/client` 依据「数据版本 + 视图 + 可见集合 + 像素」决定是否重查、是否重传 GPU：

| 变更 | 需要重查数据 | 需要重传实例 |
|---|---|---|
| 新数据（`data_version` 变化） | 是 | 是 |
| X 缩放/平移/跟随推进 | 是（新时间窗） | 是（x 映射变化） |
| Y 手动缩放/平移 | 否 | 是（y 映射变化） |
| 切换分轨/叠加、显隐信号 | 是（可见集合/分轨） | 是 |
| 仅像素尺寸变化（resize） | 否（`max_points` 未变时） | 是（`layout_revision`） |
| 时间格式切换 | 否 | 否（仅 egui 标签） |
| 光标移动/测量拖动 | 否 | 否（egui 叠加绘制） |

- `ChartScene.revision`：实例内容版本（数据/映射），参与上传判断；
- `ChartScene.layout_revision`：像素几何版本（宽度/DPR），参与上传判断；
- renderer 在 `revision` 或 `layout_revision` 变化时 `write_buffer`（沿用 N2 制度）。
- 查询缓存 key 扩展为 `(data_version, max_points, visible_keys, t0_ms, t1_ms, lane_mode)`。

---

## 4. 交互设计（egui 0.37）

交互**只修改 `app-core` 视图状态**（经 `Command`），不直接操作 GPU；所有变更走 §3.3 的版本契约。

### 4.1 命中区域划分

进入 `chart::render` 后，由 `layout` 计算并分配响应区域：

- **绘图区** `plot_rect`：`Sense::click_and_drag()`；
- **Y 轴列** `y_axis_rect`（叠加模式：主/选中信号一列；分轨模式：每 lane 一列）：`Sense::drag()`；
- **lane 区**（分轨）：每 lane 的绘图子矩形；
- **游标手柄**：测量游标竖线的可拖动窄条。

### 4.2 缩放

- **X 缩放**：指针悬停 `plot_rect` 且 `smooth_scroll_delta().y != 0` 时，以指针的 X 位置为锚点缩放：
  `factor = (-scroll_y * 0.0015).exp()`；发送 `Command::ZoomX`（字段见 §7）。
- **触控板/捏合**：`ui.input(|i| i.zoom_delta())`，同为 X 缩放（非 1 时）。
- **Y 缩放**：指针悬停某信号的 Y 轴列时，滚轮缩放该信号 `YOverride`（锚点为指针处的值），发送 `Command::ZoomY`。
- **限制**：`clamp_range` 保证跨度 ∈ `[MIN_SPAN_SECS, MAX_SPAN_SECS]`、`t >= 0`。

> egui API：`ui.input(|i| i.smooth_scroll_delta())`、`i.zoom_delta()`、`response.hovered()`、`response.hover_pos()`。

### 4.3 平移

- **X 平移**：`plot_rect` 上 `dragged_by(PointerButton::Primary)`，每帧 `drag_delta().x` → `delta_frac = -dx / plot_width`（反向：拖动内容向右即时间向过去）；
  `drag_started_by` 时若处于 `FollowLatest`，先转 `Manual`。
- **Y 平移**：在 Y 轴列上拖拽，`delta_frac = -dy / lane_height` → 平移该信号 `YOverride`。
- 平移**不**重查以外的状态，只更新视图；版本契约决定重查/重传。

### 4.4 跟随最新 / 暂停 / 恢复

- 工具栏按钮与快捷键（建议 `Space` 或工具栏）：`Command::TogglePause`。
- **进入暂停**：`app-core` 翻转 `ChartViewState.paused` 并将当前 `XView` 转为 `Manual { lo, hi }`（冻结）；workspace 观察 `paused` 转换，对可见信号调用 `pin_range(series, lo, hi)` 持有 `PinToken`。
- **恢复跟随**：`app-core` 清除 `paused` 并切回 `XView = FollowLatest`；workspace 观察状态转换并释放 pin。
- 暂停期间新数据继续写入 store，但视图不移动；pin 阻止相关块被淘汰。

### 4.5 光标与读数

- 指针悬停 `plot_rect` 时，`Command::SetCursor(Some(time))` → 写入 `app-core`；
- 读数：`ChartDataClient::read_at(key, t)` → `value_at(key, t, Direction::Nearest)`，以等宽字体显示时间与数值；
- 光标竖线由 egui `Painter` 绘制（叠加层）；**不**进入 wgpu。

### 4.6 测量 T / ΔT

- 单击 `plot_rect`（无拖拽）放置 T1；再次单击放置 T2；`measurements` 存于 `ChartViewState`；
- 竖线与标签由 egui 绘制；标签显示 `T1`、`T2`、`ΔT = |T2-T1|`，ΔT 标签单独放在下一行以减少窄面板重叠；
- 拖动测量标记移动游标（`Command::MoveMeasurement { index, time }`）；
- 游标时间**吸附**到最近样本时间（`value_at` 返回的 `timestamp`），保证 ΔT 与样本一致；
- 右键绘图区清除测量；双击重置视图时也清除测量。

### 4.7 吸附

- 读数与测量游标在松手/悬停时通过 `value_at(Nearest)` 取样本，而非取指针的浮点时间；
- 吸附只影响显示与测量落点，不改变视图范围。

### 4.8 时间格式

- 工具栏循环切换 `TimeFormat`（相对秒 → 相对 mm:ss → 时钟）；
- 影响：X 轴刻度标签、状态栏时间、光标/测量读数（统一走 `format_time`，见 §9）；
- 切换**不**触发数据重查或 GPU 重传。

### 4.9 双击重置

- 双击 `plot_rect`：恢复 `FollowLatest`（默认 span 60s，并清除暂停态）、清空该面板 `YOverride`（回到自动）和测量标记。

### 4.10 输入不冲突

- 全局快捷键仅在无文本控件焦点时生效（沿用 N2/Spike 约定）；
- 图表交互仅在对应 `Response` 命中时消费滚轮/拖拽，避免与侧栏/面板拖拽冲突。

---

## 5. 分轨与每信号独立 Y 轴

### 5.1 两种布局

- **叠加（Overlay）**：单 lane。所有可见信号叠在同一绘图区，各自使用**独立 Y 比例尺**（归一化到 lane 高度）；Y 轴列只展示「主/选中」信号的轴（旧文档 D1 策略）。
- **分轨（Split）**：每条可见信号一条独立 lane，各自独立 Y 比例尺与裁剪；Y 轴列每 lane 一列；lane 超出视口时可滚轮/拖动滚动条，**只查询、计算与绘制和视口相交的 lane**。
- 叠加图例或分轨 lane 标题的点击会设置 `primary_signal`；叠加时只有该信号的 Y 轴刻度显示，分轨时每个 lane 均显示自己的刻度。

### 5.2 lane 布局（纯函数，`chart/layout.rs`）

纯几何计算以 **f32 几何**入参/出参（不接收 `egui` 类型），便于单测；渲染阶段再转换为 `egui::Rect`。这样 `app-core` 与纯函数均不依赖 egui，符合框架隔离约定（egui 类型只出现在 desktop 的绘制胶水层）。

```rust
pub struct LaneRect {
    pub x: f32, pub y: f32, pub w: f32, pub h: f32, // 像素几何
    pub key: SeriesKey,
}

pub struct LaneLayout {
    pub plot: (f32, f32, f32, f32),   // x, y, w, h
    pub y_axis: (f32, f32, f32, f32),
    pub lanes: Vec<LaneRect>,         // 按可见顺序，通过 SeriesKey 与 scene.lanes 配对
    pub scroll_offset: f32,           // 分轨滚动
    pub content_height: f32,
    pub max_scroll: f32,
}

/// 只做几何计算，不感知数值；Y 范围由场景（§5.3）提供，二者通过 SeriesKey 配对。
pub fn compute_lanes(
    area: (f32, f32, f32, f32),       // 含 Y 轴列的视口区域
    visible: &[SeriesKey],
    mode: LaneMode,
    scroll_offset: f32,
) -> LaneLayout;
```

- 常量：`Y_AXIS_WIDTH = 56`、`LANE_GAP = 6`、`MIN_LANE_HEIGHT = 48`；分轨溢出时轴列右侧 8px 用作滚动条。
- `plot_rect` 扣除 Y 轴列宽；
- 分轨时 `lane_height = max(MIN_LANE_HEIGHT, (plot_h - gaps) / visible_count)`，若总高超过视口则启用 `scroll_offset` 与裁剪。
- 短 lane（高度 < 72px）使用 3 条 Y 轴刻度，避免最小高度时标签拥挤；更高 lane 使用 5 条。

### 5.3 场景扩展（`chart/scene.rs`）

```rust
pub struct ChartScene {
    pub x_range: (f64, f64),        // 绝对毫秒（沿用现状）
    pub plot_size: (f32, f32),
    pub lanes: Vec<LaneScene>,      // 数值分组；与 LaneLayout.lanes 同序
    pub revision: u64,
    pub layout_revision: u64,
}

pub struct LaneScene {
    pub key: SeriesKey,
    pub y_range: (f64, f64),        // lane 的 Y 范围（Split=信号范围；Overlay=主/自动）
    pub series: Vec<SeriesScene>,   // 每信号：自己的 y_range（叠加模式各自独立）
}

pub struct SeriesScene {
    pub key: SeriesKey,
    pub color: [u8; 4],
    pub auto_y_range: (f64, f64),
    pub y_range: (f64, f64),
    pub lod: Vec<LodPoint>,
    pub raw: Vec<Vec<(f64, f64)>>,
}
```

- **几何与数值分离**：像素几何来自 `LaneLayout`（§5.2），Y 范围/曲线来自 `ChartScene`；两者通过 `SeriesKey` 配对，不依赖数组顺序。

### 5.4 渲染（renderer 基本不变）

- `chart/mod.rs` 将 `LaneLayout` 与 `ChartScene` 中相同 `SeriesKey` 的 lane 配对；实例生成时把每个点按**所属 lane 的矩形 + 该信号的 Y 范围**归一化为 NDC（`x_ndc`、`y_min_ndc`、`y_max_ndc`）；
- 因此**单个 draw call** 即可绘制所有 lane 的全部实例，renderer 主路径无需改动（仍为实例化竖条）；
- **裁剪**：在生成实例时把 `y_fraction` clamp 到 `[0,1]`（即裁剪到 lane 内），避免超出 lane 的竖条越界；这比 per-lane scissor 简单，N3 采用之。若后续需要精确裁剪（如分轨 lane 内叠加多信号越界），再引入 per-lane scissor rect。
- 轴刻度、lane 分隔线、Y 轴标签、图例、游标、测量：全部 egui `Painter` 绘制（不进入 wgpu 文字）。
- 点击图例或 lane 标题更新主轴状态；由于交互在当帧场景构建之后处理，主轴刻度与映射下一帧生效（一帧延迟可接受）。

### 5.5 LOD 预算

- 每帧点数预算沿用 ≤ 150,000；`max_points_per_series = clamp(plot_width * 2, 500, 4000)`（沿用 N2）；
- `chartdata` 一次查询内所有信号统一层级；**按信号层级**为 N3.1 可选项（见 §16 待定）。
- 分轨时只查询与视口相交的可见信号（滚动外的 lane 不查询、不生成实例）。

---

## 6. 多曲线图表面板与联动（不在本次迁移范围，供未来产品升级参考）

> 2026-12-03 决策：**本次 egui 迁移不做多曲线图表面板与联动，留待未来产品升级。** 本节记录该能力的设计要点，本次实现**不包含**本节内容；保留以便未来升级时直接落地，避免重复调研。

### 6.1 本迁移期间的做法（单面板）

- 图表面板数量保持 **1**（沿用 N2）；`OpenPanel(Chart)` 若已存在则聚焦，不新建；
- 单份 `ChartDataStore`、单份 `ChartDataClient`、单份 GPU 资源（现状）；
- 视图状态单一（`ChartWindowState`），无联动组。

### 6.2 未来实现多面板时必做：GPU 资源按面板分桶

`egui_wgpu::CallbackResources` 是以 `TypeId` 为键的类型表，当前只保存**一个** `ChartRendererResources`。多面板时后插入者会覆盖先插入者，导致面板互相串数据。未来实现多面板时需改为：

```rust
struct ChartGpuResources { panels: HashMap<PanelId, PanelGpu> } // 唯一插入 CallbackResources 的类型
struct PanelGpu {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    buffer_capacity: u64,
    instance_count: u32,
    revision: u64,
    layout_revision: u64,
    target_format: wgpu::TextureFormat,
}
```

- `ChartRenderer` 携带 `panel_id`，`prepare`/`paint` 按 `panel_id` 获取/创建资源；
- 面板关闭时移除对应 `PanelGpu`；`target_format` 变化时仅重建该面板管线。

### 6.3 未来升级：每面板运行时与联动组

- 每面板 `ChartPanelRuntime { client: ChartDataClient, pin: Option<PinToken> }`，关闭时释放 pin 与 GPU 资源；
- `app-core` 的 `chart: Option<ChartWindowState>` 改为 `charts: HashMap<PanelId, ChartWindowState>`；
- 联动组 `LinkGroup { linked_x, linked_cursor, x_range, cursor_time }`：默认只联动 X 范围与光标时间，Y 与信号集合独立；同进程共享状态、每帧合并写入即可（无需 popout/30Hz 网络节流）；用「来源面板」标记 + 无变化跳过来避免反馈环；
- 非活跃/不可见面板跳过渲染与查询，可对 `max_points` 折半做粗 LOD 降级。

---

## 7. app-core 命令与事件扩展

```rust
pub enum Command {
    // 已有：OpenPanel/ClosePanel/FocusPanel/SetPanelRect/SetPanelSnap/SetPanelMinimized/
    //       ToggleSidebar/SetSidebarWidth/ToggleSignalVisible/SetChartSignals
    // 说明：OpenPanel(PanelKind::Chart) 语义改为「总是新建」，受面板上限约束（§6.5）。
    TogglePause { panel: PanelId, latest_secs: f64 },
    ZoomX { panel: PanelId, anchor_secs: f64, factor: f64, latest_secs: f64 },
    PanX { panel: PanelId, delta_frac: f64, latest_secs: f64 },
    SetFollowLatest { panel: PanelId, span_secs: f64 },
    SetManualX { panel: PanelId, lo: f64, hi: f64 },
    ZoomY { panel: PanelId, key: SeriesKey, base_range: (f64, f64), anchor_frac: f64, factor: f64 },
    PanY { panel: PanelId, key: SeriesKey, base_range: (f64, f64), delta_frac: f64 },
    ClearYOverride { panel: PanelId, key: Option<SeriesKey> },
    SetLaneMode { panel: PanelId, mode: LaneMode },
    SetPrimarySignal { panel: PanelId, key: SeriesKey },
    SetCursor { panel: PanelId, time: Option<f64> },
    AddMeasurement { panel: PanelId, time: f64 },
    MoveMeasurement { panel: PanelId, index: usize, time: f64 },
    ClearMeasurements { panel: PanelId },
    SetTimeFormat { panel: PanelId, format: TimeFormat },
}
```

- **本次迁移只有 1 个图表面板**，`panel` 字段固定为当前图表 id；保留该字段以便未来多面板升级无需改命令签名。
- `apply` 返回 `Event` 并递增 `revision`；视图变更同时递增 `ChartViewState.revision`；
- 几何/视图转移全部在 `app-core`（纯函数 + 单测）；UI 只发送命令、读取状态。
- `app-core` 不持有数据 store，也无法独立推导实时窗口和自动 Y 范围。因此 `TogglePause`/`ZoomX`/`PanX` 携带执行时的 `latest_secs`；`TogglePause` 依据 `ChartViewState.paused` 切换，UI 不维护第二份暂停状态；`ZoomY`/`PanY` 携带当前自动 Y 的 `base_range`（若已有手动覆盖则以覆盖为准）。这些只是命令输入快照，不写入独立状态。
- 暂停切到 `Manual` 时冻结当前跟随范围；恢复时切回 `FollowLatest`，以手动范围跨度作为新的跟随跨度、padding 归零。

---

## 8. 暂停、测量与 pin 生命周期

| 事件 | 动作 |
|---|---|
| 进入暂停 | `ChartViewState.paused = true`，`XView.Manual = 当前窗口`；workspace 对可见信号 `pin_range(t0,t1)` 持有 token |
| 暂停中切换可见信号 | 对新可见集合补 pin（对已有范围），旧的不再需要则 release 后重 pin |
| 暂停中缩放/平移 | 更新 `Manual` 范围；若超出已 pin 范围，release 旧 token 并以新范围重新 pin |
| 恢复跟随 | `ChartViewState.paused = false`，`XView = FollowLatest`；释放 pin |
| 关闭图表面板 | 释放 pin；GPU 资源保留（单面板有界）或清理 |
| 测量（暂停内） | 复用暂停的 pin 范围；测量时间吸附到样本 |
| 测量（实时） | 不 pin（数据实时，读数即时）；拖动测量时读取当前值 |

- `chartdata` 的 `pin_count` 语义已由 N1 提供；N3 只需正确管理 token 生命周期与范围变化。
- pin 只影响淘汰，不影响查询/追加（N1 保证）。
- 在绘图区单击放置最多两个测量标记，位置吸附到最近样本；拖动标记可调整时间，右键清除。两标记同时存在时显示 `ΔT`；实时测量不额外 pin。

---

## 9. 时间格式与格式化（纯函数）

```rust
pub fn format_time(seconds: f64, format: TimeFormat, session_start: Option<f64>) -> String;
pub fn format_axis_tick(seconds: f64, format: TimeFormat, ...) -> String; // "nice" 步长标签
```

- `RelativeSecs`：`12.34s`；`RelativeMmSs`：`01:12.34`；`Clock`：`HH:MM:SS.mmm`（基于会话起点）；
- 轴刻度步长沿用旧文档「nice」算法（`TIME_AXIS_INCREMENTS` 的最小实现子集）；
- 轴标签/状态栏/读数统一调用，避免各处格式不一致。

---

## 10. 数据客户端扩展（`desktop/data`）

### 10.1 查询参数来源

```rust
pub fn update(
    &mut self,
    view: &ChartViewState,          // 来自 app-core
    plot_size: (f32, f32),
    visible: &[SeriesKey],          // Split 时仅包含与视口相交的 lane
    latest: f64,
    layout: &LaneLayout,
) -> Result<Arc<ChartScene>, QueryError>;
```

- `t0/t1`：`FollowLatest` → `follow_range(latest, span, padding)`；`Manual` → `(lo, hi)`；
- `max_points`：`clamp(plot_width*2, 500, 4000)`；
- 高倍放大：当窗口内原始样本数 < `max_points` 时，`chartdata` 自动返回 `SeriesWindow::Raw`（N1 已支持）；游标/测量读数始终走 `value_at`。

### 10.2 场景生成

- 依据 `LaneMode` 组织 lane **数据**（§5.3）：Overlay 单 lane、每信号独立 Y；Split 每信号一 lane；像素几何由 `chart/mod` 调 `compute_lanes`（§5.2）生成后按 index 配对；
- Split 查询只传入当前 `LaneLayout.lanes` 的 key；暂停 pin 仍覆盖全部可见信号，避免滚动后已缓存数据被淘汰；
- 自动 Y：按窗口结果计算每信号 min/max（手动覆盖优先）；
- 归一化为 `LaneScene/SeriesScene`，写入复用缓冲；
- 设置 `revision`（内容变化）与 `layout_revision`（像素变化）。

### 10.3 缓存

- N3 沿用 N2 的**单一** `ChartDataClient`（单面板）；
- 查询 key 见 §3.3；命中则复用 `Arc<ChartScene>`，仅映射变化时重算实例。

---

## 11. 持久化

- `ui-layout.json` schema 升级到 **v2**（`UI_LAYOUT_VERSION = 2`）：
  - 图表面板持久化（单面板）：`signals`、`visible`、`view.x`（仅 `FollowLatest` 的 span/padding 或 `Manual` 范围）、`lanes`、`y`（手动覆盖）、`primary_signal`、`time_format`；
  - **不持久化**：暂停状态、pin、测量游标、光标、曲线数据（会话数据）。
- v1 → v2：加载 v1 时用默认 `ChartViewState` 迁移（接受重置，沿用 D5 决策）；
- 原子写与加载失败回退沿用 N2 `config.rs`。

---

## 12. 设备/资源重建与健壮性

- **target_format 变化**：沿用 N2，重建图表面板管线；
- desktop 每帧从 eframe `Frame` 读取当前 `target_format`；`ChartRenderer` 检测变化后重建管线，callback resource 缺失时惰性创建管线与实例缓冲。
- **设备/表面丢失**（驱动重置、休眠、DPR 变化重建）：eframe/egui-wgpu 重建 render state 时，清理并重建图表面板 GPU 资源；最小实现为在 `prepare` 中捕获创建失败、记录 `tracing::error!` 并跳过绘制，下一帧重试；
- **面板关闭/重开**：关闭时释放 pin；GPU 资源可保留（单面板、容量有界，重开时按新 revision 复用/重建）或显式清理，二者取其一即可；重开时惰性重建；
- **健壮性**：空数据（`SeriesWindow::Empty`）不产生实例；视图范围越界用 `clamp_range`；lane 不足 `MIN_LANE_HEIGHT` 时滚动。

---

## 13. 性能与验收

### 13.1 指标（沿用上位文档 §9 / 旧文档 §7.1）

| 指标 | 目标 |
|---|---|
| 活跃窗口单帧（update+prepare+paint） | ≤ 8ms |
| 每帧点数 | ≤ 150,000 |
| 100 信号窗口查询 | ≤ 4ms（进程内） |
| 最大化/还原、拖动面板/侧栏 | 与 rect 一帧对齐，无错位/空白 |
| 暂停/测量读数 | `value_at` p95 ≤ 20µs（N1 实测 0.62µs） |

### 13.2 基准用例（N3 扩展）

- A 分轨滚动：100 信号 × 100Hz × 10min，Split 模式滚动；
- B 叠加缩放/平移：20 信号 × 1h，连续缩放/平移；
- C 叠加极端：100 信号 × 1h（点数预算生效）；
- G 暂停/测量：暂停后悬停 100 信号，读数延迟与精度；
- `--bench` 扩展：每 60 帧交替执行正/负 5% 的 X 平移，统计交互变更次数、重查次数、缓冲重传次数、帧 p95；场景视图只共享 LOD/raw 数组，不在每帧克隆样本缓冲。

### 13.3 功能验收清单

- X 缩放/平移、Y 缩放/平移、跟随、暂停/恢复、双击重置；
- 分轨/叠加切换，每信号独立 Y 轴，Y 轴列正确；
- 光标读数、T/ΔT 测量、吸附、时间格式切换；
- 暂停 pin 生效（超预算不淘汰 pinned 块），恢复解 pin；
- 关闭图表面板释放 pin；GPU callback 资源有界保留，格式变化或资源缺失时可重建；
- 布局 v1→v2 迁移与重启恢复。

---

## 14. 测试计划

### 14.1 单元/属性测试（`app-core`）

- 视图数学：`follow_range`/`zoom_range`/`pan_range`/`clamp_range`/`zoom_y`/`pan_y`（边界、锚点、最小跨度）；
- 命令：暂停/恢复、缩放/平移状态转移（FollowLatest→Manual）；
- pin 状态机：进入/恢复/范围变化/关闭的 pin token 生命周期（可用 mock store 或直接对 `ChartDataStore`）；
- 持久化：v2 round-trip、v1→v2 迁移。

### 14.2 纯函数测试（`chart/layout`）

- lane 布局（Overlay/Split、滚动裁剪、最小高度）；
- 刻度位置、时间格式格式化；
- 坐标映射（x/y，含 lane 偏移）。

### 14.3 UI 测试（`egui_kittest`）

- 打开图表面板（单面板）；
- 滚轮缩放、拖拽平移、双击重置；
- 暂停/恢复按钮；
- 点击放置、拖动测量标记，右键清除，并验证 T1/T2/ΔT 显示。

### 14.4 性能回归

- 扩展 `--bench` 覆盖 §13.2；记录 p50/p95、查询次数、重传次数、GPU 资源变更计数。

### 14.5 手工回归

- 沿旧文档 §7.3 回归清单（缩放/平移/暂停/测量/吸附/时间格式/DPR）；
- IME/文本编辑与快捷键不冲突（沿用 N0/N2 结论）。

---

## 15. 工作包与排期

| 工作包 | 内容 | 验收 |
|---|---|---|
| N3a | `app-core` 视图状态模型、视图数学纯函数、命令/事件、版本契约、时间格式、单测 | 视图数学与状态机单测通过 |
| N3b | egui 交互：X/Y 缩放、平移、跟随、暂停/恢复、双击重置、光标读数、吸附、工具栏 | kittest + 手工回归通过 |
| N3c | 分轨/叠加、每信号独立 Y 轴、lane 布局/虚拟化、场景扩展、Y 轴列 | 分轨基准 A 达标；轴对齐 |
| N3d | T/ΔT 测量、单面板设备/资源重建、bench 扩展、场景数据复用/减少 LOD 与 raw 缓存克隆、验收调优 | 用例 G 达标；帧预算内 |

合计约 **3~4 周**（与上位计划一致；单人顺序开发）。

---

## 16. 风险与待定决策

| 编号 | 事项 | 建议/缓解 |
|---|---|---|
| R2 | 分轨渲染越界 | 实例生成时 clamp 到 lane；必要时 per-lane scissor |
| R3 | 暂停 pin 范围随视图变化频繁重 pin | 合并为「范围变化超过阈值才重 pin」，并在恢复/关闭时确保释放 |
| R5 | 设备丢失恢复不完整 | N3d 暂缓创建失败捕获：wgpu 资源创建 API 不返回 `Result`，错误作用域结果异步；阻塞帧等待或缓存无效资源都不安全。N5 需结合 eframe 设备重建生命周期实现可重试恢复和日志 |
| D-N3-1 | 叠加模式 100 信号轴展示 | 沿用旧文档 D1：只给主/选中信号显示独立轴列，其余隐藏；分轨承担全可见 |
| D-N3-3 | 测量是否必须暂停 | 建议实时可测量但不 pin；需要稳定 ΔT 时提示暂停 |
| D-N3-4 | 按信号 LOD 层级 | N3 先用统一层级；数据差异大再作 N3.1 |
| D-N3-5 | lane 滚动交互 | N3 先支持滚轮/滚动条；拖拽 lane 排序后续 |

> 多曲线图表面板与联动组（含 GPU 资源分桶、反馈环、最大面板数）不在本次 egui 迁移范围，留待未来产品升级；设计要点见 §6。

---

## 附录 A：与上位文档对应

| 上位要求 | 本设计 |
|---|---|
| R4 分轨/独立 Y 轴 | §5 |
| R5 多窗口联动 | **不在本次迁移范围**（草稿 §6，留待未来产品升级） |
| R6 交互完整（缩放/平移/暂停/测量/吸附/时间格式） | §4/§8/§9 |
| plan §7 图表模块 | §3~§6 |
| plan §9 app-core 命令模式 | §7 |
| plan §12 N3 交付 | §15 |
| 旧文档 §5 渲染算法 | §5.4（实例化竖条，单 draw call） |
| 旧文档 §6 联动模型 | **不在本次迁移范围**（草稿 §6.3） |
| 旧文档 §7 性能/验收 | §13/§14 |

## 附录 B：术语

- **视图状态（ViewState）**：每个图表面板的 X/Y 范围、分轨模式、光标、测量、时间格式；唯一状态源在 `app-core`。
- **联动组（LinkGroup）**：共享 X 范围与光标时间的图表面板集合；Y 与信号独立。（**不在本次迁移范围**，见 §6）
- **lane**：分轨模式下的单个信号绘图条带；叠加模式下只有一条 lane。
- **pin**：暂停/测量期间阻止数据块被淘汰的引用计数（`chartdata` 提供）。
- **revision / layout_revision**：实例内容版本 / 像素几何版本，驱动 GPU 缓冲上传判断。
