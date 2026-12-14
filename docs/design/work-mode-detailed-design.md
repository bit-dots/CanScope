# 工作模式（离线 / 在线）详细设计

> 版本：1.0
> 日期：2026-12-08
> 状态：**详细设计（待实施）** —— 实现与验收以本文为准
> 上位文档：[n45-ui-design-system.md](n45-ui-design-system.md) §2/§3/§5、[egui-implementation-plan.md](egui-implementation-plan.md)、[n4-panels-detailed-design.md](n4-panels-detailed-design.md)
> 前置：Ribbon legacy Tab 结构、状态栏、通道配置均已实现（当前 `egui` 分支）
> 范围：应用级工作模式的状态模型、Ribbon 模式选择、状态栏模式标识；不涉及在线采集、设备连接或硬件映射实现

---

## 0. 使用说明与已确认决策

- 本文只描述 **工作模式** 这一个横切功能；实现时先读 §2 状态模型与 §4 改动清单。
- **D-WM-1 工作模式属于应用级状态**，不是工程级配置。`离线分析（Offline）` 为默认且当前唯一可用模式；`在线采集（Online）` 作为已规划能力显示，置灰不可选。
- **D-WM-2 不持久化模式**：不写入 `.canscope` 工程，不写入 `settings.json`。模式将来由能力/连接状态驱动，而不是保存用户偏好。
- **D-WM-3 采集 Tab 不参与本次改动**。硬件配置归 **通道配置**：现有「硬件映射 · 暂未支持」占位（`ui/resource/channel_config.rs`）是未来逻辑通道 → 物理通道映射的落点；`采集` Tab 保持 legacy「功能开发中」占位。
- **D-WM-4 模式选择放在 Ribbon `分析` Tab 的 `连接 / 测量` 组**，与 legacy 的 `在线` 按钮位置一致；状态栏左侧提供常驻只读标识。
- **D-WM-5 当前没有 `Online` 的进入路径**：不新增 `Command::SetWorkMode`，不实现连接/采集逻辑；`Online` 只作为枚举值与禁用 UI 存在。
- **D-WM-6 离线行为零变化**：回放、图表、报文表、DBC、通道配置、工程与设置全部保持现状；所有现有测试应原样通过（除本文列出的签名/标签更新）。

---

## 1. 目标与非目标

### 1.1 目标

1. 在应用状态中引入 `WorkMode { Offline, Online }`，默认 `Offline`；
2. Ribbon `分析 → 连接 / 测量` 组显示「离线分析（选中）」与「在线采集（置灰）」；
3. 状态栏左侧常驻显示当前模式「离线分析」；
4. 为将来在线采集预留清晰的状态与 UI 边界，但不引入任何在线行为；
5. 保持与 legacy Tab 结构、N4.5 token/组件规范一致。

### 1.2 非目标

- 在线采集、设备连接、连接状态机、实时数据管线；
- 通道配置的硬件映射实现（仅保留现有占位）；
- `采集` Tab 的内容改造；
- 工作模式的工程/设置持久化；
- 快捷键、通知、欢迎页模式选择。

---

## 2. 状态模型

### 2.1 枚举

新增 `crates/canscope-app-core/src/mode.rs`：

```rust
/// 应用级工作模式。
///
/// 当前只有 `Offline` 可达；`Online` 为已规划能力，UI 置灰展示。
/// 不参与工程/设置序列化。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkMode {
    #[default]
    Offline,
    Online,
}
```

- 不实现 `serde::Serialize/Deserialize`：模式不持久化（D-WM-2）；
- `Offline` 在每次启动、每次新建/打开工程时都保持不变（都是 `Offline`），无需重置逻辑；
- 不在 app-core 中放 UI 文案，中文标签留在 desktop（与现有做法一致）。

### 2.2 AppState

`crates/canscope-app-core/src/state.rs` 的 `AppState` 增加字段：

