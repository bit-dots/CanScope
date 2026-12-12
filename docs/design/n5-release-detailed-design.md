# N5 平台集成与发布详细设计

> 版本：1.0
> 日期：2026-12-04
> 状态：**已完成（v0.1.0-preview.1 预览版范围，2026-12-12）** —— 本文同时保留原始设计目标与实际交付边界
> 上位文档：[egui-implementation-plan.md](egui-implementation-plan.md) §10/§12/§15、[native-desktop-architecture.md](native-desktop-architecture.md) §8.2、[requirements.md](requirements.md) §5.5
> 前置：N4 完成；**N5 发布必须在 N4.5（UI 设计系统与打磨）通过后执行**——打包/签名/更新基础设施可与 N4.5 并行，但发布门禁依赖 N4.5 的视觉与三平台快照验收
> 范围：打包与安装包、签名/公证、更新检查（安装器优先）、日志与诊断、平台收尾、CI 与三平台验收

---

## 0. 使用说明与已确认决策

- 本文是 **N5** 的实现级设计。开发者先读上位文档 §10（平台集成）与 §15 D7（更新机制）。
- **沿用既有决策，不重新选型**：
  1. 原设计打包工具：`cargo-packager`（macOS `.app`/`.dmg`、Windows `.msi`、Linux `.deb`）与 `cargo-generate-rpm`（Linux `.rpm`）；预览版仅交付安装包，便携版延后；
  2. 更新机制：原设计为**安装器优先**（D7）——内置「检查更新」下载并启动对应平台安装器；此能力未纳入 v0.1.0-preview.1，后续版本再实施；
  3. 字体：捆绑完整 IBM Plex Sans / JetBrains Mono / Noto Sans SC（D9），不做静态子集；
  4. 可执行：`canscope-desktop`；包标识 `com.canscope.CanScope`（与配置目录一致）。
- **已明确延后（不属于 N5 验收）**：
  - **命令行/拖放打开**：2026-12-04 决策，留待产品成型后；
  - **应用内日志文件写入**：预览版不实现；使用日志面板导出 CSV。
- **N5 完成记录（2026-12-12）**：N5 已按 v0.1.0-preview.1 预览版范围完成，发布目标为 Apple Silicon Mac、Windows x64/ARM64 和 Linux x86_64，交付 `.dmg`、`.msi`、`.deb`、`.rpm` 安装包。本次完成原生应用打包、CI 发布流程与平台验收；代码签名/公证、应用内自动更新和便携版不在本次预览版交付范围，发布限制见 [0.1.0-preview.1.md](../releases/0.1.0-preview.1.md)。
- **N5 不做**：实时硬件接入（SocketCAN/PCAN）、录制、BLF/TRC、增量功能开发；legacy Tauri 版本仍保留为回退基线。

---

## 1. 范围与目标

### 1.1 N5 目标

以下为 N5 原始设计目标；首个预览版的实际范围与延后项以本节开头的完成记录为准。

1. **可发布的安装包**：macOS（dmg，Developer ID 签名 + 公证）、Windows（msi，Authenticode 签名）、Linux x86_64（deb + rpm），以及 Windows/macOS 便携版；
2. **版本与元数据**：SemVer、应用图标、包标识、版权/许可声明、内置字体与 OFL 许可打包；
3. **更新检查**：签名清单 + 校验下载 + 启动平台安装器（不自我替换），带检查 UI 与设置项；
4. **日志与诊断**：可选的日志文件写入、滚动、panic 捕获、定位日志文件；
5. **平台收尾**：rfd 对话框的异步/Portal 行为、系统菜单（macOS 可选）、DPI/多显示器、配置目录与 legacy 共存；
6. **CI 与验收**：三平台构建矩阵、打包与签名流水线、三平台功能/性能验收。

### 1.2 N5 不做

