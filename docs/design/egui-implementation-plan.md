# CanScope egui 实施方案（开发基线）

> 版本：1.0
> 日期：2026-12-01
> 状态：**实施方案（待评审）** —— 后续原生化的开发与重构以本文为准
> 上位文档：[native-desktop-architecture.md](native-desktop-architecture.md)（架构决策与需求）
> 前置结论：已完成 egui / iced Spike，选定 **egui / eframe**；性能、中文 IME/文本、多窗口联动均验证通过。

---

## 0. 使用说明与当前状态

- 本文是原生化落地的实施基线：模块划分、技术选型、UI/图表/数据设计、迁移阶段与验收。
- 开发者/agent 先读 [native-desktop-architecture.md](native-desktop-architecture.md) 的 §1（需求）、§2（决策）、§4（数据层），再按本文实施。
- **Legacy 参照原则**：legacy 用于理解既有功能意图、交互语义和视觉方向，不是原生实现的模板；不得机械照搬 DOM/CSS 结构、像素布局或 Web 专属交互。应优先采用 egui 的布局、`Painter`、响应与状态模型实现；在保留用户目标和关键行为的前提下，按 egui 特性调整细节，并验证适配后的交互结果。
- **不要更换技术栈**（egui/eframe + wgpu），除非本文 §15 的退出条件被触发并修订文档。
- 当前状态（2026-12-07）：N0 Spike 完成；N1 `canscope-chartdata`（tag `egui-n1`）、N2 应用外壳（tag `egui-n2`）、N3 图表交互（tag `egui-n3`）完成；**N4 其余面板与真实数据接入完成（功能与手工验收，统一基准已接入；待真实窗口/WGPU 性能测量）**；N4.5 UI 设计系统详细设计已进入实施，图表面板交互与视觉持续打磨中；**N4.5 全页面视觉验收、回归截图及三平台验收尚未完成**；N5 平台集成与发布、N6 稳定与切换尚未开始，分别以 [n5-release-detailed-design.md](n5-release-detailed-design.md) 与本文 §12/§13 为计划依据。命令行/拖放打开、运行日志写文件按决策延后（不影响 N4），Ribbon 播放控制保留在回放面板。开发分支 `egui`，本地开发、暂不 push。
- 基准与结果见 [native-desktop-architecture.md](native-desktop-architecture.md) §7.6；基准代码与运行说明保留在 `spike` 分支（不纳入 main）。

---

## 1. 范围与目标

### 1.1 目标

在保留现有 Rust 领域层（parser / dbc / playback / core）的前提下：

1. 用 **egui/eframe** 重写桌面 UI（窗口、Ribbon、侧栏、对话框、表格、图表面板）；
2. 用 **wgpu** 实现曲线渲染（LOD、分轨/每信号独立 Y 轴、**单**图表窗口；多图表窗口与联动不在本次迁移范围，留待未来产品升级）；
3. 新增 **`canscope-chartdata`**：列式存储 + 多级 LOD + 内存预算 + 查询；
4. 保留 Tauri + WebView 版本作为 **legacy 回退基线**，直到功能对照通过。

### 1.2 非目标

- 不保留 Web 前端作为功能主线；
- 不引入 Qt/Slint/iced（已评估，未选）；
- 不做 Web/云端版本；
- 不重写现有解析/解码/回放逻辑。

### 1.3 需求索引

需求 R1~R7（百信号、10ms 级、数小时、独立 Y 轴/分轨、多窗口联动、交互完整、跨平台）与原生约束 N1~N6（IME、文本编辑、虚拟化表格、多窗口、平台集成、字体排版）见上位文档 §1.2/§1.3。

---

## 2. 技术基线