```rust
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppState {
    pub project: ProjectInfo,
    pub ui: UiState,
    pub panels: Vec<PanelWindow>,
    pub chart: Option<ChartWindowState>,
    pub session: SessionSnapshot,
    pub settings: AppSettings,
    pub next_panel_id: u64,
    pub workspace: PanelRect,
    pub revision: u64,
    pub work_mode: WorkMode,
}
```

- 放在末尾，避免影响现有字段顺序与阅读；
- `AppState` 已 `derive(Default)`，`WorkMode` 默认 `Offline` 即可；
- 不加入 `SessionSnapshot`：会话会随工程加载/回放频繁替换，而工作模式是应用级、跨工程保持的状态；
- 当前没有 setter：`Online` 不可达。未来接入在线时再增加 `Command::SetWorkMode` 与连接状态机，不在本次实现。

### 2.3 导出

`crates/canscope-app-core/src/lib.rs`：

```rust
mod mode;

pub use mode::WorkMode;
```

---

## 3. UI 设计

### 3.1 Ribbon：分析 Tab → 连接 / 测量

现状（`ui/ribbon.rs`，`RibbonTab::Analysis`）：

```text
连接 / 测量
[在线(禁用)] [启动] [停止]
```

目标：

```text
连接 / 测量
[● 离线分析] [○ 在线采集(禁用)] [启动] [停止]
```

- `离线分析`：选中态、可聚焦但点击无动作（已经是当前模式）；Lucide `WifiOff`；
- `在线采集`：禁用态，Lucide `Radio`，tooltip「在线采集功能开发中」；
- `启动` / `停止` 保持原语义，仅服务离线回放；
- 组标题保持「连接 / 测量」；内容区已有横向滚动，按钮变多不会截断。

#### 选中态实现

现有 `ribbon_button` 没有 selected 状态。**不要**给 17 个调用点逐个加参数，改为新增内部 helper：

```rust
fn ribbon_button(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    ribbon_button_with_active(ui, icon, label, enabled, false, tooltip)
}

fn ribbon_button_with_active(
    ui: &mut Ui,
    icon: Lucide,
    label: &str,
    enabled: bool,
    active: bool,
    tooltip: &str,
) -> egui::Response { /* 现有实现 + active 视觉 */ }
```

`ribbon_button_with_active` 在现有实现基础上：

- 文字/图标颜色：`active` 时用 `palette.text_primary`，否则维持现有 `text_secondary` / `text_muted`；
- `active` 时在按钮底部画 2px `palette.accent` 指示条（与 Tab 激活样式一致）：
  - 左右各内缩 8px，`CornerRadius::same(1)`；
- 其余 hover/focus/disabled 视觉保持现有规则。

调用方式：

```rust
let offline = state.work_mode == WorkMode::Offline;
ribbon_button_with_active(
    ui,
    Lucide::WifiOff,
    "离线分析",
    true,
    offline,
    "当前工作模式：离线分析（使用本地 ASC 文件）",
);
ribbon_button_with_active(
    ui,
    Lucide::Radio,
    "在线采集",
    false,
    false,
    "在线采集功能开发中",
);
```

- 点击 `离线分析` 不改变状态（无命令）；
- `在线采集` 由 `add_enabled_ui(false, ...)` 保证不可点击、不可聚焦、tooltip 仍可见（沿用现有 `online` 按钮行为）。

### 3.2 状态栏：常驻模式标识

现状（`ui/statusbar.rs`）：左侧只有设置按钮 + 分隔线，随后是右对齐区域。

目标：设置按钮之后、右对齐区域之前插入只读模式 chip：

```text
[⚙] | [WifiOff 离线分析]                        [通知] [日志] [播放状态] [缓存…]
```

- 图标：`Lucide::WifiOff`，13px，`palette.text_secondary`；
- 文字：`RichText::new("离线分析").font(sans_font(11.0, 400)).color(palette.text_secondary)`；
- tooltip：「当前工作模式：离线分析。在线采集功能开发中」；
- 纯展示，无点击、无 hover 背景；
- 状态栏高度 24px、左内边距 8px 不变。