- 拖放/命令行打开（产品成型后）；单实例/文件关联（按 D-N5-5 决定，可延后）；
- 自动后台静默更新、增量差分更新；
- 应用商店分发（Mac App Store / Microsoft Store / Flathub/Snap 暂不列入）；
- 新的图表/面板功能。

### 1.3 交付物

| 交付物 | 说明 |
|---|---|
| `canscope-<ver>-macos-<arch>.dmg` | 签名 + 公证 + staple |
| `canscope-<ver>-windows-x64.msi` | Authenticode 签名 |
| `canscope-<ver>-linux-x86_64.deb` / `.rpm` | 校验和 |
| 便携版 zip | macOS `.app` zip / Windows 便携目录 zip |
| `latest.json` + 签名 | 更新清单 |
| CI 三平台流水线 | 构建/测试/打包/签名/上传 |
| 发布说明与验收记录 | CHANGELOG、三平台清单 |

---

## 2. 平台矩阵与资产

### 2.1 平台矩阵

| 平台 | 最低版本 | 架构 | wgpu 后端 | 安装方式 |
|---|---|---|---|---|
| macOS | 13 Ventura | Apple Silicon（首选）、x86_64（可选） | Metal | dmg / .app zip |
| Windows | 10 (x64) | x86_64 | DX12（Vulkan 回退） | msi / 便携 zip |
| Linux | Ubuntu 22.04+（DEB）/ RPM 兼容发行版 | x86_64 | Vulkan（GL 回退） | deb / rpm |

- 三平台均需实机跑 §12 验收；Linux 至少验证 Vulkan 与 GL 两种后端（`WGPU_BACKEND`）。
- macOS 双架构：优先 arm64；x86_64 视签名/CI 成本决定（D-N5-6）。

### 2.2 包内资产

```
assets/                 # 与源码仓库一致，构建时嵌入/复制
  fonts/IBMPlexSans/... + OFL.txt
  fonts/JetBrainsMono/... + OFL.txt
  fonts/NotoSansSC/... + OFL.txt
  icons/macos/AppIcon.icns
  icons/windows-round/app.ico
  icons/icon.png                     # 已归档至仓库级 assets/icons/
```

- 字体通过 `include_bytes!`/构建脚本嵌入（当前 `fonts.rs` 读相对路径；**发布构建需改为嵌入或随包资源路径**，见 §4.4）。
- 图标：复用 `assets/icons/` 中的 `.icns`/`.ico`/PNG 尺寸集进行打包。
- 许可：安装包内附 `THIRD_PARTY_NOTICES`（egui/wgpu 等 MIT/Apache、字体 OFL）。

### 2.3 包体大小（现状估算）

- 字体 **22MB**（Noto Sans SC Regular+Medium 各约 10MB）+ release 二进制 **13MB** + 系统/框架依赖 → 预计安装包 **约 40~60MB**（dmg/deb/rpm 压缩后）。
- 这与需求 §5.5「安装包 < 30MB」冲突。**D9 已决定使用完整 CJK 字体，不做静态子集**；N5 需在 §15 D-N5-1 明确：接受更大包体，或评估运行时按需子集（后续）。

---

## 3. 版本与元数据

- 版本：SemVer `MAJOR.MINOR.PATCH`，与 workspace 统一；构建注入 `git describe` 作为 build metadata（`--version`/关于对话框显示）。
- 包标识：`com.canscope.CanScope`；产品名 `CanScope`；可执行名 `canscope-desktop`（安装后显示名 `CanScope`）。
- 元数据：描述、版权、主页、类别（Development/Engineering）、最低系统版本。
- `Cargo.toml` 增加 `package.metadata.packager`（cargo-packager）：标识、图标、长描述、许可证、分类、文件/资源映射。
- 关于对话框/启动页显示版本号（读取 `CARGO_PKG_VERSION` + build metadata）。

---

## 4. 打包与安装

### 4.1 cargo-packager 配置

