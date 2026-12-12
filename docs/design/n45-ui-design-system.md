# N4.5 UI 设计系统与视觉打磨详细设计

> 版本：1.0
> 日期：2026-12-04
> 状态：**已完成（2026-12-12）** —— N4.5 实现与验收记录见本文
> 上位文档：[egui-implementation-plan.md](egui-implementation-plan.md) §4/§12、[design.md](design.md)（legacy 设计系统）、[typography.md](typography.md)
> 前置：N4 完成（功能与手工验收）
> 范围：设计 token、组件库、Lucide 图标、按页面的 legacy 视觉对齐、视觉回归与三平台验收
> 定位：**视觉与交互一致性打磨**，不改应用结构与功能；N5 发布必须在 N4.5 通过后执行

---

## 0. 使用说明与已确认决策

- **实施进度（2026-12-07）**：N4.5 已从设计阶段进入实施。P3 图表已完成多信号分轨滚动槽、lane 命中区、滚轮/拖动、跟随最新保留视口跨度，以及 X 轴时间游标/时间差测量菜单和游标拖动光标反馈；相关 desktop 自动化测试通过。此记录表示这些功能与交互已实现，不代表 P3 全部视觉验收通过。
- **主题决策更新（2026-12-07）**：D-U-2 支持深色、浅色、跟随系统三种全局模式；默认跟随系统主题，用户显式选择的主题偏好会持久化，跟随系统模式响应运行中的系统主题变化。设置、调色板和系统主题响应已实现并通过自动化测试；页面截图、对比度及跨平台视觉验收已在 N4.5 最终验收中完成。
- **工作模式设计（2026-12-08）**：应用级离线/在线模式的状态模型、Ribbon 与状态栏 UI 及验收要求见 [work-mode-detailed-design.md](work-mode-detailed-design.md)。
- **完成记录（2026-12-12）**：N4.5 的 P1–P8 页面验收、U0–U9 工作包、逐页面 legacy 对照与截图记录，以及 macOS/Windows/Linux 的 100/150/200% DPI 视觉回归均已完成；N4.5 阶段通过。
- **视觉方向：与 legacy 保持一致**——复用 `design.md` 的 token、组件规范与各页面 CSS 的实际观感；本次不做新品牌改版。
- **图标：Lucide**，使用 `egui-lucide 0.2.0`（依赖 `egui ^0.37`，与当前版本匹配），配合 `egui_extras 0.37` 的 `svg` 特性加载。
- **Ribbon 采用 legacy 的 Tab 结构（2026-12-04 决策）**：顶部 Tab 行（文件/项目/分析/标定/诊断/仿真/采集/视图/工具/帮助）+ 每个 Tab 的分组内容区；「文件」打开 Backstage 覆盖层。此项**取代 N2/N4 的扁平分组 Ribbon**；仅内部浮动面板、单图表面板等其余结构决策不变。
- **以页面为工作单元**：先启动页，再进入工程后的主工作区（含 Ribbon Tab/Backstage），再逐个面板/对话框；每页完成视觉验收后再进入下一页。
- **约束**：
  - 全部颜色来自 token，禁止手写 hex（白/黑除外）；
  - 禁止 emoji/文本符号充当图标（`×`、`—`、`●`、`▾` 等全部替换为 Lucide）；
  - 禁止伪粗体/伪斜体；中文不使用等宽字体；
  - 无阴影（legacy 规则），以 1px 边框与背景层级表达层次；
  - 过渡约 150ms（egui 用动画近似或瞬时变色），禁止 scale/translate 抖动。

---

## 1. 视觉来源与口径

| 来源 | 用途 | 注意 |
|---|---|---|
| [design.md](design.md) | token、按钮/面板/表格/输入/滚动条/焦点/图标规范、交互规则 | 其 §2 字体写的是 Fira Sans/Fira Code，**已过时**；以 `frontend/src/index.css` 与 [typography.md](typography.md) 的 IBM Plex Sans / JetBrains Mono 为准 |
| `frontend/src/index.css` | 实际颜色/字体 token、根字号 14px、行高 1.5 | 颜色 token 与 native `theme.rs` 已基本一致 |
| `frontend/src/App.css` | WelcomeScreen、FrameTable、全局面板/表格样式 | 页面级尺寸/间距来源 |
| `frontend/src/components/ribbon/Ribbon.css` | Ribbon Tab/分组/按钮尺寸 | native 保留分组结构，视觉对齐 |
| `frontend/src/components/PlaybackPanel.css` | 回放面板、文件列表、时间轴 | |
| `frontend/src/components/ResourceManager.css` | 资源/网络树 | |
| 各对话框 CSS | NewProject、ChannelConfig、DatabaseManager、Settings、PanelSettings、ContextMenu、Notifications | |
| [frame-monitor-audit.md](frame-monitor-audit.md) | 报文表交互与视觉细节 | |
| [ui-refactoring-spec.md](ui-refactoring-spec.md) | Ribbon/面板布局目标 | 停靠部分不迁移 |