未来在线时，同一位置显示 `在线 · <设备名>` 或 `在线 · 未连接`；本次不实现。

### 3.3 app.rs 传参

`ui::statusbar::render` 增加 `work_mode: WorkMode` 参数，调用处传 `self.state.work_mode`：

```rust
events.extend(ui::statusbar::render(
    root,
    &mut self.statusbar_state,
    self.session.snapshot().playback.state,
    source_loaded,
    self.state.work_mode,
    cache_usage_bytes,
    self.session.cache_limit_bytes(),
    self.available_system_memory_bytes,
    &self.runtime_log_filter,
));
```

Ribbon 已持有 `&mut AppState`，直接读 `state.work_mode`，无需改函数签名。

### 3.4 文案表

| 位置 | 文案 | 说明 |
|---|---|---|
| Ribbon 按钮 | `离线分析` | 选中态 |
| Ribbon 按钮 | `在线采集` | 禁用态 |
| Ribbon tooltip（离线） | `当前工作模式：离线分析（使用本地 ASC 文件）` | |
| Ribbon tooltip（在线） | `在线采集功能开发中` | 与其他未开发功能一致 |
| 状态栏 chip | `离线分析` | 只读 |
| 状态栏 tooltip | `当前工作模式：离线分析。在线采集功能开发中` | |

保持中文、无 emoji、无 `×/—` 等文本符号（N4.5 规则）。

---

## 4. 代码改动清单

| 文件 | 改动 | 说明 |
|---|---|---|
| `crates/canscope-app-core/src/mode.rs` | **新增** `WorkMode` | §2.1 |
| `crates/canscope-app-core/src/lib.rs` | `mod mode;` + `pub use mode::WorkMode;` | §2.3 |
| `crates/canscope-app-core/src/state.rs` | `AppState.work_mode` 字段 | §2.2；附默认值单测 |
| `crates/canscope-desktop/src/ui/ribbon.rs` | `ribbon_button_with_active`；`连接 / 测量` 组替换在线按钮 | §3.1；更新受影响的测试标签 |
| `crates/canscope-desktop/src/ui/statusbar.rs` | `render` 增加 `work_mode`；左侧模式 chip；更新测试调用 | §3.2 |
| `crates/canscope-desktop/src/app.rs` | 传 `self.state.work_mode` | §3.3 |
| `docs/design/n45-ui-design-system.md` | 可选：§0 增加一行指向本文 | 便于发现，不改变设计 |

**不修改**：`ui/resource/channel_config.rs`、`采集` Tab 占位、工程/settings 序列化、`SessionSnapshot`、`Command`/`Event`。

---

## 5. 实施任务

| 任务 | 内容 | 验证 |
|---|---|---|
| M1 | app-core：`WorkMode` + `AppState.work_mode` + 导出 | `cargo test -p canscope-app-core`；新增默认值断言 |
| M2 | Ribbon：`ribbon_button_with_active` + 两个模式按钮 | `cargo test -p canscope-desktop`；新增/更新 Ribbon 测试 |
| M3 | 状态栏：`work_mode` 参数 + 模式 chip + `app.rs` 传参 | 状态栏测试更新；新增 chip 断言 |
| M4 | 全量验证与文档 | `cargo fmt --check`、desktop/app-core 全测试；目视检查 100/150% DPI |

预计工作量：**0.5–1 人日**。

---

## 6. 测试要求

### 6.1 app-core

- `AppState::default().work_mode == WorkMode::Offline`；
- `WorkMode` 的 `Copy/Eq/Default` 行为（可选）。

### 6.2 Ribbon

- 渲染后存在 `离线分析`、`在线采集` 两个按钮；
- 点击 `在线采集` 后 `state.work_mode` 仍为 `Offline`（禁用不可点）；
- 现有 `group_caption_is_centered_under_its_buttons` 的第一个按钮标签由 `在线` 改为 `离线分析`，居中断言保持；
- 选中态目前不做像素级断言（视觉验收覆盖）；如需自动化，可给按钮 `WidgetInfo` 增加 active 描述，非必需。