| 项 | 选择 | 说明 |
|---|---|---|
| UI 框架 | **egui 0.37 + eframe 0.37** | 已通过 Spike；立即模式 UI，自绘灵活 |
| GPU | **wgpu 30**（由 egui-wgpu 提供版本） | 不自引入第二份 wgpu |
| 图表集成 | `egui_wgpu::CallbackTrait` | 与 egui 共用 device/queue/render pass |
| 表格 | `egui_extras 0.37`（TableBuilder） | 虚拟化行；Spike 已用 show_rows 验证 10 万行 |
| 文件对话框 | `rfd 0.18` | 原生打开/保存 |
| 配置目录 | `directories 6` | 跨平台配置/缓存路径 |
| 序列化 | `serde` + `serde_json` | 工程文件、配置、布局 |
| 测试 | `egui_kittest 0.37`（dev） | 无头 UI 快照/交互测试 |
| 打包 | `cargo-packager 0.11` + `cargo-generate-rpm` | dmg / msi / deb / rpm（RPM 使用独立工具） |
| 更新 | `self_update 1.3` 或安装器 | 阶段 N5 决策 |
| 日志 | `tracing` + 文件 appender | 诊断与用户反馈 |

**版本纪律**：egui/eframe/egui-wgpu/egui_extras 固定同一 minor（0.37.x）；升级需单独评审（egui 仍为 0.x，API 会变）。

**许可**：egui/eframe/egui_extras/wgpu/egui_kittest 均为 MIT/Apache-2.0；rfd 为 MIT/Apache；自更新与打包工具需在 N5 复核。

**字体体系**（详见 [typography.md](typography.md)）：
- UI/标签：**IBM Plex Sans**（OFL-1.1）；
- 等宽数据：**JetBrains Mono**（OFL-1.1）；
- 中文回退：**Noto Sans SC**（OFL-1.1，完整字体、不做静态子集——DBC 信号名与用户输入可能包含任意中文）；
- 三个字体均随安装包捆绑，禁止依赖系统字体作为唯一方案（Linux 尤其不可靠）。

---

## 3. 进程与模块架构

### 3.1 单进程分层

```
┌──────────────────── canscope-desktop（eframe 可执行） ────────────────────┐
│  app.rs        eframe::App::ui → 布局与事件                                    │
│  ui/           Ribbon、侧栏、状态栏、对话框、表格、树                           │
│  workspace/    内部浮动窗口管理（拖拽/缩放/吸附/最大化/层级/持久化）             │
│  chart/        场景、布局、交互、wgpu 渲染器、egui_wgpu 回调                     │
│  data/         ChartDataClient（查询/缓存/版本）                               │
│  platform/     文件对话框、拖放、打包/更新、日志                                 │
│  settings.rs   配置读写                                                       │
└───────────────────────────────┬───────────────────────────────────────────┘
                                │ 普通 Rust 调用（无 IPC）
┌───────────────────────────────▼───────────────────────────────────────────┐
│  canscope-app-core（新增 lib）：应用状态与命令                                │
│  工程生命周期、回放会话、图表窗口注册表、联动组、设置、命令/事件                 │
└───────────────────────────────┬───────────────────────────────────────────┘
┌───────────────────────────────▼───────────────────────────────────────────┐
│  canscope-chartdata（新增 lib）：列式存储/LOD/预算淘汰/查询                    │
├───────────────────────────────────────────────────────────────────────────┤
│  canscope-core / parser / dbc / playback（已有，保持 UI 无关）                │
└───────────────────────────────────────────────────────────────────────────┘
```

### 3.2 框架隔离约定

- `canscope-core` / `canscope-chartdata` / `canscope-app-core` **不得依赖 egui/eframe/wgpu**。
- egui 类型只出现在 `canscope-desktop` 的 UI 与图表胶水层。
- 目的：可测试、可在紧急情况下更换 UI、图表算法与数据层可独立复用。

### 3.3 状态与线程

- 回放/采集线程向 `chartdata` 追加数据（内部加锁或单写线程 + 快照）。
- UI 线程按帧读取视图 + 查询切片；避免在 UI 线程做全量扫描。
- 通过版本号/脏标记驱动 `ctx.request_repaint()`；后台窗口降低刷新率。
- 应用状态以 `canscope-app-core` 为准；UI 只发送命令、读取状态。

---

## 4. 应用外壳（egui）

### 4.1 窗口模型