> 像素级目标：**风格一致、尺寸/密度接近**，不要求逐像素复制 DOM 布局；允许 egui 字体度量与控件内部结构带来的少量差异（见 §8）。

---

## 2. 设计 Token（映射到 egui）

### 2.1 颜色（与 `theme.rs` 对齐）

| Token | 值 | 用途 |
|---|---|---|
| `BG_PRIMARY` | `#181A1B` | 页面/表格背景、输入框背景 |
| `BG_SECONDARY` | `#202324` | Ribbon/侧栏/状态栏/面板背景 |
| `BG_TERTIARY` | `#282C2D` | 按钮默认态、hover 行 |
| `BORDER` | `#393E3F` | 面板/表格/输入框边框 |
| `TEXT_PRIMARY` | `#E2E5E3` | 标题/正文 |
| `TEXT_SECONDARY` | `#A1A8A5` | 辅助文字 |
| `TEXT_MUTED` | `#7F8885` | 低优先级 |
| `ACCENT` | `#C68A4A` | 主操作、选中、焦点环 |
| `ACCENT_HOVER` | `#D49A5B` | 强调色悬停 |
| `ACCENT_FOREGROUND` | `#181A1B` | 强调色上的前景 |
| `SUCCESS/WARNING/ERROR` | `#64A77B / #D4A04C / #D7746E` | 状态 |

- `theme.rs` 增加缺失 token（`ACCENT_FOREGROUND`、hover 背景、选中行背景、Focus 环色）。
- 禁止在 UI 文件出现 `Color32::from_rgb(...)` 直接值；统一引用 token 或组件封装。

### 2.2 字体与字号

遵循 [typography.md](typography.md) 与 `index.css`：IBM Plex Sans（UI）、JetBrains Mono（数据）、Noto Sans SC（CJK）；根字号 14、行高 1.5。**不使用 design.md 的 Fira 字体。**

| 角色 | 字号/字重 | 用途 |
|---|---|---|
| H1 页面标题 | 32px / 600（Welcome 实际 `clamp(30,3vw,32)`，letter-spacing -0.04em） | 启动页 |
| 面板标题 | 14px / 600 | 标题栏、区块标题 |
| Body | 13~14px / 400~500 | 正文、控件 |
| Small | 12~13px / 400 | 表格内容、状态栏、辅助 |
| Mono 数据 | 10~11px / 400 | 时间/ID/Hex/数值/轴刻度 |
| 微标签 | 10~11px / 500~600 | 徽标、单位 |

- 在 `theme.rs` 定义具名 `FontId` 常量或扩展 `TextStyle`（如 `TextStyle::Name("mono_small")`），**清除现有 15 处硬编码 `FontId::proportional/monospace(size)`**。
- 中文字体只走 Sans 回退；数据列若含中文使用 Sans。

### 2.3 间距、圆角、边框、高度

| 项 | 值 |
|---|---|
| 基准间距 | 4px 体系（2/4/6/8/10/12/16） |
| 控件内边距 | 输入框 3×6px；按钮 4×10px（Toolbar 紧凑） |
| 圆角 | Toolbar 按钮 4px；Welcome 按钮 6~8px；输入框 3px；对话框 6px |
| 边框 | 1px `BORDER`（面板/表格/输入）；表头底部 2px |
| 阴影 | 无 |
| Toolbar 高 | 40px；FilterBar 30px；StatusBar min 24px；Ribbon Tab 34px + 分组区 ≥86px（legacy） |
| 表格行 | 28px，cell padding 4×12，表头 6×12 |
| 滚动条 | 8px，thumb `BORDER`，圆角 4 |
| Resizer | 4px，hover `ACCENT` |
| 焦点环 | 2px `ACCENT`（外扩 2px 底色） |
| 过渡 | 颜色 150ms（用 `ctx.animate_bool` 近似或瞬时） |

### 2.4 「清理硬编码」的规则（如何保证不丢 legacy 细节）

