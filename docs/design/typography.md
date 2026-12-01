# CanScope 字体与排版规范

> 版本：1.0
> 日期：2026-12-01
> 状态：约束文档（legacy WebView 与 egui 原生共用基线）
> 适用范围：当前 Tauri/WebView 前端（legacy）与原生 egui 版本的目标实现
> 相关文档：[egui-implementation-plan.md](egui-implementation-plan.md)、[frame-monitor-audit.md](frame-monitor-audit.md)

---

## 0. 现状摘要（TL;DR）

| 项 | 当前实现 |
|---|---|
| UI / 标签字体 | **IBM Plex Sans**（400/500/600/700） |
| 数据 / 等宽字体 | **JetBrains Mono**（400/500/600/700） |
| 中文字体 | **依赖系统回退**（PingFang SC / Microsoft YaHei / 系统 CJK） |
| 加载方式 | `frontend/src/index.css` 通过 **Google Fonts `@import`** 在线加载 |
| 本地字体文件 | **无**（仓库中没有 `.woff/.ttf/.otf`） |
| 基础字号 / 行高 | `14px / 1.5`（`:root`） |
| 专用字体约束文档 | **此前没有**；本文件为第一版 |

定义位置：`frontend/src/index.css`（`--font-sans` / `--font-mono` 与 `:root`）；表格排版细则另见 `frame-monitor-audit.md`。

---

## 1. 字体族与用途

| 角色 | 字体 | 回退栈 | 许可 | 使用范围 |
|---|---|---|---|---|
| UI / 标签 / 正文 | **IBM Plex Sans** | `Segoe UI, system-ui, -apple-system, sans-serif` | OFL-1.1 | Ribbon、按钮、标签、信号名、对话框 |
| 数据 / 等宽 | **JetBrains Mono** | `Cascadia Code, Fira Code, Consolas, monospace` | OFL-1.1 | 时间、CAN ID、Hex、数值、状态栏、轴刻度 |
| 中文 | legacy：**系统回退**；native：**Noto Sans SC** | 系统 CJK（PingFang / YaHei / Noto CJK） | Noto Sans SC 为 OFL-1.1 | 所有中文文本 |

**注意**：IBM Plex Sans 与 JetBrains Mono **不含中文字形**，中文一直由系统回退字体渲染；legacy 下不同平台/系统会得到不同中文观感。

---

## 2. 字号、字重与行高

### 2.1 基础

- 根字号：`14px`；根行高：`1.5`。
- 字重使用：`400 / 500 / 600 / 700`（当前 CSS 中 500/600 最常用）。

### 2.2 角色化字号（以现有代码为基线）

| 角色 | 字号 | 字体 | 字重 | 备注 |
|---|---|---|---|---|
| 数据单元格（时间/ID/Hex/数值） | 10 ~ 11px | JetBrains Mono | 400/500 | 表格、状态栏、图表刻度 |
| 表头 / 徽标 | 10 ~ 11px | Mono 或 Sans | 500/600 | CAN FD / RX/TX 等 |
| UI 标签 / 次要文字 | 11 ~ 12px | IBM Plex Sans | 400/500 | 侧栏、工具提示、状态栏 |
| 正文 / 控件文字 | 13 ~ 14px | IBM Plex Sans | 500/600 | 按钮、输入框、菜单 |
| 区块标题 | 15 ~ 16px | IBM Plex Sans | 600 | 面板标题、对话框标题 |
| 大标题 / 展示 | 22px / 30px | IBM Plex Sans | 600/700 | 起始页等 |

### 2.3 数字与对齐

- 数值列必须使用**等宽字体**，并启用**表格数字（tabular numerals）**，避免刷新时抖动。
- 时间、CAN ID、DLC、Hex、数值、坐标读数统一用 `--font-mono`。
- 信号名、报文名、单位等文本用 `--font-sans`。

### 2.4 行高

- 正文：`1.5`。
- 高密度表格/列表：`1.2 ~ 1.3`（行高由容器固定，例如 28px / 24px）。

---

## 3. 中文排版规则

1. **不要使用伪粗体/伪斜体**：只使用字体提供的字重；
2. 混合中英文时依靠字体度量，不手工加空格；
3. 信号名、报文名可能包含任意中文（来自 DBC），**原生版本必须保证完整 CJK 覆盖**；
4. 等宽列（Hex/时间/数值）不预期出现中文；若必须显示中文（如信号名），使用 Sans 而非 Mono；
5. CJK 断行按平台排版规则，不强行拆断 CAN ID / 单位。