- **默认单 OS 主窗口**：保留现有"工作区 + 浮动面板"的交互模型，由 `workspace/` 在 egui 内实现（拖拽、缩放、吸附、最大化、最小化、层级、关闭）。
  - 曲线窗口、资源管理等仍为内部浮动面板，共享进程状态与 GPU 资源；
  - 报文监控（Trace）可通过标题栏切换按钮弹出为独立原生窗口，也可用同一位置的按钮停靠回工作区；首版仅对该面板开放。
  - 弹出窗口复用同一进程内的报文表格和状态，不改变面板关闭语义；关闭按钮关闭/隐藏面板，切换按钮只负责停靠。停靠时保留原工作区位置与尺寸；主工作区退出时关闭子窗口。
  - 弹出窗口使用自绘标题栏，提供移动、缩放、最小化、最大化和关闭；弹出状态仅在当前运行期间有效，不写入布局持久化。
- **窗口范围例外**：2026-12-01 的“仅内部浮动面板”决策被限定修订：除报文监控（Trace）外，仍不启用独立 OS 窗口。多图表窗口与联动留待未来产品升级。
- 窗口图标、最小尺寸、标题、macOS 关闭行为在 `NativeOptions` 配置。

### 4.2 布局

- 顶部 Ribbon（**N4.5 起采用 legacy Tab 结构**：文件/项目/分析/标定/诊断/仿真/采集/视图/工具/帮助 + 文件 Backstage；取代 N2/N4 的扁平分组）；
- 左侧资源管理侧栏（可折叠）；
- 中部工作区（浮动面板）；
- 底部状态栏（时间、数据点、缓存占用/警告、后台状态）；
- 主题：自定义深色 `Visuals`（背景、边框、强调色与现有 UI 对齐）；控件圆角/间距统一。

### 4.3 浮动窗口管理（`workspace/`）

实现状态机与几何计算，不依赖 egui 的 `Window` 默认装饰：

```rust
struct PanelWindow {
    id: PanelId,
    title: String,
    rect: Rect,          // 工作区坐标
    z: i32,
    minimized: bool,
    snap: SnapState,     // Floating / Max / Left / Right ...
    pre_max: Option<Rect>,
    visible: bool,
}
```

- 拖拽标题栏、八向缩放、最大化/还原按钮与双击切换、吸附（四边及四角共八方向；命中候选后显示预览，沿边/角越出工作区时继续显示，回到工作区并离开候选带（12pt 滞回）时取消，切换边缘/角落时更新预览，主键释放时提交；上下 5pt、左右 10pt）、层级置顶、关闭/最小化；点击面板任意可见区域都应置顶，Ribbon 再次打开已有面板时应恢复显示并置于最顶层，逻辑 z 顺序需同步到 egui Area 图层顺序；
- 布局持久化到配置文件（见 §11），启动恢复；
- 与 `app-core` 的窗口注册表同步，图表窗口的视图状态由图表模块持有。

### 4.4 对话框与菜单

- 工程新建/打开、通道配置、DBC 管理、图表设置、测量设置等：egui `Window`/模态；
- 文件选择统一走 `rfd`（§10）；
- 快捷键集中注册；输入控件获得焦点时不拦截编辑快捷键（与 Spike 的 IME 测试一致）。

---

## 5. 中文 IME 与文本编辑

- 使用 egui `TextEdit::singleline` / `TextEdit::multiline`（Spike 已验证）。
- 字体（遵循 [typography.md](typography.md)）：
  - Proportional：IBM Plex Sans → Noto Sans SC 回退；
  - Monospace：JetBrains Mono → Noto Sans SC 回退；
  - 在 `App::new` 中通过 `FontDefinitions` 注册，三个字体均捆绑，禁止只依赖系统字体。
- 文本能力：选择、复制/剪切/粘贴、撤销/重做、全选、Home/End、方向键、多行换行；
- 快捷键策略：全局快捷键仅在无文本控件焦点时生效；输入法组合期间不拦截按键；
- IME 候选窗：egui-winit 已实现 `set_ime_cursor_area`，Spike 中候选窗跟随光标正常；Windows/Linux 需实机复测；
- 单行输入场景：工程名、路径、过滤条件；多行：备注/粘贴的报文文本（如需）。

---

## 6. 虚拟化表格与树

- 表格：`egui_extras::TableBuilder` + `body.rows(row_height, total_rows, |row| ...)`，只构建可见行；
  - 10 万行 Spike 已通过（0.41ms/帧，含 tessellation）；
  - 列宽、排序、筛选、选中、多选、键盘导航；
  - 行数据来自 `TableRow` 视图模型，避免每帧格式化全部行（只格式化可见行）。