- macOS：`.app` bundle + `.dmg`；`Info.plist`（标识、版本、最低系统、图标、类 `LSApplicationCategoryType`）。
- Windows：`.msi`；开始菜单/桌面快捷方式；卸载项；图标；可选升级 GUID。
- Linux：`.deb` / `.rpm`（依赖声明、桌面文件 `.desktop`、图标安装、菜单分类）。
- 便携版：macOS `CanScope.app` zip；Windows 便携目录 zip。

### 4.2 资源与路径

- 字体、图标、许可文件随包安装（macOS `Contents/Resources`、Windows 安装目录、Linux `/usr/share/canscope` + deb 资源）。
- 运行期资源定位：优先使用可执行文件同级/`Resources` 目录，其次回退到 `CARGO_MANIFEST_DIR`（仅开发）。**发布构建不得依赖源码路径。**
- 配置/缓存仍走 `directories`（`config_dir`/`cache_dir`），安装包不写入用户配置。

### 4.3 安装/卸载/升级

- 安装：dmg 拖入 Applications、msi 向导、deb/rpm 包管理器。
- 升级：由安装器覆盖安装；用户配置/最近工程/布局保留在 `config_dir`，不受升级影响。
- 卸载：macOS 拖入废纸篓；Windows 卸载项；deb 包管理器；不自动删除用户配置（文档说明清理路径）。
- legacy Tauri 版本与原生版共存：使用不同可执行名/包标识时避免冲突；共享 `.canscope` 工程格式，但配置目录不共享（原生 `com.canscope.CanScope`）。

### 4.4 字体/资源嵌入改造

当前 `fonts.rs` 以仓库相对路径加载。发布版需：
- 将字体通过构建脚本嵌入二进制（推荐，避免路径问题，包体与字体合计），或
- 打包为平台资源并在运行期按上述优先级定位。
- 构建脚本校验字体存在与 OFL 文件；缺失时构建失败（发布构建不允许静默回退）。

---

## 5. 签名与公证

| 平台 | 要求 | 工具/流程 |
|---|---|---|
| macOS | Developer ID Application 证书；Hardened Runtime；公证与 staple | `codesign --deep --options runtime`；`xcrun notarytool submit --wait`；`xcrun stapler staple` |
| Windows | Authenticode 代码签名证书（EV/OV） | `signtool sign /fd SHA256 /tr <timestamp> /td SHA256` |
| Linux | 无强制签名；提供 SHA256 校验和（可选 GPG 签名） | `sha256sum` + 发布说明 |

- 证书与 Apple ID/团队 ID 由 CI Secrets 注入；本地开发构建可未签名，但**发布构建必须签名**。
- macOS 公证需要网络与 Apple 服务；CI 使用专用密钥链与 `notarytool` 凭据（App Store Connect API Key 或 app-specific password）。
- Windows 若无证书，N5 发布可先为「未签名」并在文档标注 SmartScreen 提示（D-N5-6 决定是否必须）。
- 签名后再次验证：`codesign --verify --deep --strict`、`spctl -a -vv`、`signtool verify /pa`。

---

## 6. 更新机制（安装器优先）

### 6.1 原则

- **不在应用内替换自身文件**；下载并校验安装包后启动平台安装器，由用户完成安装。
- 清单与安装包都必须验证：清单 Ed25519 签名 + 安装包 SHA256（可选再验平台签名）。
- HTTPS only；拒绝降级版本；支持 stable / beta 通道（D-N5-2）。

### 6.2 更新清单 `latest.json`

```json
{
  "channel": "stable",
  "version": "0.5.0",
  "notes_url": "https://…/releases/0.5.0",
  "platforms": {
    "macos-aarch64": { "url": "https://…/CanScope-0.5.0-arm64.dmg", "sha256": "…", "size": 0 },
    "windows-x86_64": { "url": "https://…/CanScope-0.5.0-x64.msi", "sha256": "…", "size": 0 },
    "linux-x86_64-rpm": { "url": "https://…/CanScope-0.5.0-x86_64.rpm", "sha256": "…", "size": 0 }
  },
  "signature": "base64(ed25519(canonical_payload))"
}
```