### 6.3 状态栏

- `render` 调用点全部补 `work_mode` 参数（当前 6 个测试 + `app.rs`）；
- 新增断言：默认渲染包含标签 `离线分析`；
- 现有通知/日志/内存/缓存测试保持通过。

### 6.4 回归

- `cargo fmt --check -p canscope-desktop -p canscope-app-core`；
- `cargo test -p canscope-desktop -p canscope-app-core --offline`；
- 手工：新建/打开工程后 Ribbon 分析 Tab 显示模式按钮；状态栏显示「离线分析」；在线按钮置灰且 tooltip 正确；离线回放全流程不变。

---

## 7. 验收标准

1. 默认进入工程即为「离线分析」模式，状态栏可见；
2. `分析 → 连接 / 测量` 同时显示「离线分析（选中）」与「在线采集（置灰）」；
3. 「在线采集」不可点击、不可聚焦，hover 显示「在线采集功能开发中」；
4. 点击「离线分析」不产生任何状态变化或事件；
5. `采集` Tab、通道配置（含「硬件映射 · 暂未支持」）、工程/settings 均无改动；
6. 离线回放、图表、报文表、DBC、侧栏行为与改动前一致；
7. 无新增裸 hex、硬编码字体或文本符号；
8. 全部自动化测试通过。

---

## 8. 风险、决策与未来演进

### 8.1 为什么放在 `AppState` 而不是 `SessionSnapshot`

- 会话会随工程加载、回放、后台索引频繁替换；工作模式应跨工程保持；
- 未来在线模式可能影响采集数据源，但仍是应用级开关，不是工程内容；
- 不持久化，因此不需要进入 `ProjectConfig`。

### 8.2 为什么暂不提供 `SetWorkMode`

- `Online` 没有数据路径，任何切换都会造成“界面在线、实际离线”的假状态；
- 等传输层就绪后再引入 `Command::SetWorkMode`，并同时加入连接状态机与模式校验；
- 当前 UI 中唯一可点的「离线分析」是幂等 no-op。

### 8.3 在线接入时的扩展点（不在本次实现）

- ZLG USB CANFD 200U 的首期平台范围、连接生命周期、实时帧摄取和 macOS 不可用策略见 [ZLG 硬件接入设计](zlgcan-usbcanfd-200u-integration-design.md)；
- Ribbon `连接 / 测量` 组：`在线采集` 解除禁用，增加 `连接设备 / 断开`，显示连接状态（未连接/连接中/已连接/错误）；
- 通道配置：实现「硬件映射」，把逻辑通道绑定到物理通道/总线；
- 数据管线：在线采集写入与离线回放相同的 `chartdata` / 报文缓存接口，图表/报文表无需分叉；
- 状态栏：显示 `在线 · <设备名>` 与设备状态；
- 模式仍不写入工程；是否记住“上次模式”留到在线可用后单独决策。

### 8.4 与 `采集` Tab 的边界

`采集` Tab 保持 legacy「功能开发中」占位，不承载工作模式选择、设备连接或硬件映射。硬件相关配置统一收敛到通道配置，与当前规划一致。

---

## 9. 参考

- [n45-ui-design-system.md](n45-ui-design-system.md)：token、Ribbon Tab/分组规范、状态栏 24px、禁止裸 hex/文本符号；
- [n4-panels-detailed-design.md](n4-panels-detailed-design.md)：通道配置、回放与工程边界；
- `frontend/src/components/ribbon/Ribbon.tsx`：legacy `在线` 按钮与 `连接/测量` 组位置；
- `crates/canscope-desktop/src/ui/ribbon.rs`：当前 Tab/按钮实现；
- `crates/canscope-desktop/src/ui/statusbar.rs`：状态栏布局；
- `crates/canscope-desktop/src/ui/resource/channel_config.rs`：硬件映射占位。