- 资源树：egui `CollapsingHeader` 或自绘树 + 懒加载；勾选、搜索、拖拽（后续）。
- 信号列表：中等规模，可用 `ScrollArea`；与图表联动选择/显隐。
- 列宽/排序/筛选状态持久化。

---

## 7. 图表模块

### 7.1 模块划分

```
chart/
  mod.rs            对外 API：ChartWindowState、ChartPanel（egui 绘制入口）
  scene.rs          ChartScene / LaneScene / SeriesScene
  layout.rs         绘图区、轴、分轨、刻度计算（纯函数）
  renderer.rs       wgpu 管线与缓冲管理（LOD 竖带 / 原始折线）
  callback.rs       egui_wgpu::CallbackTrait 实现
  interaction.rs    缩放/平移/光标/测量/吸附
  view.rs           每个图表窗口的视图状态（range、可见信号、Y 范围；联动组留待未来升级）
```

### 7.2 渲染路径

- 每个图表窗口：
  1. `ChartDataClient` 按 `view.range` + 可见信号查询 LOD/raw 切片；
  2. 生成 `ChartScene`（时间范围、lane 布局、每条信号的 MinMax 桶或原始点）；
  3. `ui.allocate_exact_size` 得到绘图区 rect；
  4. 添加 `egui_wgpu::Callback`，在 `prepare` 中上传实例/顶点缓冲，在 `paint` 中 `set_viewport` + draw；
  5. 轴、网格、刻度文字、游标、测量标签用 egui `Painter` 绘制（在回调之后，保证在最上层）。
- 渲染器只消费场景，不修改布局/尺寸/状态；尺寸与布局由 egui 输出（防呆约束见上位文档 §5.7）。
- 每个窗口独立 GPU 缓冲（按 view id 缓存）；共享同一个 `wgpu::Device/Queue`（来自 eframe `RenderState`）。
- 上传策略：仅在"数据版本/视图范围/LOD 层"变化时更新缓冲；纯重绘不重复上传。

### 7.3 绘制内容

- LOD 层：每桶一个实例化竖条（min→max），桶间可连线；颜色按信号；
- raw 层：折线（三角带/实例化线段），用于高倍放大；
- 分轨：每个 lane 独立 Y 比例尺与裁剪；只绘制可见 lane（滚动虚拟化）；
- 叠加：单 lane 多信号，每信号独立 Y 比例尺；轴列只展示主/选中信号（D1 策略）；
- 网格、坐标轴、刻度文字、单位、时间上下文标签：egui 绘制；
- 游标/测量：竖线 + 标签（egui），吸附采样与数值读取走原始数据。

### 7.4 交互

- 滚轮：X 缩放；在 Y 轴区域滚轮缩放对应信号的 Y 范围；
- 拖拽：绘图区与 X 轴刻度区均可平移 X；Y 轴列拖拽平移该信号 Y 范围；
- 跟随最新 / 暂停（冻结视图 + pin 数据）；
- 测量游标：T / ΔT；拖动、悬停、标签避让；
- 缩放/平移风格与当前产品一致；所有交互只改视图状态并标记脏。

### 7.5 多窗口与联动

> **本次 egui 迁移不做多图表窗口与联动**（同一时间仅 1 个图表窗口）；本节保留供未来产品升级参考。

- 图表窗口由 `app-core` 的图表窗口注册表管理；每个窗口持有 `ChartViewState`；
- 联动组 `LinkGroup { linked_x, linked_cursor, x_range, cursor_time }`：
  - 内部浮动窗口：共享内存状态，变更即通知其他窗口；
- 拖拽时 30Hz 广播联动；非活跃窗口降低刷新率/使用更粗 LOD；
- 联动默认只含 X 范围与光标时间；Y 范围与信号集合按窗口独立。

### 7.6 性能预算

沿用上位文档 §7.1：活跃窗口单帧 ≤ 8ms、≤ 150k 点/帧、非活跃联动窗口 ≤ 15fps。Spike 实测（100 信号 × 1500 桶）：prepare p95 2.08ms、paint p95 0.006ms、双窗口整帧 p95 4.21ms，满足预算。