- **清理 = 等价替换**：把 `Color32::from_rgb(..)`、`FontId::proportional(11.0)`、`Stroke::new(1.0, ..)` 等字面量替换为**同值**的具名 token 或组件参数，数值不变。
- **粒度不降级**：legacy 用到的每个字号（10/11/12/13/14/16/22/30/32）与颜色都有对应 token；页面特有值（如 Welcome H1 32/600、图表轴 Mono 10、表格行 28）进入 `theme` 或页面模块的具名常量，而不是删除或统一成通用值。
- **差异用组件变体表达**：Welcome 按钮（46px 高、6px 圆角）与 Toolbar 按钮（30px、4px）不是同一个 token 强拉一致，而是 `Button::welcome_primary()` / `Button::toolbar()` 两个变体共享颜色 token。
- **允许有注释的例外**：图表像素映射、动态尺寸、外部资源尺寸等非样式数值可保留局部常量，但不得作为颜色/字号来源；白名单需在代码注释说明。
- **防回归**：
  1. 脚本检查 UI 目录出现 `Color32::from_rgb`、`FontId::proportional/monospace(<数字>)`、emoji 即失败（例外白名单）；
  2. 组件 gallery 快照 + 每页 legacy 并排截图；
  3. P0 只改“引用方式”，不改行为；每页迁移后跑 `egui_kittest` 快照与人工对比。
- 因此 P0 清理**不会**把页面“统一成默认 egui 风”：数值与页面差异仍保留，只是从魔法数字变为可审查的 token/组件 API。

### 2.5 字体族保证（清理后仍必须是预期字体）

egui 的字体选择由 `FontId` 的 `FontFamily` 决定；“清理”只改变引用方式，**不改变 family 映射**：

1. **注册与重定向**（`fonts.rs`）：启动时注册
   - Proportional：`IBM Plex Sans 400/500/600/700`（按字重分别注册为 `FontFamily::Name`），CJK 追加 `Noto Sans SC 400/500`；
   - Monospace：`JetBrains Mono 400/500`，CJK 追加 `Noto Sans SC`；
   - 同时把 `FontFamily::Proportional` / `Monospace` 的首位分别指向 IBM Plex / JetBrains。
2. **token 化引用**：`theme.rs` 只暴露角色级字体 token（如 `UI_400/500/600/700`、`MONO_400/500`），页面与组件不得直接写 `FontFamily::Name(...)` 或 `FontId::proportional(..)`；`TextStyle` 统一映射到这些族。
3. **默认族仍安全**：只要 `fonts.rs` 的重定向存在，`FontId::proportional/monospace` 也会落到 IBM Plex / JetBrains；但页面代码仍要求用 token，便于后续替换。
4. **启动/测试校验**：
   - 单测断言 `families[Proportional][0]` 是 IBM Plex 400、`Monospace[0]` 是 JetBrains Mono 400、`font_data` 含 Noto SC；
   - 用 `ctx.fonts_mut(|f| f.has_glyphs(&FontFamily::Name("IBM Plex Sans 500"), "CanScope"))` 与 Noto SC 的常用中文样本（如“信号曲线”）验证可渲染；
   - `egui_kittest` 快照在测试中加载真实字体验证字形（缺失字体时测试失败）。
5. **缺失字体策略**：开发期缺失时 `fonts.rs` 记录警告并回退 egui 默认字体（仅开发）；**发布构建必须让缺失字体成为构建/启动错误**（与 N5 §4.4 的嵌入/资源校验一致），不允许静默使用 Ubuntu/Hack。
6. **字重**：中文不回调到 Mono；数据列若含中文使用 Sans；标题/正文按 400/500/600/700 映射，不使用伪粗体。

> 结论：清理后字体族由 `fonts.rs` 的注册/重定向 + 角色 token + 启动/快照校验共同保证；P0 的脚本检查（禁止页面直接写 `FontFamily::Name`/`FontId::proportional`）进一步防止绕过 token。

---

## 3. 组件库（`ui/components.rs`）

先建立统一封装，页面只使用组件，不直接拼 stock widget。