- 公钥内置于应用（`update_public_key`），签名不符直接拒绝。
- 版本比较 SemVer；低于当前版本不提示（防降级）。

### 6.3 检查、下载与启动

1. 启动时（按设置，见 §7）或手动「检查更新」→ 拉取清单（超时/离线静默失败）；
2. 比较版本与通道 → 提示新版本、更新说明链接；
3. 用户确认 → 下载到 `cache_dir/updates/`，显示进度，支持取消；
4. 校验 SHA256 与文件大小 → 失败删除并报错；
5. 启动安装器：
   - macOS：`open <dmg>`（用户拖入 Applications）；
   - Windows：`ShellExecute`/`cmd /c start msiexec /i <msi>`；
   - Linux：deb/rpm 交给系统包管理器安装。
6. 提示用户完成安装后重启应用；**应用不退出**（避免安装器等待文件占用；Windows msi 覆盖安装时可由用户关闭）。
- 下载/校验逻辑放后台线程，UI 轮询状态（与 N4 文件对话框模式一致）。

### 6.4 发布清单生成

- 发布脚本/CI 步骤：生成 `latest.json`、计算 SHA256/size、用离线私钥签名（私钥仅存 CI Secret，不入库）。
- 发布渠道：GitHub Releases（推荐，D-N5-2）或自有静态服务器；两者只需 URL 可替换。

### 6.5 回滚与失败处理

- 更新失败/校验失败/启动安装器失败：保留当前版本，提示并记录日志；
- 不删除用户配置；安装失败可按旧版本继续使用；
- 清单不可用不影响应用启动。

---

## 7. 更新 UI 与设置

- 设置页「更新」节：当前版本、检查更新按钮、通道（stable/beta）、启动时检查（默认关，D-N5-3）、上次检查时间；
- 启动页/关于对话框显示版本与「检查更新」入口；
- 更新提示对话框：版本、说明链接、下载/稍后/跳过此版本（跳过记录在设置，按版本号）；
- 所有网络操作有超时与错误提示，不阻塞 UI。

---

## 8. 日志与诊断

- 日志等级过滤已在 N4 接入（`tracing` layer）；N5 增加**可选文件输出**（D-N5-4）：
  - 路径：`cache_dir/logs/canscope.log`（或 config 目录，取一）；按大小滚动（如 10MB × 5）或按日；
  - 默认关闭；设置页「写文件」开启后生效；路径可自定义（已有设置字段）；
  - 安装 `panic` hook，写入崩溃信息与 backtrace（若有）；
  - 「打开日志目录」按钮：macOS `open`、Windows `explorer`、Linux `xdg-open`。
- 隐私：日志不记录工程内容/报文数据；只记录路径、错误、版本、后端信息。
- 日志写入失败不影响运行，仅控制台提示。

---

## 9. 平台收尾

- **文件对话框**：继续使用 `rfd`；Linux 优先 XDG Desktop Portal（`rfd` 的 portal 特性/环境自动选择），避免阻塞 UI；默认目录取平台文档目录/上次目录。
- **系统菜单（macOS，可选）**：应用菜单（关于/退出）与最小 Edit 菜单（复制/粘贴支持 IME/文本）；若 egui 菜单集成成本高，可后置。
- **DPI/多显示器**：三平台实测缩放（100%/150%/200%）与跨屏拖动；图表与表格对齐。
- **单实例/文件关联**：按 D-N5-5 决定；默认延后（拖放/CLI 已延后，文件关联价值有限）。
- **后台节流/隐藏窗口**：确认最小化/隐藏时 `request_repaint` 行为与 CPU 占用（与 N3/N4 决策一致）。
- **Linux 后端**：验证 Vulkan；若不可用，验证 GL 回退；文档记录限制。