---

## 8. 数据层（`canscope-chartdata`）

> 实现级设计（数据模型、分块、LOD、预算、查询、测试与实施步骤）见 [chartdata-detailed-design.md](chartdata-detailed-design.md)。

数据模型、精度、LOD、预算淘汰、暂停 pin 沿用上位文档 §4，差异：

| 项 | 设计 |
|---|---|
| 传输 | 进程内 Rust 调用；查询返回切片/迭代器，渲染器直接上传 GPU |
| 追加 | 回放/采集线程批量 append；写入时增量维护 LOD |
| 版本 | `data_version: u64`，UI 轮询/订阅判断是否需要刷新 |
| 预算 | 可用内存（`sysinfo` 或现有命令逻辑）→ 原始缓存上限 + 长期聚合 |
| 点查 | `value_at(series, t, dir)` 走原始数据（游标/测量/枚举） |
| Pin | 暂停/测量窗口 pin 相关块，解除后参与淘汰 |

建议 API（Rust）：

```rust
impl ChartDataStore {
    pub fn append(&mut self, series: &SeriesKey, samples: &[(f64, f32)]);
    pub fn query_window(&self, series: &[SeriesKey], t0: f64, t1: f64,
                        level: Option<u8>, max_points: u32, visible_lanes: &[SeriesKey])
                        -> WindowData<'_>;
    pub fn value_at(&self, series: &SeriesKey, t: f64, dir: Direction) -> Option<Sample>;
    pub fn session_info(&self) -> SessionInfo;
    pub fn data_version(&self) -> u64;
    pub fn set_budget(&mut self, bytes: u64);
    pub fn pin_window(&mut self, t0: f64, t1: f64) -> PinToken;
}
```

精度与时间戳策略（Float32 相对毫秒 / 可选 Float64）沿用上位文档 §4.1；测量精度通过原始点查保证。

---

## 9. 应用状态（`canscope-app-core`）

- 职责：工程生命周期、回放控制、图表信号注册、图表窗口注册、设置、缓存告警（联动组留待未来产品升级）；
- 命令模式：UI 发送 `Command`，core 更新状态并产生 `Event`/版本号；UI 依据版本重绘；
- 不依赖 egui；可用单元测试覆盖工程/回放/联动逻辑；
- 数据流：core → chartdata 追加；UI → chartdata 查询；core 维护视图元数据（窗口、联动）。
- 线程：回放/索引在后台线程；共享状态用锁或消息通道；避免 UI 线程阻塞。

---

## 10. 平台集成

| 能力 | 方案 |
|---|---|
| 文件对话框 | `rfd`（打开/保存/选择目录）；避免阻塞主线程过久，必要时异步 + 轮询 |
| 拖放 | eframe/egui 的 dropped files；打开 ASC/DBC/工程（**按 2026-12-04 决策延后至产品成型后**） |
| 窗口/DPI | eframe 处理 DPI；多显示器与缩放需三平台实测 |
| 菜单 | 应用内 Ribbon 为主；macOS 基础 App 菜单（可选） |
| 配置/缓存 | `directories` 的 config/cache 目录；JSON + 原子写 |
| 打包 | `cargo-packager`：macOS dmg、Windows msi、Linux deb；`cargo-generate-rpm`：Linux rpm |
| 更新 | `self_update` 或安装器；N5 定案 |
| 日志 | `tracing` + 滚动文件；错误上报（可选） |
| 单实例/文件关联 | N5 按需（单实例库/平台注册） |

**设置迁移**：legacy 的图表设置/面板布局存在 WebView localStorage 中，原生端无法直接读取。N2/N4 提供：
1. 默认值重置（接受重新配置）；或
2. legacy 版本新增"导出设置"功能生成 JSON，原生端导入。

**项目文件**：`.canscope` **保持向后兼容**（工程、面板布局、图表信号列表）；N4 以可选字段扩展（`playlist` 播放列表、`chart_view` 图表显示设置），旧版本忽略；曲线历史仍为会话数据，不落盘。

---

## 11. 测试策略