| 组件 | 变体/状态 | 实现要点 |
|---|---|---|
| `Button` | Muted / Default / Accent / Icon / Toggle / Danger；hover/active/disabled/focus | 无边框（Welcome Secondary 例外）、4/6px 圆角、150ms 背景过渡、焦点环 2px accent |
| `IconButton` | 16/20px，带 tooltip/aria | Lucide 图标 + `on_hover_text` |
| `TextInput` / `SearchInput` | 默认/聚焦/错误；带图标 | bg primary、1px border、3px 圆角、3×6 padding、12px 字体 |
| `ComboBox` / `Menu` | 默认/打开 | 与 legacy 下拉一致；自定义 popup 背景/边框/行 hover |
| `Checkbox` / `Radio` / `Switch` | 默认/选中/禁用 | 强调色选中态；焦点环 |
| `Tabs` / `Segmented` | 选中/未选中 | 4px 上圆角、2px accent 底边（用于设置/资源面板分类） |
| `Toolbar` / `FilterBar` / `StatusBar` | — | 背景/边框/高度按 §2.3 |
| `RibbonTabs` | 文件/项目/分析/…；默认/激活/hover/文件态 | 34px Tab 行；激活态 `bg-tertiary` + 2px `ACCENT` 底边；「文件」打开 Backstage |
| `RibbonGroup` / `RibbonButton` | 分组标题 + 16px 图标按钮（可 active/disabled，带 tooltip） | 内容区 ≥86px；分组间分隔；横向溢出时可滚动（fade mask 可选） |
| `Backstage` | 文件菜单覆盖层：返回栏/左侧导航/内容区 | 48px 顶栏、200px 左导航、32×48 内容内边距；新建模板卡片、打开/最近、保存/另存、关闭工程 |
| `PanelTitleBar` | 普通/激活/关闭/最小化/最大化/还原 | 与 legacy 面板标题一致；Lucide 图标；按钮命中区 22×22px，最大化/还原图形按 14px 光学校正 |
| `TableHeader` / `TableRow` / `TableCell` | hover/selected/alternate/expanded | 表头 2px 底边；行 28px；hover bg-tertiary；选中 accent 8% tint |
| `Badge` | CAN/FD/BRS/RX/TX/Error/Success | 10px Mono/Sans、圆角 3、状态色前景/浅背景 |
| `Dialog` | 模态/非模态 | 遮罩、标题栏、底部按钮区、内容独立滚动、Esc/遮罩关闭 |
| `ContextMenu` | 菜单项/分隔/禁用 | 与 legacy ContextMenu 一致 |
| `Tooltip` | — | 深色背景、1px 边框、12px 文字 |
| `Toast` / `Notification` | info/success/warning/error | 右下/顶部，自动消失 |
| `EmptyState` / `Loading` | — | 图标 + 说明；索引进度 |
| `Resizer` | 水平/垂直 | 4px，hover accent |
| `ScrollArea` | 细滚动条 | 自定义 8px 滚动条样式 |

- 所有组件接受 `&mut egui::Ui` 或实现 `egui::Widget`；颜色/字号引用 token；不接收裸 hex。
- 组件级单测/快照（`egui_kittest`）覆盖主要状态。

---

## 4. 图标体系（Lucide）

### 4.1 接入

```toml
egui_extras = { version = "0.37", features = ["svg"] }   # 安装 SVG loaders
egui-lucide = "0.2.0"                                    # 依赖 egui ^0.37
```

- `App::new` 调用 `egui_extras::install_image_loaders(&cc.egui_ctx)`；
- 封装 `ui/components::icon(name, size, color)`，统一 `Lucide::…` 映射、尺寸 16/20、继承文字色；
- 图标纹理有缓存；限制不同尺寸/颜色组合数量，避免纹理膨胀；
- 许可：Lucide ISC（Feather 派生 MIT）；在 `THIRD_PARTY_NOTICES` 声明。

### 4.2 图标映射（首批）

| 场景 | Lucide |
|---|---|
| 导入 DBC / 添加文件 | `FilePlus`、`FolderOpen` |
| 数据库 / 通道绑定 | `Database`、`Link` |
| 帮助 | `CircleHelp` |
| 关闭 / 最小化 | `X`、`Minus` |
| 播放/暂停/停止/步进 | `Play`、`Pause`、`Square`、`SkipBack`、`SkipForward` |
| 倍速/循环 | `Gauge`、`Repeat` |
| 搜索/过滤 | `Search`、`Filter` |
| 设置 | `Settings` |
| 列设置/表格 | `Columns3`、`Table` |
| 清空/删除 | `Trash2` |
| 时间/时钟 | `Clock` |
| 展开/折叠 | `ChevronRight`、`ChevronDown` |
| 显隐 | `Eye`、`EyeOff` |
| 添加曲线 | `ChartLine`、`Plus` |
| 资源/信号 | `FolderTree`、`Activity` |
| Ribbon：在线/启动/停止 | `Radio`、`Play`、`Square` |
| Ribbon：报文发送/监控/曲线 | `Send`、`Monitor`、`ChartLine` |
| Ribbon：记录器/开始/停止记录/数据回放 | `Circle`、`CircleDot`、`Square`、`FilePlay` |
| Ribbon：通道/数据库/资源管理 | `Network`、`Database`、`FolderOpen` |
| 错误/警告/成功 | `CircleAlert`、`TriangleAlert`、`CircleCheck` |

- 替换现有文本符号：`×`→`X`、`—`→`Minus`、`●/○`→`Circle`/`CircleDot`、`▾/▸`→`ChevronDown/Right`；
- 不得使用 emoji；缺失图标用语义近似的 Lucide。

---

## 5. 按页面实施计划

> 顺序：先基础设施（token/组件/图标），再启动页 → 工程主工作区 → 各面板/对话框。每页完成即做视觉验收，再进入下一页。

### P0 基础层（页面之前）

