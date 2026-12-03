# N2 应用外壳与图表原型详细设计

> 版本：1.0
> 日期：2026-12-02
> 状态：**详细设计（待评审）** —— N2 实现以此为准
> 上位文档：[egui-implementation-plan.md](egui-implementation-plan.md) §12、[native-desktop-architecture.md](native-desktop-architecture.md)
> 前置：N1 `canscope-chartdata` 已完成并通过验收（tag `egui-n1`）

---

## 0. 使用说明与已确认决策

- 本文是 N2 的实现级设计；开发者先读上位文档与 [chartdata-detailed-design.md](chartdata-detailed-design.md)。
- **已确认的产品决策**：
  1. `canscope-app-core` 在 N2 建立，按正常/完整版设计（不是临时占位）；
  2. N2 图表使用**合成数据源**（不接回放）；
  3. Ribbon 先做骨架（入口与占位），完整功能后续迁移；
  4. 字体文件**提交到仓库**固定版本；如缺失可人工下载，路径见 §2.3；
  5. **N2 只支持一个图表面板**（窗口管理器仍按多面板设计，但限制图表实例数为 1）。

---

## 1. 范围与目标

### 1.1 N2 目标

交付一个可运行的 `canscope-desktop` 原型：

1. eframe + wgpu 启动，主题、字体、DPI 正常；
2. Ribbon / 侧栏 / 状态栏骨架；
3. 内部浮动窗口管理器（拖拽、缩放、吸附、最大化、层级、关闭、布局持久化）；
4. 一个图表面板：从 `canscope-chartdata` 读取合成数据，wgpu 渲染 LOD 曲线；
5. 验证“最大化/还原、缩放后绘图正确”这一历史 bug 类别在单引擎架构下不再出现；
6. 可重复的性能基准（帧时间、prepare/paint、数据查询）。

### 1.2 N2 不做（留给 N3/N4/N5）

- 回放/采集接入（使用合成数据）；
- 图表缩放/平移/暂停/测量/吸附（N3）；
- 分轨视图、每信号独立 Y 轴（N3）；
- 多图表面板与联动（本次 egui 迁移不做，留待未来产品升级）；
- 报文表格、回放面板、工程对话框等业务迁移（N4）；
- 安装包/更新/文件对话框（N5）；
- 运行时字体子集、无障碍完善（后续）。

### 1.3 图表原型的视图范围

N2 图表采用**单 lane 叠加（overlay）+ 共享 Y 轴**：

- 所有可见信号叠加显示，共用一条自动 Y 范围（根据可见数据/信号物理范围计算）；
- 固定跟随最新（例如最近 60s），不做交互缩放/平移；
- 分轨与每信号独立轴在 N3 实现；
- 这样可以先验证数据管线、wgpu 渲染、resize、性能，而不引入 N3 的交互/布局复杂度。

---

## 2. 技术基线与资源

### 2.1 Crate 与依赖

| crate | 职责 |
|---|---|
| `canscope-core/parser/dbc/playback` | 现有领域层，N2 不改 |
| `canscope-chartdata` | 数据存储/LOD/查询（N1，已完成） |
| **`canscope-app-core`（新增）** | 应用状态、面板注册表、图表窗口状态、命令/事件、配置持久化；**不依赖 egui** |
| **`canscope-desktop`（新增，bin）** | eframe 应用、UI、浮动窗口、图表渲染与数据适配 |

依赖（版本需与 N1/方案一致）：

```toml
eframe = { version = "0.37", default-features = false, features = ["wgpu", "default_fonts", "clipboard", "accesskit"] }
egui = "0.37"
egui-wgpu = "0.37"
wgpu = "30"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
directories = "6"
tracing = "0.1"
tracing-subscriber = "0.3"
rfd = "0.18"               # N5 才大量使用；N2 可先不引入
egui_kittest = "0.37"      # dev-dependency
```