- **单元/属性测试**：chartdata（append/query/LOD/eviction/pin/precision）、布局与刻度、场景生成；
- **UI 测试**：`egui_kittest` 无头快照 + 交互；覆盖 Ribbon、对话框、表格滚动、图表窗口创建；
- **性能回归**：沿用 Spike 基准思路（代码在 `spike` 分支），新增 `canscope-bench` 测量：100 信号图表 prepare/paint、10 万行表格、查询延迟；
- **跨平台**：macOS 为主，Windows 与 Linux（wgpu Vulkan/GL）必须各跑一轮；
- **回归清单**：窗口操作、缩放/平移/暂停/测量、IME/文本编辑、表格、文件对话框、打包启动。

---

## 12. 实施阶段与工作包

| 阶段 | 内容 | 交付/验收 | 估计 |
|---|---|---|---|
| N0 | Spike（已完成） | egui 选定；§7.6 基准 | 完成 |
| N1 | `canscope-chartdata` | 列式存储/LOD/预算/查询 + 单测；查询 ≤ 4ms | 3~4 周 |
| N2 | 应用外壳 + 图表原型 | eframe 启动、Ribbon/侧栏/状态栏骨架、浮动窗口管理、单个图表窗口（wgpu） | 5~7 周 |
| N3 | 图表交互完整（单面板） | 交互完整、分轨/独立轴、暂停/测量/吸附/时间格式；多图表窗口与联动不在本次迁移范围（留待未来产品升级） | 3~4 周 |
| N4 | 迁移其余面板 + 真实数据接入（**已完成**） | 解析/回放/DBC 接入；报文表格、回放、资源/通道、信号树、工程/设置对话框、启动页；命令行/拖放打开延后至产品成型后 | 完成 |
| N4.5 | UI 设计系统与打磨 | 设计 token/排版收口、组件库、Lucide 图标、Ribbon Tab + Backstage、表格/图表/对话框视觉、三平台快照；N5 发布前置 | 4~6 周 |
| N5 | 平台集成与发布 | 打包、签名/公证、安装器优先更新、日志与诊断、三平台验证（rfd 已在 N4 接入；拖放/CLI 延后） | 3~5 周 |
| N6 | 稳定与切换 | 功能对照、性能回归、默认发布切换、legacy 保留 | 3~5 周 |

合计约 **6~12 个月**（小团队，含稳定期）。

> N2 的实现级设计（crate 结构、外壳、浮动窗口、图表原型、合成数据源、测试与验收）见 [n2-shell-detailed-design.md](n2-shell-detailed-design.md)。
>
> N3 的实现级设计（视图状态与交互、分轨/独立 Y 轴、暂停/测量/吸附/时间格式、单面板设备/资源重建、测试与验收）见 [n3-chart-detailed-design.md](n3-chart-detailed-design.md)；多图表窗口与联动不在本次迁移范围（留待未来产品升级），设计草稿保留在其中 §6。
>
> N4 的实现级设计（真实数据接入、报文表格、回放、DBC/通道/资源、信号树、工程/设置对话框、启动页、持久化与验收）见 [n4-panels-detailed-design.md](n4-panels-detailed-design.md)；N4 已完成（功能与手工验收），命令行/拖放打开与运行日志写文件按决策延后。
>
> N5 的实现级设计（打包/安装包、签名与公证、安装器优先更新、日志与诊断、平台收尾、CI 与三平台验收）见 [n5-release-detailed-design.md](n5-release-detailed-design.md)。
>
> N4.5 的实现级设计（设计 token、组件库、Lucide 图标、按启动页/主工作区/图表/报文表/回放/资源与对话框的 legacy 视觉对齐、三平台视觉回归）见 [n45-ui-design-system.md](n45-ui-design-system.md)。

### 12.1 迁移顺序与双轨

1. 保留 legacy Tauri 版本可运行；
2. 按 N1 → N2 → N3 先打通"图表主路径"；
3. N4 按使用频率迁移：报文表格/回放 → 资源管理 → 工程/设置；
4. N4.5 完成 UI 设计系统与视觉打磨后，再进入 N5 打包/发布；
5. 功能对照表逐项勾选，未通过不切换默认发布；
6. legacy 只修缺陷，新功能只进原生版本。

### 12.2 分支与集成策略（本地开发）