- 扩展 `theme.rs` token、字号体系；**清理硬编码颜色/字号 = 等价替换为命名 token/组件参数，不改变任何数值**（页面特有值以具名 token 保留，详见 §2.4）；
- 建立 `ui/components.rs` 与 `icon()`；
- 接入 `egui_extras` svg + `egui-lucide`；
- 验收：组件 gallery 页面（临时示例）可查看全部变体；无裸 hex/emoji/硬编码 FontId（脚本检查）；字体族单测通过（Proportional=IBM Plex、Monospace=JetBrains、CJK 样本可渲染）。

### P1 启动页（Welcome）

- 参考：`WelcomeScreen.tsx`、`App.css` `.welcome-*`。
- 结构：顶部品牌栏（25px 图标 + 产品名 15/650，右上设置）；两栏 launchpad（左：产品标签 12、H1 32/600、说明 14、错误条、主/次按钮组 46px 高、6px 圆角；右：最近工程标题/计数/列表/空状态）。
- 任务：布局（左右 ~0.9/1.1，max 1040，padding 48）；按钮 Accent/Secondary（图标+文字）；最近项（文件图标、名称、时间、路径、hover 箭头）；错误提示条；设置入口；平台快捷键提示；「启动时恢复上次工程」勾选。
- 验收：与 legacy 截图并排一致；按钮 hover/focus；空/有最近工程两种状态；中文/英文；100/150% 缩放。

### P2 主工作区（新建/打开工程后）

- 参考：`ribbon/Ribbon.tsx`、`ribbon/Ribbon.css`、`ribbon/Backstage.tsx`、`StatusBar.css`、`App.css` 面板/树样式。
- **Ribbon（按 legacy Tab 结构重建）**：
  - Tab 行 34px：`文件 / 项目 / 分析 / 标定 / 诊断 / 仿真 / 采集 / 视图 / 工具 / 帮助`；未打开工程时只显示「文件」，打开后全部显示；默认激活「分析」。
  - Tab 视觉：无边框、4px 上圆角；hover `bg-tertiary`；激活 `bg-tertiary` + 2px `ACCENT` 底边；「文件」特殊态打开 Backstage。
  - 内容区 ≥86px，按 Tab 显示分组：
    - **项目**：资源管理打开工作区左侧全高资源面板；通道配置、数据库管理分别打开独立对话框；
    - **分析**：连接/测量（在线/启动/停止，禁用态按回放状态）、报文（报文发送占位/报文监控/曲线）、记录与回放（记录器/开始记录/停止记录占位/数据回放）；
    - **标定/诊断/仿真/采集/视图/工具/帮助**：与 legacy 一致，全部显示「功能开发中」占位；**「工具」保持占位，不接设置**（2026-12-04 决策；设置入口仍在启动页/状态栏）。
  - 分组标题 11/600 + 16px Lucide 图标按钮；分组间 1px 分隔；横向溢出滚动（fade mask 可选）；按钮 active/disabled/tooltip。
- **Backstage（文件 Tab）**：全窗口覆盖层；48px 顶栏（← 返回、CanScope 标题）、200px 左导航（新建/打开/保存/另存为/关闭工程，关闭为危险色）、内容区 32×48 内边距；新建模板卡片（CAN 分析 / DBC 信号分析 / 空白工作区，图标+标题+描述）；打开（浏览文件 + 最近工程列表/右键移除/清空）；保存/另存为；关闭工程确认。
- 其余：曲线面板内信号栏（240~400、行 44px；仅曲线面板打开时显示）、中央浮动面板工作区、底部状态栏 24px；浮动面板可部分移出工作区，但标题栏始终保留至少 100×20px 可见区域供拖回，面板绘制裁剪在工作区内；关闭面板只隐藏并保留状态和布局，再次打开恢复；最小化面板在状态栏上方使用独立 28px 底栏显示项目风格的图标/标题恢复按钮，按钮垂直居中，底栏出现时工作区让出相应高度，多个按钮可横向滚动，且具备悬停与键盘焦点反馈；关闭/切换工程时清理工程级状态；面板标题栏（Lucide 图标、标题、最小化、最大化/还原、关闭）；浮动面板四边和四角悬停时分别显示横向、纵向和对角缩放光标；空工作区提示。信号栏按 legacy 放在曲线面板内容区，而非工作区常驻侧栏。**全局状态栏按 legacy 提供设置、动态回放状态、缓存占用/上限及缓存/系统内存告警，并提供日志与通知入口；系统内存采样不可用时显示“状态未知”，不得误报为内存不足；通知中心以状态栏为锚点弹出，不使用可拖动/缩放的默认窗口；日志查看器为工作区底部停靠面板（默认 280px、最小 150px、最大视口高度 65%，可拖动顶部边缘调整），包含搜索、等级筛选、跟随最新、详情、清空确认和 CSV 导出；图表当前时间和数据点数属于曲线面板上下文，不放入全局状态栏。**状态栏高度由 28 调整为 24。
- Tab/Backstage 状态由 desktop 的 `RibbonState` 持有（`active_tab`、`backstage_open`）；是否需要跨会话持久化按 legacy 保持不持久化。
- 验收：未打开工程仅「文件」；打开工程显示全部 Tab 且默认「分析」；Tab 切换/禁用态/tooltip；Backstage 新建/打开/保存/关闭/最近工程；与 legacy 截图并排一致；100/150/200% DPI。