（eframe 的 feature 组合在实现时按平台补齐 x11/wayland；macOS 先跑通。）

### 2.2 字体资源（提交到仓库）

目录与文件：

```
assets/fonts/
  IBMPlexSans/
    IBMPlexSans-Regular.ttf
    IBMPlexSans-Medium.ttf
    IBMPlexSans-SemiBold.ttf
    IBMPlexSans-Bold.ttf
    OFL.txt
  JetBrainsMono/
    JetBrainsMono-Regular.ttf
    JetBrainsMono-Medium.ttf
    OFL.txt
  NotoSansSC/
    NotoSansSC-Regular.ttf
    NotoSansSC-Medium.ttf
    OFL.txt
```

- 全部为 SIL OFL-1.1；随包附带 `OFL.txt`；
- 优先使用静态 TTF（egui 文本栈对 TTF 支持最稳）；不要提交变量字体；
- 如仓库中暂缺，人工下载后放到上述路径即可：
  - IBM Plex Sans：<https://github.com/IBM/plex>（`IBM-Plex-Sans/fonts/complete/ttf/`）
  - JetBrains Mono：<https://github.com/JetBrains/JetBrainsMono>（`fonts/ttf/`）
  - Noto Sans SC：<https://github.com/notofonts/noto-cjk>（`Sans/SubsetOTF/SC/` 或 Google Fonts 静态 TTF；需确认 egui 可解析，若 OTF 有问题改用 TTF 构建）
- 文件体积：Noto Sans SC 约 8~16MB，总计约 20MB；可接受（D9 决策：完整字体，不做静态子集）。

### 2.3 字体注册

`App::new` 中构造 `FontDefinitions`：

- Proportional：`IBM Plex Sans` → `Noto Sans SC`（CJK 回退）；
- Monospace：`JetBrains Mono` → `Noto Sans SC`（仅回退）；
- `TextStyle` 映射见 [typography.md](typography.md) §7（Small 11px、Body 13~14px、Button 13px、Heading 16px、Monospace 11px）；
- 禁止依赖系统字体；启动时若字体缺失，日志明确报错并使用 egui 默认字体兜底（开发期）。

---

## 3. Crate 与模块结构

### 3.1 `canscope-app-core`

```
crates/canscope-app-core/src/
  lib.rs
  state.rs        // AppState、revision
  project.rs      // ProjectInfo 占位（名称/信号列表）
  panel.rs        // PanelId/PanelKind/PanelWindow/WorkspaceState、布局操作
  chart.rs        // ChartWindowState（x_range、信号集合、可见性、Y 范围）
  command.rs      // Command / Event
  persistence.rs  // 布局/设置的序列化 schema 与读写
  error.rs
```

职责：

- 唯一状态源：面板集合、每个面板的窗口几何/层级/吸附/可见性、图表窗口状态；
- 命令式 API：UI 发送 `Command`，core 修改状态并递增 `revision`；UI 读取状态并渲染；
- 纯几何/状态逻辑可单元测试；不引入 egui/wgpu 类型；
- N2 只实现“一个图表面板”的业务规则，但数据结构支持多图表（本次迁移不做多图表窗口，留待未来产品升级）。

### 3.2 `canscope-desktop`

```
crates/canscope-desktop/src/
  main.rs
  app.rs             // eframe::App::ui，组装外壳与工作区
  theme.rs           // 颜色/间距/字号 token
  fonts.rs           // 字体加载与 FontDefinitions
  ui/
    ribbon.rs        // 顶部 Ribbon 骨架
    sidebar.rs       // 资源/信号侧栏骨架
    statusbar.rs     // 底部状态栏
    panel_frame.rs   // 浮动面板标题栏/边框/拖拽把手
  workspace/
    mod.rs           // 工作区渲染与交互
    geometry.rs      // 纯几何：拖动/缩放/吸附/最大化的计算与测试
  chart/
    mod.rs           // 图表窗口 UI（视口、轴、图例）
    scene.rs         // ChartScene 生成
    renderer.rs      // wgpu 管线、每窗口缓冲管理
    callback.rs      // egui_wgpu::CallbackTrait
    layout.rs        // 绘图区/lane/刻度（N2 单 lane）
  data/
    synthetic.rs     // 合成数据源（线程 + append_batch）
    client.rs        // 查询封装、版本检测、缓冲复用
  config.rs          // 配置目录/加载保存
  bench.rs           // --bench 模式：测帧时间并输出 JSON
```