```
main（legacy，可发布）
  └── egui（长期集成分支，N1~N6）
        ├── egui-n1-chartdata   （可选阶段分支）
        ├── egui-n2-shell
        └── egui-n3-chart ...
```

- **`main`**：legacy WebView 的可发布基线，只接受缺陷修复，不再加新功能。
- **`egui`**：原生化集成分支，N1~N6 在此推进；**本地开发，暂不 push 远程**。
- **阶段分支（可选）**：每个阶段一个短分支（如 `egui-n1-chartdata`），完成后合并回 `egui`；单人顺序开发也可直接在 `egui` 上小步提交。

规则：

1. **共享 crate 先改 main**：`canscope-core/parser/dbc/playback` 的 API 变更先在 main 上以向后兼容方式落地，再把 main 合入 `egui`；避免两边分叉。
2. **native 专属 crate 只在 `egui`**：`canscope-chartdata`、`canscope-app-core`、`canscope-desktop`。
3. **定期合并 main → egui**：每 1~2 周或每个阶段开始前执行 `git merge main`，避免最终合并冲突。
4. **legacy 只修缺陷**；新功能只进 `egui`。
5. **N6 功能对照与验收通过前，不合并 `egui` → `main`**。

本地开发约定：

- 不 push 远程；但请至少保留里程碑 tag（`egui-n1`、`egui-n2`…），切换前在 main 打 `legacy-webview-<version>` tag 作为回退点；
- 仓库暂无 CI；N1 期间至少本地执行 `cargo fmt`、`cargo test -p canscope-chartdata` 与相关领域 crate 的测试，后续再补 CI。

### 12.3 文件映射（现有 → 新）

| 现有 | 去向 |
|---|---|
| `frontend/src/components/SignalChart.tsx` | `canscope-desktop/src/chart/*` |
| `frontend/src/App.tsx`（曲线/面板相关） | `canscope-app-core` + `ui/` |
| `frontend/src/components/windowing/*` | `workspace/`（重写为 egui 浮动窗口） |
| `frontend/src/components/FrameTable.tsx` | `ui/frame_table.rs`（TableBuilder） |
| `frontend/src/components/PlaybackPanel.tsx` | `ui/playback.rs` |
| `frontend/src/components/ResourceManager.tsx` | `ui/resource_manager.rs` + `app-core/dbc.rs` |
| `frontend/src/components/ChannelConfigDialog.tsx` / `DatabaseManagerDialog.tsx` | `ui/dialogs/` + `app-core/dbc.rs` |
| `frontend/src/components/WelcomeScreen.tsx` | `ui/welcome.rs`（启动页） |
| `frontend/src/components/SettingsPage.tsx` / `FrameTableSettings.ts` | `ui/dialogs/settings.rs` + `app-core/settings.rs` |
| `frontend/src/components/AddSignalDialog.tsx` / 其他对话框 | `ui/dialogs/` |
| `frontend/src/components/SignalChartSettings.ts` | `settings.rs` + 图表设置对话框 |
| 图表历史聚合/缓存（App.tsx 内） | `canscope-chartdata` + `app-core` |

---

## 13. 验收标准

- 性能：上位文档 §7.1；Spike 数据作为基线；
- 功能：窗口/面板操作、缩放/平移/跟随/暂停、测量/吸附、枚举/时间格式、表格滚动/筛选、文件对话框；
- 文本：中文 IME、文本编辑、CJK 渲染、快捷键无冲突；
- 内存：数小时会话按预算淘汰，无持续增长/抖动；
- 平台：macOS/Windows/Linux 启动、渲染、打包；
- 稳定性：连续操作 10 分钟无崩溃、无错位/空白。

---