### P3 图表面板

- 参考：`SignalChart.css`、N3 现状。
- 任务：工具栏（视图模式/时间格式菜单按钮在关闭时显示下箭头、打开时显示上箭头；时间格式支持相对秒、相对天和来源绝对时间；尺子菜单提供时间游标、时间差测量和关闭模式）；信号列表行（颜色点、名称、CAN/ID、眼睛、当前值、min/max，行高 44）；分轨 Y 轴标签避免在相邻 lane 边界重叠；X 轴刻度按时间范围和可用宽度自适应，标签避让相邻文字及左右边界，垂直网格与刻度对齐；上下文前缀、刻度标签和网格共享同一组自适应 tick 与间隔，并为上下文预留标签空间；单位标识按刻度间隔显示 `[ms]`、`[s]`、`[min:s]`、`[h:min]` 或 `[d]`；上下文变化处显示完整边界标签并避让普通刻度；相对/绝对刻度按间隔保持适当精度；绘图区和 X 轴刻度区均支持左键拖拽平移，轴区使用抓取光标反馈；绝对时间按时间戳所在播放文件、来源起始时间、时间戳原点和裁剪偏移映射，缺少有效来源时间时显示相对时间；轴标签 Mono 10/11；网格/图例/游标/测量标签颜色与位置；空数据/等待数据。
- X 轴测量默认关闭。时间游标模式点击放置或移动一个固定游标，并在绘图区和信号栏显示该时刻的读数；时间差模式依次放置 A/B 两个游标并显示 Δt，已有两个游标时点击/拖动移动最近的游标。切换模式会清除现有测量游标；指针进入游标 8 px 命中范围时显示 Grab，拖动中显示 Grabbing；关闭模式不拦截普通图表交互；右键清除测量。
- 点击“跟随最新”保留当前 X 视口跨度（手动视图使用 `hi - lo`），并将窗口重新锚定到最新播放时间；双击绘图区重置视图仍恢复默认 60 秒跨度。
- 分轨 lane 最小高度为 80 egui points；分轨模式始终在右侧预留 12 egui points 的专用槽位（Y 轴与滚动轨道间距 4、轨道宽 8），不压缩可配置的 Y 轴宽度；仅内容超出可视高度时绘制 lane 滚动条。Y 轴缩放/拖动命中区仅覆盖数值刻度标签列；其右侧到面板边缘（纵向信号名、间隔和滚动槽位）为 lane 滚轮命中区，信号名点击仍选择主信号。滚动轨道使用 `BORDER`、滑块常态使用 `TEXT_SECONDARY`，悬停/拖动时使用 `ACCENT`；滚动区提示滚轮可滚动 lanes，滑块使用纵向拖动光标并提示可拖动。lane 滚轮仅在分轨内容溢出时生效，滑块可拖动。绘图区滚轮继续缩放 X 时间范围，Y 轴刻度标签区滚轮继续缩放对应 lane 的 Y 范围；不将这些区域的普通滚轮重映射为 lane 滚动。
- 相邻 lane 的上下边界网格线不重复绘制；保留 lane 间距，并在间距中心绘制一条比网格线更醒目但不过度抢眼的分隔线。
- 约束：不改 N3 交互语义；只调视觉/密度/组件。
- 验收：叠加/分轨两模式截图；深色对比度；中文信号名；轴/图例不重叠。

### P4 报文监控表

- 参考：`FrameTable.tsx` 及其 CSS、`frame-monitor-audit.md`。
- 任务：工具栏 40px（查找/暂停/时间格式/列/清空/自动跟随）；FilterBar 30px；表头 13/600、2px 底边、sticky；行 28px、hover bg-tertiary、选中 tint；Mono 数据列；类型徽标区分 CAN/CAN FD/Error，BRS 状态仅在 CAN FD 属性中单独显示；变化字节高亮（warning 闪烁 300~450ms）；信号子行（时间列按帧展开，使用当前通道绑定的 DBC 解码，展示物理值、单位、值表标签和信号注释；不额外显示信号值列）；数据列随已读取的匹配帧最大 payload 扩展，横向滚动可查看完整 CAN FD 数据；表头和虚拟行共享完整列宽，单元格不得压缩后续列或覆盖相邻列；属性面板；右键菜单；空/加载/错误状态。
- 验收：100k 行滚动视觉；列宽/显隐；选中/多选；右键菜单；高亮动画；底部 statusbar 全部文本统一 11pt，描述文字 Sans、指标数字 Mono，内容在 24pt 底栏内视觉垂直居中。