框架隔离：`app-core`、`chartdata`、`chart/scene|layout` 不出现 egui/wgpu 类型；`chart/renderer|callback` 是唯一 GPU 胶水层。

---

## 4. 应用引导与主题

### 4.1 启动

- `main.rs`：初始化 tracing（控制台 + 文件）、读取配置、`eframe::run_native`；
- `NativeOptions`：`Renderer::Wgpu`、默认窗口 1400×900、最小 1000×640、标题 "CanScope"、图标（N2 可用占位）；
- `App::ui`（eframe 0.37 的根 Ui API）：组装 Ribbon / Sidebar / Workspace / Statusbar；
- 退出前保存布局（`App::save` 或 on_exit）。

### 4.2 主题（与现有 UI 对齐）

颜色 token（来自 `index.css`）：

| token | 值 |
|---|---|
| bg-primary | `#181A1B` |
| bg-secondary | `#202324` |
| bg-tertiary | `#282C2D` |
| border | `#393E3F` |
| text-primary | `#E2E5E3` |
| text-secondary | `#A1A8A5` |
| text-muted | `#7F8885` |
| accent | `#C68A4A` |
| accent-hover | `#D49A5B` |
| success/warning/error | `#64A77B / #D4A04C / #D7746E` |

- 自定义 `egui::Visuals`：背景、面板填充、控件圆角、边框、选中态；
- 间距：沿用 `item_spacing`（8×6 左右）；Panel 边距统一；
- 字号按 typography.md；标题/状态栏/数据列字体显式区分。

---

## 5. 外壳布局

```
┌──────────────────────────────────────────────┐
│ Ribbon（骨架高度 64）                          │
├───────────────┬──────────────────────────────┤
│ Sidebar 240   │ Workspace（浮动面板）           │
│ 资源/信号列表  │                              │
│（可折叠）      │                              │
├───────────────┴──────────────────────────────┤
│ StatusBar（时间/数据点/缓存/FPS）              │
└──────────────────────────────────────────────┘
```

### 5.1 Ribbon（骨架）

- 分组：连接/测量（在线/启动/停止仅展示与禁用态）、报文（`曲线` 按钮打开图表面板）、记录与回放（占位）、分析/工具（占位）；
- 按钮统一组件：图标 + 文本，支持禁用/激活态；
- `曲线` 命令：`Command::OpenPanel(PanelKind::Chart)`；
- N2 不实现真实连接/回放动作。

### 5.2 Sidebar

- 面板标题"信号"、数量徽标；
- N2 显示 `app-core` 中的信号列表（来自合成数据源的元数据），支持选中/显隐（显隐只更新图表状态；N2 图表读取 `visible`）；
- 可折叠；宽度可拖拽（最小 180，最大 400），宽度持久化。

### 5.3 StatusBar

- 左：时间（合成数据最新时间）、选中信号值（占位）；
- 右：数据点数、缓存占用（来自 `SessionInfo`）、FPS（可选调试）；
- 告警位（缓存超预算等）。

---

## 6. 浮动窗口管理器（内部面板）

### 6.1 数据模型（app-core）

```rust
pub struct PanelWindow {
    pub id: PanelId,
    pub kind: PanelKind,      // Chart / Resource / Placeholder...
    pub title: String,
    pub rect: Rect,           // 工作区坐标
    pub z: i32,
    pub visible: bool,
    pub minimized: bool,
    pub snap: SnapState,      // Floating / Maximized / Left / Right / Top / Bottom
    pub pre_max: Option<Rect>,
    pub min_size: Size,
}
```