---

## 4. 加载与打包

### 4.1 Legacy（Tauri/WebView，当前）

```css
@import url('https://fonts.googleapis.com/css2?family=IBM+Plex+Sans:...&family=JetBrains+Mono:...');
```

已知限制：

- **离线环境**（车内/实验室常见）加载失败，回退到 Segoe UI/system-ui，观感变化；
- Linux 上系统 CJK 字体可能缺失或版本不一；
- Google Fonts 属于外部依赖，涉及可用性与隐私；
- 无本地字体文件，无法保证跨平台一致。

> Legacy 仅作回退基线，不再做字体体系改造；若仍需长期维护，可改为本地 `@font-face` 打包（未实施）。

### 4.2 Native（egui，目标）

必须**随安装包捆绑**：

| 字体 | 用途 | 文件/字重（建议） |
|---|---|---|
| IBM Plex Sans | 拉丁 UI 正文/标签 | Regular / Medium / SemiBold / Bold |
| JetBrains Mono | 等宽数据 | Regular / Medium |
| Noto Sans SC | 中文回退 | Regular / Medium |

规则：

- 在 `FontDefinitions` 中注册；`Proportional` 与 `Monospace` 两个族的回退列表都追加 CJK 字体；
- **不依赖系统字体作为唯一方案**（Linux 尤其不可靠）；
- **捆绑完整 Noto Sans SC，不做静态子集**：DBC/用户输入可能含任意中文，静态子集会缺字（见 egui 方案 D9）；包体约增加 10MB 量级；
- 禁用系统专有字体（PingFang、Microsoft YaHei）的再分发。

---

## 5. 许可

| 字体 | 许可 | 要求 |
|---|---|---|
| IBM Plex Sans | SIL OFL 1.1 | 随包附带 OFL 许可文本；不得单独售卖字体 |
| JetBrains Mono | SIL OFL 1.1 | 同上 |
| Noto Sans SC | SIL OFL 1.1 | 同上 |
| 系统字体（PingFang / YaHei 等） | 专有 | **不得打包/再分发**，仅可作为运行时系统回退 |

---

## 6. 平台注意事项

| 平台 | Legacy 中文来源 | Native 中文来源 |
|---|---|---|
| macOS | PingFang SC（系统） | Noto Sans SC（捆绑） |
| Windows | Microsoft YaHei（系统） | Noto Sans SC（捆绑） |
| Linux | 视发行版（可能缺失） | Noto Sans SC（捆绑） |

渲染差异（hinting、抗锯齿、字重映射）属正常现象；截图/验收时以各平台实际效果为准。

---

## 7. egui 映射（目标实现）

- `FontDefinitions`：
  - Proportional：`IBM Plex Sans` → `Noto Sans SC`；
  - Monospace：`JetBrains Mono` → `Noto Sans SC`（仅回退，正常数据列不应出现中文）。
- `TextStyle` 建议映射：

| egui TextStyle | 字号 | 用途 |
|---|---|---|
| `Small` | 11px | 数据单元格、状态栏、刻度 |
| `Body` | 13~14px | 正文、控件 |
| `Button` | 13px | 按钮 |
| `Heading` | 16px | 面板/对话框标题 |
| `Monospace` | 11px | 等宽数据 |

- 表格/图表刻度显式指定 Monospace，不使用比例字体；
- 支持用户缩放（`pixels_per_point`），字号随之缩放。

---

## 8. 约束清单（Do / Don't）

**必须**

- 新界面只用本文列出的三个字体族；新增字体需先更新本文并评审；
- 数据列使用等宽字体 + tabular numerals；
- 原生版本捆绑字体、离线可用；
- 中文覆盖以"任意 DBC 信号名"为验收样本。

**禁止**

- 在原生版本依赖 Google Fonts 或系统字体；
- 使用伪粗体/伪斜体；
- 在等宽列混用比例字体；
- 打包系统专有字体。

---

## 9. 待定

1. Legacy 是否在退役前改为本地字体打包（当前不做）；
2. Noto Sans SC 的最终字重/版本与 UI 字重映射；
3. 是否把字号收口为统一 design token（egui `TextStyle` + Web CSS 变量）；
4. 多语言扩展时的字体回退策略（本期仅中文/英文）。