---

## 10. CI 与发布流水线

### 10.1 构建矩阵

| Job | Runner | 内容 |
|---|---|---|
| check | ubuntu | `cargo fmt --check`、`cargo clippy`、`cargo test`（headless） |
| macOS | macos-14 (arm64) | build release、打包 `.app/.dmg`、签名、公证、staple、校验 |
| Windows | windows-2022 | build release（MSVC）、`.msi`、Authenticode 签名、校验 |
| Linux | ubuntu-22.04 | build release、`.deb`/`.rpm`、SHA256 |

- 缓存 cargo 目标与 registry；发布构建固定 Rust 版本（与本地一致）。
- 产物上传 GitHub Release；`latest.json` 由发布 job 生成并签名。
- Secrets：Apple 证书/团队 ID/公证凭据、Windows 证书密码、更新私钥。

### 10.2 发布流程

1. 版本 bump + CHANGELOG；
2. 打 tag（如 `v0.5.0`）触发 release workflow；
3. 三平台构建 → 签名/公证 → 产物与校验和；
4. 生成并签名 `latest.json` → 上传 Release；
5. 抽检下载安装与更新检查（用测试清单/临时通道）。

---

## 11. 安装、卸载与迁移

- 用户配置/最近工程/布局与安装包解耦；升级不重置。
- legacy 用户迁移：项目文件 `.canscope` 兼容；设置接受重置（D5），文档说明。
- 卸载不删除用户配置，文档给出路径与清理方式。
- 便携版不使用安装器，配置仍写入用户目录（可选 `--portable` 使用本地目录，待定 D-N5-7）。

---

## 12. 性能与验收

### 12.1 性能

| 指标 | 目标 |
|---|---|
| 冷启动（不含文件加载） | < 1s |
| 活跃窗口单帧 | 沿用 N3：≤ 8ms p95（**真实窗口/WGPU 呈现测量，N5 补齐**） |
| 包体 | 按 D-N5-1 决定（完整字体预计 40~60MB） |
| 内存 | 沿用 N1/N4 预算与淘汰 |

- **已完成**：N5 验收包含真实窗口 + WGPU 提交/呈现的帧测量（N4 阶段仅完成 headless 测量）。

### 12.2 三平台功能验收

- 启动、主题、字体（中文）、IME、文本编辑/快捷键；
- 打开 ASC/CSV + DBC，报文表/回放/曲线/测量；
- 新建/打开/保存工程、最近工程、启动页、设置与缓存策略；
- 文件对话框（打开/保存/文件夹）、DPI/多显示器、窗口隐藏/恢复；
- 安装/卸载/升级（安装器）、便携版启动；
- 更新检查（测试清单）、签名/公证验证、失败路径（坏清单/坏哈希/无网络）；
- 连续操作 10 分钟无崩溃、无空白/错位。

### 12.3 发布门禁

- 三平台安装包均签名（或 Windows 未签名已批准）并通过安装验收；
- `cargo fmt`/`clippy`/`test` 绿；
- 更新清单签名与下载校验通过；
- 无 P1 缺陷；性能达标或记录偏差。

---

## 13. 测试计划

- **单元/集成**：更新清单解析/签名校验/版本比较/降级拒绝/哈希校验；日志滚动；资源定位；版本元数据。
- **打包烟雾测试**：每平台安装后启动、加载示例 ASC+DBC、播放、保存工程；卸载残留检查。
- **更新负向测试**：篡改清单/哈希、过期版本、无网络、下载中断、安装器缺失。
- **CI 验证**：矩阵构建、签名验证命令、产物 SHA256 与 `latest.json` 一致。
- **三平台手工验收**：§12.2 清单。

---

## 14. 工作包与排期