### 6.2 操作与几何（`workspace/geometry.rs`，纯函数 + 单测）

- `drag_to(rect, delta, workspace)`：夹紧到工作区；
- `resize(rect, direction, delta, min)`：八向缩放，夹紧；
- `snap_zone(pointer, workspace)`：边缘/半屏吸附判定；
- `apply_snap(rect, snap, workspace)`：最大化/左右/上下/居中等；
- `restore_from_max`：恢复 `pre_max`；
- `hit_test(rect, cursor)`：标题栏/边/角/内容；
- `bring_to_front`：z 递增与重新编号。

### 6.3 交互（egui）

- 每个面板一个 `egui::Area`（固定 order = z），自定义标题栏与边框；不使用 egui 默认 `Window` 装饰；
- 标题栏拖拽：鼠标按下→捕获→每帧用 pointer delta 更新 rect；双击最大化/还原；
- 八向缩放把手：边缘/角落 `Sense::drag()`；
- 最小尺寸、工作区夹紧；
- 聚焦：点击面板任意位置置顶；
- 最小化：标题栏收起到状态栏或工作区底部（N2 采用"隐藏内容、保留标题条"的简单形式）；
- 关闭：从注册表移除；图表面板关闭后释放其 GPU 缓冲；
- **N2 限制**：最多一个 `Chart` 面板；`OpenPanel(Chart)` 若已存在则聚焦而不是新建。

### 6.4 持久化

- `ui-layout.json`（config 目录）：schema 版本、窗口列表（id/kind/rect/z/visible/snap/minimized）、sidebar 宽度/是否可见；
- 原子写（临时文件 + rename）；加载失败回退默认布局；
- 不持久化曲线历史/临时视图（N2 固定跟随最新）。

---

## 7. 图表原型

### 7.1 视图状态（app-core/chart.rs）

```rust
pub struct ChartWindowState {
    pub signals: Vec<ChartSignalRef>,   // 来自合成数据源
    pub visible: BTreeSet<SeriesKey>,   // 可见信号
    pub follow_span_secs: f64,          // N2 固定 60s，跟随最新
    pub y_range: Option<(f64, f64)>,    // None = 自动
}
```

- N2 无 x 缩放/平移；范围 = `[latest - follow_span, latest]`；
- Y 范围：自动 = 可见信号在当前窗口内的 min/max 加余量（使用 `SessionInfo`/查询结果计算）；N2 不暴露手动 Y 调整。

### 7.2 数据适配（`data/client.rs`）

- 持有 `Arc<RwLock<ChartDataStore>>`（与合成线程共享）；
- 每帧检查 `data_version()`；版本变化或视图变化时查询：
  ```rust
  WindowRequest {
      series: &visible_keys,
      t0, t1,
      max_points_per_series: (plot_width_px * 2).clamp(500, 4000),
      level: None,
  }
  ```
- 查询结果写入复用的 `WindowData`；把 `SeriesWindow` 转成 `ChartScene`；
- Y 范围：遍历可见结果取 min/max；若无数据用信号物理范围或 [-1,1]。

### 7.3 场景与渲染

```rust
pub struct ChartScene {
    pub x_range: (f64, f64),
    pub y_range: (f64, f64),
    pub plot_size: (f32, f32),
    pub series: Vec<SeriesScene>,   // 颜色、LOD 桶/原始点
    pub revision: u64,              // 数据/视图版本，用于避免重复上传
    pub layout_revision: u64,       // 绘图区宽度变化时更新实例宽度，无需重新查询
}
```