## 14. 风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| egui 0.x API 变更 | 维护成本 | 固定 0.37.x；框架层隔离；升级单独评审 |
| 立即模式 UI 产品化工作量大 | 工期 | 先复用 egui 控件；统一 theme/widget 封装 |
| 浮动窗口管理自研 | 工期 | 复用现有交互规则；先实现最小拖拽/缩放/最大/层级 |
| IME 边界场景（多屏/死键） | 输入体验 | N3 前在 Windows/Linux 实机复测；保留故障记录 |
| 无障碍支持有限 | 合规/体验 | 本期键盘完整 + 高对比度；屏幕阅读器后续 |
| CJK 字体包体 | 安装包大小 | 使用 Noto Sans SC 子集（按需生成）或 Source Han 子集 |
| Linux wgpu 驱动 | 渲染失败 | Vulkan/GL 后端实测；软件渲染兜底评估 |
| 打包/更新链路新建 | 发布 | N5 尽早接入；三平台 CI 构建 |
| legacy 与原生分叉 | 维护 | legacy 只修缺陷；功能对照表 |

---

## 15. 退出条件与待定决策

### 15.1 退出条件（任一触发则重新评估）

- egui 在目标平台出现无法绕过的 IME/文本/多窗口阻塞；
- wgpu 在目标 Linux 环境无法稳定渲染且无可用后端；
- 性能实测无法达到上位文档 §7.1 且优化后仍不达标。

### 15.2 待定决策

| 编号 | 决策点 | 建议 |
|---|---|---|
| D2 | 文本编辑范围（是否支持富文本/长文本） | 本期纯文本；备注类多行即可 |
| D3 | 是否启用弹出独立窗口 | **已定：否**。仅内部浮动面板（2026-12-01 决策） |
| D4 | 表格组件（TableBuilder vs 自绘虚拟列表） | 先用 TableBuilder；不足再自绘 |
| D5 | 设置迁移策略 | **已定：接受重置**（2026-12-01 决策）；不提供 legacy 设置迁移 |
| D6 | 无障碍范围 | 键盘操作 + 高对比度；屏幕阅读器后续 |
| D7 | 更新机制 | **推荐：安装器优先**——内置“检查更新”下载并启动对应平台安装器；后续可选平台更新器（Sparkle / WinSparkle），Linux 更新交由发行版包管理器。理由：三端自替换（尤其 macOS 签名/Windows 占用文件）风险高，安装器流程更可靠 |
| D8 | Linux 目标发行版/后端 | **已定：使用 wgpu 默认后端**——macOS Metal、Windows DX12（Vulkan 回退）、Linux Vulkan（GL 回退）；Linux 实机验证 Vulkan 可用性，GL 作兜底 |
| D9 | CJK 字体与子集策略 | **捆绑完整 Noto Sans SC（OFL）+ JetBrains Mono**；不做静态子集——DBC 信号名与用户输入可能包含任意中文字符，静态子集会缺字；后续若包体不可接受，再评估运行时按需子集 |
| D10 | 是否引入 egui_dock | 默认否；浮动窗口自研保持现有 UX |

---

## 附录 A：依赖与许可

| crate | 版本 | 许可 | 用途 |
|---|---|---|---|
| eframe | 0.37 | MIT/Apache-2.0 | 应用框架（wgpu 后端） |
| egui | 0.37 | MIT/Apache-2.0 | UI |
| egui-wgpu | 0.37 | MIT/Apache-2.0 | 自定义渲染回调 |
| egui_extras | 0.37 | MIT/Apache-2.0 | 表格 |
| wgpu | 30（由 egui-wgpu 统一） | MIT/Apache-2.0 | GPU |
| rfd | 0.18 | MIT | 文件对话框 |
| directories | 6 | MIT/Apache-2.0 | 配置路径 |
| egui_kittest | 0.37 | MIT/Apache-2.0 | UI 测试（dev） |
| cargo-packager | 0.11 | MIT/Apache-2.0 | 打包 |
| self_update | 1.3 | MIT | 更新（候选） |
| IBM Plex Sans | — | OFL-1.1 | 拉丁 UI 字体 |
| JetBrains Mono | — | OFL-1.1 | 等宽数据字体 |
| Noto Sans SC | — | OFL-1.1 | CJK 完整字体（不做静态子集） |

## 附录 B：相关文档

- [native-desktop-architecture.md](native-desktop-architecture.md)：决策、需求、数据层、验收基线；
- [typography.md](typography.md)：字体族、字号、CJK、加载与许可约束；
- [chart-rendering-architecture.md](chart-rendering-architecture.md)：WebView legacy 方案与渲染算法参考（已降级）；
- `spike` 分支：Spike 基准代码与运行说明（不纳入 main）。