### P5 回放面板

- 参考：`PlaybackPanel.css`。
- 任务：文件列表（启用勾选、文件名、时长/帧数、单文件播放范围时间轴、映射按钮、删除）；控制栏按钮/倍速/循环；播放中高亮；空状态。底部 24px statusbar 仅显示当前列表文件数和选中数（如「12 个文件 · 已选 2 个」）；不显示全局进度条、当前时间或总时长摘要。
- 添加 ASC/CSV 单个文件或通过文件夹添加时，操作开始即锁定应用交互；若目录扫描及文件索引持续超过 225ms，在应用中央显示遮罩、“正在加载…”和不确定进度条，三者同时出现。目录流程从选定目录后开始扫描起计时，并持续到全部文件索引完成；短于阈值不显示遮罩，扫描或索引结束/失败后恢复交互。此反馈不覆盖工程打开等其他流程。
- 验收：播放/暂停/停止/区间拖拽视觉；单文件区间标签显示源报文实际时间；statusbar 文件数和选中数正确更新；不显示底部全局进度或时长摘要；数字 Mono；按钮 disabled 态。

### P6 资源 / DBC / 通道 / 信号选择

- 参考：`ResourceManager.css`、`ChannelConfigDialog.css`、`DatabaseManagerDialog.tsx`、`AddSignalDialog.css`。
- 任务：资源面板项目/网络树行（图标、层级、搜索高亮）；数据库管理对话框中的 DBC 资源表/属性；通道配置对话框中的通道双栏与绑定行；信号选择树（层级、搜索、多选、已选置灰）；左侧 DBC 栏默认 200px，可拖拽分隔线调整（最小 160px、最大 400px，右侧至少保留 240px）；按钮/对话框统一。
- 验收：树展开/搜索；信号搜索框中的图标、提示/输入文字及光标垂直居中；拖拽分隔线调整 DBC 栏宽且不挤压右侧信号树；对话框应用/取消；与 legacy 视觉一致。

### P7 对话框、菜单与反馈

- 参考：`NewProjectDialog.tsx` / `App.css`（`.npd-*`）、`PanelSettingsWindow.css`、`ContextMenu.css`、`Notifications.css`、`StatusBar.css`。
- 任务：新建工程使用应用内表单（工程名、父文件夹、是否创建同名子文件夹、目标路径预览和模板），浏览父文件夹时使用系统原生目录选择器；打开工程、另存为和 CSV 导出使用系统原生文件对话框；自身确认/错误对话框统一。设置页（分类导航、草稿、应用/取消/恢复默认；全局外观设置提供深色、浅色、跟随系统三种模式并持久化）；未保存确认、停止并打开确认、错误对话框；上下文菜单；Toast/通知；Tooltip；聚焦环；Esc/遮罩关闭。
- 验收：所有对话框视觉统一；键盘/Esc；长内容滚动；错误/成功状态；主题切换即时生效且重启后保留；跟随系统能响应系统主题变化。

### P8 视觉回归与三平台验收

- 建立 legacy vs native 并排截图集（每页主要状态）；
- `egui_kittest` 快照（Welcome、主工作区、表格、回放、设置、对话框）；
- 检查：无裸 hex、无 emoji/文本符号、无硬编码 FontId、图标尺寸 16/20；
- 三平台（macOS/Windows/Linux）100/150/200% 缩放截图；深色/浅色主题的页面截图与对比度检查（文本/背景、accent 前景）；跟随系统模式验证主题初始解析及运行中切换；
- 产出 N4.5 视觉验收记录，作为 N5 发布门禁输入。

---

## 6. 工作包与排期

| 工作包 | 内容 | 估计 | 依赖 |
|---|---|---|---|
| U0 | token/字号收口、组件库骨架、egui_extras svg + egui-lucide 接入、组件 gallery | 4~5 天 | N4 |
| U1 | 按钮/输入/下拉/菜单/对话框/表格/徽标/反馈 组件完整状态 + 快照 | 4~6 天 | U0 |
| U2 | 启动页视觉（P1）+ 验收 | 2~3 天 | U1 |
| U3 | 主工作区外壳（P2：Ribbon Tab + 分组内容 + Backstage、侧栏/状态栏/面板标题）+ 验收 | 5~6 天 | U1 |
| U4 | 图表面板视觉（P3）+ 验收 | 3~4 天 | U1 |
| U5 | 报文表视觉（P4）+ 验收 | 4~5 天 | U1 |
| U6 | 回放面板视觉（P5）+ 验收 | 3~4 天 | U1 |
| U7 | 资源/DBC/通道/信号选择视觉（P6）+ 验收 | 4~5 天 | U1 |
| U8 | 对话框/菜单/反馈视觉（P7）+ 验收 | 3~4 天 | U1 |
| U9 | 视觉回归/三平台截图/验收记录（P8） | 3~4 天 | U2–U8 |