- 渲染器（`chart/renderer.rs`）：
  - 从 eframe `RenderState` 取唯一 `Device/Queue`；
  - 管线：instanced quad（每桶一个竖条 min→max），per-instance color/thickness；`target_format` 由 RenderState 提供；
  - 每图表面板独立实例缓冲（N2 只有 1 个），缓冲按需扩容，仅在 `scene.revision` 或 `scene.layout_revision` 变化时 write_buffer；
  - overlay 单 lane：x 映射到 `[0, width]` 的 NDC，y 映射共享 Y 范围；
  - `egui_wgpu::CallbackTrait`：`prepare` 上传（如需要），`paint` 设置 viewport + draw；
  - 轴/刻度/图例/时间标签：egui `Painter` 绘制（不进入 wgpu 文字）；
  - 颜色：沿用信号颜色算法（可从 N1/旧前端移植 hue 去冲突逻辑）。
- 正确性约束：
  - 渲染器不改变画布/布局尺寸；绘图区 rect 由 egui 布局提供；
  - 最大化/还原、面板拖拽缩放后，下一帧必须绘制到新 rect（单引擎、无陈旧状态）；
  - 不做每帧全量上传；纯 resize 更新 viewport，宽度变化时仅重传实例宽度、不重查数据（除非 LOD 需变化）。

### 7.4 图表面板 UI

- 自定义标题栏（与浮动窗口一致）；内容：
  - 顶部小工具条（预留：视图模式、设置；N2 禁用/占位）；
  - 绘图区：egui `allocate_exact_size` + wgpu callback；
  - 底部：X 轴刻度 + 时间上下文（相对时间，格式复用旧逻辑的最小子集）；
- 空数据：显示"等待数据"。
- 状态：关闭 → 释放图表面板 GPU 资源。

---

## 8. 合成数据源（N2）

- 线程 `synthetic`：按 100Hz 生成 N 条信号（默认 8；性能模式可 100）：
  - 正弦 + 噪声 + 不同相位/幅值；
  - 每 10ms 批量 `append_batch`（写锁），提交后请求 egui 重绘以唤醒空闲窗口；
- 信号元数据注册到 `ChartDataStore` 与 `app-core`（名称/单位/颜色/范围）；
- 配置：环境变量或 CLI：`CANSCOPE_BENCH_SERIES`、`CANSCOPE_BENCH_RATE`、`CANSCOPE_BENCH_SECONDS`；
- 退出时停止线程（JoinHandle + AtomicBool）。

---

## 9. app-core（完整版 N2 范围）

- `AppState`：`project: ProjectInfo`（占位）、`panels: Vec<PanelWindow>`、`chart: Option<ChartWindowState>`、`ui: UiState`（sidebar 宽度/可见）、`revision: u64`；
- `Command`：`OpenPanel(kind)`、`ClosePanel(id)`、`FocusPanel(id)`、`SetPanelRect{...}`、`SetPanelMaximized`、`ToggleSidebar`、`SetSidebarWidth`、`ToggleSignalVisible(key)` 等；
- `apply(command) -> Event/revision`；几何/状态转移全部在 core；
- `persistence`：`UiLayout { version, panels, sidebar }`；
- 单元测试：打开/关闭/聚焦、拖拽夹紧、缩放最小尺寸、吸附、最大化恢复、布局序列化 round-trip、单图表限制。

---

## 10. 配置与持久化

- 配置目录：`directories::ProjectDirs::from("com", "canscope", "CanScope")`（macOS: `~/Library/Application Support/com.canscope.CanScope`；Windows/Linux 对应路径）；
- `ui-layout.json`：见 §6.4；
- `app.json`（可选）：未来设置；N2 只存布局；
- 错误处理：读取失败使用默认布局并记录日志；写入失败不崩溃。

---

## 11. 测试与验收

### 11.1 单元测试

- `app-core`：面板增删、z-order、拖拽/缩放/吸附/最大化几何、布局 JSON round-trip、单图表限制；
- `chart/layout`：坐标映射、刻度位置、自动 Y 范围（纯函数）；
- `data/client`：LOD 层选择/查询结果转换（可用小合成集）。