| 工作包 | 内容 | 验收 |
|---|---|---|
| N5a | 版本/元数据/图标/字体资源嵌入改造；cargo-packager 配置；macOS/Windows/Linux 本地打包 | 三平台可生成安装包并在本机启动 |
| N5b | 更新清单格式/签名工具；检查/下载/校验/启动安装器；更新 UI 与设置；负向测试 | 用测试清单完成一次「检查→下载→校验→启动安装器」流程 |
| N5c | 日志文件写入/滚动/panic hook/打开日志目录；rfd 异步/Portal 收尾；macOS 菜单（可选）；单实例/文件关联决策 | 日志与对话框在三平台正常；决策记录 |
| N5d | CI 矩阵、签名/公证、发布流程、三平台验收、真实窗口/WGPU 性能测量、发布文档 | §12.3 门禁全部通过 |

合计约 **3~5 周**（与上位计划一致；CI/签名配置可能额外 1 周，视证书与平台环境）。

---

## 15. 风险与待定决策

| 编号 | 事项 | 建议/缓解 |
|---|---|---|
| R1 | macOS 公证/签名环境与证书 | 尽早申请 Developer ID；CI 密钥链与 notarytool 预演 |
| R2 | Windows 未签名 SmartScreen | 优先购买证书；否则文档提示，不作为正式发布默认 |
| R3 | 包体超 30MB（完整字体） | D-N5-1 决定接受更大包体或后续运行时子集 |
| R4 | 更新被篡改/降级 | Ed25519 清单签名 + SHA256 + 版本单调；负向测试 |
| R5 | Linux wgpu 后端差异 | Vulkan 实机验证，GL 回退；文档记录 |
| R6 | cargo-packager 平台细节 | 先用本地脚本预演；必要时平台脚本补充（dmg 背景/签名顺序） |
| D-N5-1 | 包体 vs 完整 CJK 字体 | **建议**接受 40~60MB；若产品硬性要求 <30MB，再评估运行时按需子集（不改变 D9 的完整覆盖原则） |
| D-N5-2 | 更新托管 | v0.1.0-preview.1 未实现应用内更新；后续版本再确定托管与清单签名方案 |
| D-N5-3 | 启动时检查更新 | 自动更新未纳入 v0.1.0-preview.1；后续实现更新功能后再决定检查策略 |
| D-N5-4 | 日志文件输出 | v0.1.0-preview.1 未实现应用内文件写入；可从日志面板导出 CSV |
| D-N5-5 | 单实例/文件关联 | **建议**本期不做（拖放/CLI 已延后）；产品需要双击打开工程时再实现 |
| D-N5-6 | macOS x86_64 / Windows 签名 | v0.1.0-preview.1 未签名/未公证；平台签名及目标架构策略留待后续版本 |
| D-N5-7 | 便携版配置位置 | 便携版未纳入 v0.1.0-preview.1；若后续增加，再确定配置目录策略 |

---

## 附录 A：与上位文档对应

| 上位要求 | 本设计 |
|---|---|
| plan §10 文件对话框/配置/打包/更新/日志 | §4/§6/§8/§9 |
| plan §15 D7 安装器优先 | §6 |
| plan §12 N5 平台集成与发布 | §14 |
| native §8.2 N5 | §1/§12 |
| requirements §5.5 分发（<30MB/便携/自动更新） | §2.3/§4/§6（包体见 D-N5-1） |
| D9 完整 CJK 字体 | §2.2/§4.4 |
| 2026-12-04 决策（拖放/CLI 延后、日志暂不写文件） | §0/§8/§9 |

## 附录 B：术语

- **安装器优先更新**：应用只负责检查、下载、校验并启动平台安装器，不替换自身文件。
- **更新清单**：描述版本与各平台安装包 URL/SHA256 的 JSON，带 Ed25519 签名。
- **公证（notarization）**：Apple 对 macOS 应用的安全扫描流程，需签名后提交并 staple。