合计约 **5~7 周**（单人；Ribbon Tab/Backstage 重建使 U3 增加约 2 天；可与 N5 的打包/签名基础设施并行，但 N5 发布门禁依赖 U9 通过）。

---

## 7. 验收标准

1. **Token 合规**：UI 代码无裸 hex（白/黑除外）、无 emoji/文本图标、无硬编码字号/颜色；
2. **视觉一致**：每页与 legacy 截图并排评审通过（颜色、字体、密度、圆角、边框、状态色一致或差异有记录）；
3. **组件状态**：按钮/输入/下拉/表格行/对话框的 hover/active/focus/disabled/selected/error 完整；
4. **图标**：全部来自 Lucide，尺寸 16/20，颜色继承；无缺失/错位；
5. **DPI**：100/150/200% 无错位、裁剪、模糊；三平台截图；
6. **可访问性基础**：键盘导航、焦点环、对比度（正文/背景、accent 前景）；
7. **回归**：N3/N4 功能与交互语义不变；`egui_kittest` 快照通过。

---

## 8. 风险与待定决策

| 编号 | 事项 | 建议/缓解 |
|---|---|---|
| R1 | egui 控件内部结构限制（勾选/下拉/菜单样式不完全可定制） | 用自绘组件封装，必要时复制 widget 绘制逻辑；保持 API 稳定 |
| R2 | 中英文字体度量差异导致尺寸/换行 | 以 IBM Plex/Noto 实际度量调间距；避免固定宽高放文本 |
| R3 | 图标 SVG 光栅化/纹理缓存开销 | 限制尺寸/颜色组合；只嵌入用到的图标；缓存 `TextureHandle` |
| R4 | 无 CSS 过渡/阴影 | 用 `animate_bool` 150ms 近似颜色过渡；无阴影改为边框层级 |
| R5 | Ribbon Tab/Backstage 与现有扁平分组差异 | 按 legacy 重建 Tab+Backstage（2026-12-04 决策）；保留既有命令分发，新增 `RibbonState` |
| R6 | 视觉回归截图跨平台不稳定 | 使用固定 DPI/字体/窗口尺寸；允许阈值差异并人工复核 |
| D-U-1 | Ribbon 结构 | **已定（2026-12-04）：必须改为 legacy Tab 结构**（文件 Backstage + 项目/分析/… Tab） |
| D-U-2 | 主题模式 | **已定（2026-12-07）：全局支持深色、浅色、跟随系统三种模式；默认跟随系统，显式设置持久化，跟随系统响应系统主题变化；高对比度列为后续** |
| D-U-3 | 视觉验收尺度 | **建议**「风格与密度一致」+ 差异记录，不追求逐像素 |
| D-U-4 | 图标版本/线宽 | 锁定 `egui-lucide 0.2.0`；16/20px，线宽 2.0（Lucide 默认） |
| D-U-5 | 「工具」等未实现 Tab | **已定（2026-12-04）：与 legacy 一致显示「功能开发中」占位；不接设置** |

---

## 附录 A：页面—legacy 参考对照

| 页面 | legacy 参考 |
|---|---|
| P1 启动页 | `frontend/src/components/WelcomeScreen.tsx`、`App.css` `.welcome-*` |
| P2 主工作区 | `frontend/src/components/ribbon/Ribbon.tsx`、`Ribbon.css`、`Backstage.tsx`、`StatusBar.css`、`App.css` 面板/树样式 |
| P3 图表 | `frontend/src/components/SignalChart.css`、`SignalChart.tsx` |
| P4 报文表 | `frontend/src/components/FrameTable.tsx` 及其 CSS、[frame-monitor-audit.md](frame-monitor-audit.md) |
| P5 回放 | `frontend/src/components/PlaybackPanel.css`、`PlaybackPanel.tsx` |
| P6 资源/DBC/通道 | `ResourceManager.css`、`ChannelConfigDialog.css`、`AddSignalDialog.css`、`DatabaseManagerDialog.tsx` |
| P7 对话框/反馈 | `PanelSettingsWindow.css`、`ContextMenu.css`、`Notifications.css`、`SettingsPage.tsx` |

## 附录 B：术语

- **Legacy 视觉**：当前 Tauri/WebView 前端已落地的设计系统与页面观感。
- **Token**：颜色/字号/间距/圆角等设计变量；native 中以 `theme.rs` 常量与 `Style` 承载。
- **组件库**：对 egui stock widget 的统一封装，保证全应用一致外观与状态。