### 11.2 UI 测试（egui_kittest）

- 外壳快照（Ribbon/Sidebar/Statusbar）；
- 点击"曲线"打开图表面板；
- 面板最大化/还原、关闭；
- 字体加载后的中文快照（可选）。

### 11.3 性能与正确性验收

- `--bench` 模式：启动窗口 + 合成 100 信号 × 100Hz，运行 300 帧后输出 JSON：
  - update/prepare/paint p50/p95；
  - 查询次数与耗时；
  - 退出码 0。
- `CANSCOPE_BENCH_SECONDS` 可在 `--bench` 模式下覆盖默认 300 帧停止条件；未设置时固定运行 300 帧。
- 基准建议使用 `cargo run --release -p canscope-desktop -- --bench`；启动时预填 60 秒合成历史，确保覆盖 LOD/WGPU 路径。
- 验收指标：
  - 单图表 update + prepare + paint p95 ≤ 8ms（目标 ≤ 11ms 帧预算）；
  - prepare 只在数据/视图变化时发生（纯 resize 不重查）；
  - 连续最大化/还原、拖拽缩放 10 次后，曲线/轴/网格始终与新 rect 对齐；
  - 无空窗、错位、陈旧轴标签。

### 11.4 功能验收清单

- 启动、主题、字体（中文正常）；
- Ribbon 骨架可操作；曲线按钮打开图表；
- Sidebar 显隐/宽度调整/持久化；
- 浮动面板：拖拽/缩放/吸附/最大化/还原/最小化/关闭/置顶；
- 布局重启后恢复；
- 单图表渲染合成数据，60s 跟随最新；
- 关闭图表后重新打开正常。

---

## 12. 工作包与排期

| 工作包 | 内容 | 预计 |
|---|---|---|
| N2a | crate 脚手架、主题、字体、外壳骨架（Ribbon/Sidebar/Statusbar） | 1.5~2 周 |
| N2b | app-core 面板模型 + 浮动窗口交互 + 布局持久化 | 1.5~2 周 |
| N2c | 合成数据源 + 数据客户端 + wgpu 渲染器 + 单图表窗口 | 2~3 周 |
| N2d | 性能模式、UI/单元测试、验收与调优 | 1 周 |

合计 **5~7 周**（与上位计划一致；单人顺序开发）。

---

## 13. 风险与待定

| 风险/待定 | 说明与建议 |
|---|---|
| 字体文件体积/可用性 | Noto Sans SC 约 8~16MB；提交固定版本；缺失时按 §2.2 路径人工放入 |
| egui 0.37 API | 仍为 0.x；固定版本，框架层隔离 |
| 浮动窗口自研工作量 | 先实现最小可用集（拖拽/缩放/最大化/层级），吸附可后置；几何纯函数+单测 |
| wgpu 每窗口资源 | N2 仅 1 图表；资源随面板关闭释放；上下文丢失处理留 N3 |
| 性能目标 | 100 信号叠加共享 Y 轴；N2 只验证渲染/数据路径，分轨性能 N3 |
| 持久化 schema | 带版本号；加载失败回退默认 |
| app-core 范围 | 只做 N2 需要的状态/命令；不提前实现回放/工程逻辑 |
| Ribbon 范围 | 骨架 + 曲线入口；其他按钮占位/禁用 |
| 单一图表限制 | N2 硬限制 1 个 Chart 面板；本次 egui 迁移保持单面板，多图表窗口留待未来产品升级 |

---

## 附录 A：与上位计划对应

| 上位计划 N2 项 | 本设计 |
|---|---|
| eframe 启动/主题/字体 | §4 |
| Ribbon/侧栏/状态栏骨架 | §5 |
| 浮动窗口管理 | §6 |
| 单图表窗口（wgpu） | §7 |
| 合成数据源 | §8 |
| app-core | §3.1/§9 |
| 测试与验收 | §11 |
| 工作包 | §12 |
