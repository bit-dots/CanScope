# 预览版发布实操手册（开源 / 零付费）

> 版本：1.0
> 日期：2026-12-08
> 状态：**待执行** —— 按本文步骤即可产出可下载的技术预览版
> 上位文档：[n5-release-detailed-design.md](n5-release-detailed-design.md)、[egui-implementation-plan.md](egui-implementation-plan.md) §10
> 适用：`canscope-desktop`（egui/eframe 原生端），公开仓库 <https://github.com/bit-dots/CanScope>
> 目标：首版支持 **macOS Apple Silicon、Windows x64/ARM64 与 Linux x86_64**；安装包只由 GitHub Actions 构建，本机不生成安装包。macOS 仅 ad-hoc 签名、未公证，Windows 安装包未签名。

---

## 0. 方案口径

### 0.1 能做什么

- 通过 GitHub Actions 构建 macOS Apple Silicon、Windows x64/ARM64 与 Linux x86_64 安装包，并在人工验证后手动发布；
- macOS 使用 **ad-hoc 签名**（免费）保证 Apple Silicon 可运行；不公证；
- Windows 安装包不签名（SmartScreen 提示）；
- 不在本机生成安装包；CI artifacts 是唯一发布候选包来源；
- 暂不构建 Intel macOS 或 Linux ARM64 安装包；
- CI 与 Releases 使用 GitHub Actions/ Releases；
- 包体 40–60MB 可接受，采用**完整字体内嵌**，不做字体子集化。

### 0.2 明确不支持（预览期）

- macOS notarization / Gatekeeper 无提示启动；
- Windows SmartScreen 无提示启动；
- 应用内自动更新（预览期手动下载新版本）；
- 实时硬件/在线采集（当前仅离线回放）；
- 拖放/命令行打开、单实例/文件关联。

### 0.3 预览版定义

发布物为 GitHub **Pre-release**，版本号采用 SemVer 预发布段：`0.1.0-preview.1`、`0.1.0-preview.2`……  
Release 标题与说明必须写清平台、签名状态、仅离线回放和数据格式可能变化。

---

## 1. 发布前提条件（Gate）

> 以下带 **[阻断]** 的项未完成，不得发布任何打包产物；其余项按预览范围决定。

### 1.1 代码与构建

- **[阻断] 字体可随包运行**。当前 `fonts.rs` 使用 `env!("CARGO_MANIFEST_DIR")` 从源码树读取字体，打包后路径失效（中文会回退失败/豆腐块）。必须改为内嵌或资源目录解析（见 §3.1）。
- **[阻断] 版本号**：`crates/canscope-desktop/Cargo.toml` 改为 `0.1.0-preview.1`（或对应 preview 序号）。
- **[阻断] 打包元数据**：`[package.metadata.packager]` 配置产品名、标识、图标、许可资源（见 §3.2）。
- **[阻断] 应用图标**：已有 `assets/icons/macos/AppIcon.icns`、`assets/icons/windows-round/app.ico`、`assets/icons/icon.png`，确认被 packager 引用；启动后 Dock/任务栏图标正确。
- **[阻断] 许可证与仓库说明**：仓库根目录采用 `GPL-3.0-only`；发布前确认根目录 `LICENSE`、Cargo SPDX 元数据与 README 标注保持一致，并将 `README.md` / `README_zh.md` 从旧版 Tauri 说明更新为原生 `egui` 版本与「预览版安装」小节。
- **[阻断] 第三方声明**：`THIRD_PARTY_NOTICES.md` 覆盖 `aarch64-apple-darwin`、`x86_64-pc-windows-msvc`、`aarch64-pc-windows-msvc` 与 `x86_64-unknown-linux-gnu` 首发目标的 Rust 运行时依赖及许可文本/版权声明；并确保声明文件和三份字体 `OFL.txt` 原文随包分发。
- **[阻断] 测试与格式**：`cargo test -p canscope-desktop -p canscope-app-core --locked` 全绿，`cargo fmt --check` 与 `cargo clippy --workspace --all-targets --locked` 通过（`--locked` 确保 `Cargo.lock` 一致性，CI 中不要使用 `--offline`）。
- **[阻断] 发布说明**：`docs/releases/0.1.0-preview.1.md` 包含所有目标架构的安装步骤和限制；发布时附上与本次 CI artifacts 完全匹配的 `SHA256SUMS`。
- **[建议] 日志与诊断**：应用内日志文件写入尚未实现；预览版至少说明如何用日志面板「导出 CSV」。对外公开预览建议先补文件日志与 panic 捕获。
- **[建议] N4.5 视觉验收**：U9 的三平台/DPI/legacy 对照尚未完成；预览版需在说明中标注 UI 可能继续调整。

### 1.2 GitHub 仓库前提

- 仓库为 **Public**（免费 Actions/Releases，且符合开源定位）；
- 根目录存在 `LICENSE` 与更新后的 `README.md`（含「预览版安装」小节）；
- 已将 egui 实现合并到默认分支；预览 tag 从包含目标版本的提交创建（见 §5.2）；
- Actions 已启用；workflow 只需 `contents: read`，不会自动创建 Release；
- 本机只用于源码开发、测试与创建 tag，不执行安装包构建。

### 1.3 平台与产物范围

首版固定范围：

| 平台 | 架构 | 产物 | 状态 |
|---|---|---|---|
| macOS | aarch64（Apple Silicon） | `.dmg` | 首发目标 |
| Windows | x86_64 | NSIS `.exe` 安装包 | 首发目标 |
| Windows | ARM64 (`aarch64`) | NSIS `.exe` 安装包 | 首发目标 |
| Linux（Ubuntu 22.04+ / RPM 兼容发行版） | x86_64 | `.deb` / `.rpm` | 首发目标 |

首版不构建 Intel macOS 或 Linux ARM64。CI workflow 仅生成 artifacts，不会自动创建 GitHub Release。

### 1.4 明确不阻塞发布的事项

- 在线/硬件模式未实现（离线预览是预期范围）；
- 工作模式（离线/在线）设计尚未实现；
- 自动更新、文件关联、单实例、命令行/拖放打开；
- Apple 公证与 Windows 商业签名。

---

## 2. 版本、标签与产物命名

### 2.1 版本

- Cargo 版本：`0.1.0-preview.1`
- Git tag：`v0.1.0-preview.1`（附注标签）
- GitHub Release：勾选 **Set as a pre-release**
- 递增规则：只修打包/安装问题 → `preview.2`；功能快照 → `0.2.0-preview.1`

### 2.2 产物命名

```text
CanScope_0.1.0-preview.1_macos-aarch64.dmg
CanScope_0.1.0-preview.1_windows-x86_64-setup.exe
CanScope_0.1.0-preview.1_windows-aarch64-setup.exe
CanScope_0.1.0-preview.1_linux-x86_64.deb
CanScope_0.1.0-preview.1_linux-x86_64.rpm
SHA256SUMS
```

---

## 3. 代码改造步骤

### 3.1 [阻断] 字体内嵌

`crates/canscope-desktop/src/fonts.rs` 目前：

```rust
let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join("assets/fonts");
// register_font(... std::fs::read(path) ...)
```

预览版最小改动：改为编译期内嵌，保留现有字重/family 逻辑。

```rust
const FONT_FILES: &[(&str, &'static [u8])] = &[
    ("IBM Plex Sans 400", include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-Regular.ttf")),
    ("IBM Plex Sans 500", include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-Medium.ttf")),
    ("IBM Plex Sans 600", include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-SemiBold.ttf")),
    ("IBM Plex Sans 700", include_bytes!("../../../assets/fonts/IBMPlexSans/IBMPlexSans-Bold.ttf")),
    ("JetBrains Mono 400", include_bytes!("../../../assets/fonts/JetBrainsMono/JetBrainsMono-Regular.ttf")),
    ("JetBrains Mono 500", include_bytes!("../../../assets/fonts/JetBrainsMono/JetBrainsMono-Medium.ttf")),
    ("Noto Sans SC 400", include_bytes!("../../../assets/fonts/NotoSansSC/NotoSansSC-Regular.ttf")),
    ("Noto Sans SC 500", include_bytes!("../../../assets/fonts/NotoSansSC/NotoSansSC-Medium.ttf")),
];
```

要求：

- 用 `FontData::from_static(bytes)` 注册（避免每次启动 `fs::read`）；
- 字体可用性列表直接由常量生成，不再依赖 `std::fs::read` 返回值；
- 保留 `bundled_font_families_are_registered_in_priority_order`、`bundled_fonts_have_latin_and_cjk_glyphs` 等现有单测；
- 内嵌后二进制约 +22MB，可接受。

> 备选：按平台解析 `current_exe()` 旁 `Resources/fonts` / `fonts/`，并由 packager 打包字体资源；预览阶段不推荐，平台分支和安装位置差异更容易出错。

### 3.2 [阻断] packager 元数据

在 `crates/canscope-desktop/Cargo.toml` 增加（路径相对该 manifest，必要时按 cargo-packager 版本调整）：

```toml
[package.metadata.packager]
product-name = "CanScope"
identifier = "com.canscope.CanScope"
description = "CAN bus offline analysis and playback"
long-description = "CanScope native desktop: ASC playback, frame monitor, DBC decode and signal charts."
authors = ["CanScope contributors"]
copyright = "Copyright (c) 2026 CanScope contributors"
license-file = "../../LICENSE"
category = "DeveloperTool"
icons = [
    "../../assets/icons/macos/AppIcon.icns",
    "../../assets/icons/windows-round/app.ico",
    "../../assets/icons/icon.png",
]
resources = [
    { src = "../../LICENSE", target = "LICENSE" },
    { src = "../../THIRD_PARTY_NOTICES.md", target = "THIRD_PARTY_NOTICES.md" },
    { src = "../../assets/fonts/IBMPlexSans/OFL.txt", target = "licenses/IBMPlexSans-OFL.txt" },
    { src = "../../assets/fonts/JetBrainsMono/OFL.txt", target = "licenses/JetBrainsMono-OFL.txt" },
    { src = "../../assets/fonts/NotoSansSC/OFL.txt", target = "licenses/NotoSansSC-OFL.txt" },
]
```

- `identifier` 必须与现有配置目录一致：`com.canscope.CanScope`（`config.rs` 使用 `ProjectDirs::from("com", "canscope", "CanScope")`）。
- 同时建议在 `crates/canscope-desktop/Cargo.toml`（或根 `Cargo.toml` 的 `[workspace.package]`）补充标准 Cargo 元数据：`license = "GPL-3.0-only"`、`repository = "https://github.com/bit-dots/CanScope"`。
- Windows 打包图标使用 `assets/icons/windows-round/app.ico`，与原生窗口当前使用的图标资源保持一致。
- 字体已内嵌，`resources` 只放声明与 OFL，用于满足许可随包分发。
- 不同 `cargo-packager` 版本的 key 名和 workspace 二进制路径解析略有差异，以 `cargo packager --help` 为准；首次打包后检查产物中的 `Info.plist`、资源路径与安装器元数据。

### 3.3 [阻断] 许可证与声明

1. 根目录提供 GPL-3.0-only 的 `LICENSE`，Cargo 元数据与 README 均标注 `GPL-3.0-only`；
2. README 更新为原生 egui 应用说明，并提供预览版安装说明；
3. `THIRD_PARTY_NOTICES.md` 列出首发目标的第三方 Rust 依赖、SPDX 标识和完整许可/版权文本；可用 `cargo-about` 生成后人工校对。字体的 OFL 原文仍单独随包分发；依赖或目标平台变化时重新生成并检查。

### 3.4 [建议] 日志文件

预览版反馈非常依赖日志。最低要求：Release Notes 写明「状态栏 → 日志 → 导出 CSV」。  
后续可接入 `tracing_appender` 写用户配置目录（N5 D-N5-4），本轮不阻塞。

---

## 4. CI 打包与验证

### 4.1 本地源码验证

```bash
cargo build -p canscope-desktop --release
cargo fmt --check
cargo test -p canscope-desktop -p canscope-app-core --locked
```

这些命令用于本地源码验证，不生成安装包。不要在本机运行 `cargo packager`、`hdiutil` 或 NSIS。

### 4.2 从 GitHub Actions 获取安装包

1. 推送符合版本号的 `v*-preview.*` tag，或手动运行 `.github/workflows/preview-packages.yml`；
2. 等待测试、macOS ARM64、Windows x64/ARM64 与 Linux x86_64 构建及校验和 job 全部通过；
3. 从 workflow run 下载唯一的 `preview-packages` artifact，其中包含 `.dmg`、`.exe`、`.deb`、`.rpm` 和 `SHA256SUMS`；
4. 确认 tag 与 Cargo 版本一致，并只使用此 CI artifact 进行后续发布。

手动触发 workflow 只会生成 artifact，不会创建 GitHub Release。安装包不得通过本机重新打包或替换。

### 4.3 CI 校验和

workflow 在 CI 中对 DMG、两个 Windows 安装器、DEB 与 RPM 生成 `SHA256SUMS`，并验证清单后将五个安装包与校验清单上传到 `preview-packages` artifact。本机不生成或覆盖校验清单；发布时保留 CI 文件名与内容。

---

## 5. GitHub 操作（手动首发）

### 5.1 一次性仓库设置

1. 确认仓库为 **Public**：`Settings → General → Danger Zone` 可见公开状态。
2. 确认 `LICENSE`、`README.md` 已在默认分支。
3. 开启 Releases：`Settings → General → Features → Releases`（默认开启）。
4. Workflow 权限为只读 `contents: read`；该 workflow 不创建或修改 GitHub Release。
5. 准备手动发布时认证 GitHub CLI（或使用网页）：

```bash
gh auth login
gh auth status
```

### 5.2 提交、打 tag

egui 客户端已合并到 `main`。版本 tag 必须从包含本次 Cargo 版本的提交创建；推送 tag 会触发 CI 构建，不会自动发布 Release。

```bash
# 更新并验证默认分支上的版本提交
git checkout main
git pull --ff-only origin main
git tag -a v0.1.0-preview.1 -m "CanScope 0.1.0-preview.1"
git push origin v0.1.0-preview.1
```

### 5.3 创建 Pre-release（CLI）

> CI artifact 已生成且 CI 检查通过后手动创建；资产必须来自该次 workflow run。

```bash
gh release create v0.1.0-preview.1 \
  CanScope_0.1.0-preview.1_macos-aarch64.dmg \
  CanScope_0.1.0-preview.1_windows-x86_64-setup.exe \
  CanScope_0.1.0-preview.1_windows-aarch64-setup.exe \
  CanScope_0.1.0-preview.1_linux-x86_64.deb \
  CanScope_0.1.0-preview.1_linux-x86_64.rpm \
  SHA256SUMS \
  --prerelease \
  --title "CanScope 0.1.0-preview.1" \
  --notes-file docs/release/preview-notes.md
```

### 5.4 创建 Pre-release（网页）

1. 仓库 → **Releases** → **Draft a new release**；
2. Choose a tag：`v0.1.0-preview.1`；
3. Release title：`CanScope 0.1.0-preview.1`；
4. 勾选 **Set as a pre-release**（不要勾 Latest）；
5. 上传 CI `preview-packages` artifact 中的 DMG、两个 Windows 安装器、Linux DEB/RPM 与 `SHA256SUMS`；
6. 粘贴发布说明（附录 A 模板）；
7. **Publish release**。

### 5.5 发布后验证

- [ ] Release 页面标记为 Pre-release；
- [ ] 匿名（退出 GitHub 或隐私窗口）可下载全部资产；
- [ ] 所有安装包的 SHA256 均与 `SHA256SUMS` 一致；
- [ ] Release Notes 包含已知限制与反馈入口。

### 5.6 回滚

```bash
gh release delete v0.1.0-preview.1 --yes
git push origin :refs/tags/v0.1.0-preview.1
git tag -d v0.1.0-preview.1
```

修复后递增 `preview.2` 重新发布；不要复用已删除的 tag。

### 5.7 反馈入口（建议）

- 创建 Issue 标签 `preview`；
- 固定一条 Issue：「Preview 反馈模板（系统版本/架构/操作步骤/日志 CSV）」；
- Release Notes 链接该 Issue。

---

## 6. GitHub Actions 构建

实现位于 [`.github/workflows/preview-packages.yml`](../../.github/workflows/preview-packages.yml)：

- `workflow_dispatch` 可手动构建；推送 `v*-preview.*` tag 时自动构建；
- 先运行格式检查和测试，再分别在 Apple Silicon macOS、`windows-latest` x64、`windows-11-arm` ARM64 与 Ubuntu 22.04 Linux x86_64 runner 构建；
- macOS 产物 ad-hoc 签名并封装为 DMG；Windows 使用 NSIS 为 x64 和 ARM64 生成未签名安装器；Linux x86_64 生成 DEB 与 RPM；
- 独立 job 汇总五种安装包、生成并验证 `SHA256SUMS`，上传为 `preview-packages` artifact；
- workflow 的 `contents` 权限为只读，不创建 GitHub Release；CI 检查通过后由维护者手动发布；
- 本机不执行打包或生成安装包。Actions artifact 才是唯一可发布构建。

---

## 7. 用户安装说明（放入 Release Notes）

### macOS

1. 下载 Apple Silicon 对应的 `.dmg`；
2. 打开 dmg，将 CanScope 拖入「应用程序」；
3. 首次打开：
   - macOS 14 及更早：在 Finder 中右键 CanScope →「打开」→ 再点「打开」；
   - macOS 15 Sequoia：双击后前往「系统设置 → 隐私与安全性」，在底部点「仍要打开」；
   - 高级：`xattr -dr com.apple.quarantine /Applications/CanScope.app`；
4. 应用仅做 ad-hoc 签名、未使用 Developer ID 签名或公证，出现系统警告属预期；请用 SHA256 校验下载完整性。

### Windows

1. 根据电脑架构运行对应安装包：x64 使用 `CanScope_*_windows-x86_64-setup.exe`，Windows ARM 使用 `CanScope_*_windows-aarch64-setup.exe`；
2. SmartScreen 提示时点「更多信息 → 仍要运行」；
3. 未签名属预期；请校验 SHA256。

### Linux

- Ubuntu 22.04+ x86_64：使用软件安装器安装 `.deb`，或运行 `sudo apt install ./CanScope_*_linux-x86_64.deb`；
- RPM 兼容发行版 x86_64：运行 `sudo dnf install ./CanScope_*_linux-x86_64.rpm`；
- 请校验 SHA256。

### 校验和

```bash
shasum -a 256 -c SHA256SUMS   # macOS
sha256sum -c SHA256SUMS       # Linux
```

Windows 可用 `certutil -hashfile <file> SHA256` 对照。

---

## 8. 可选：Windows 免费 OSS 签名

- **SignPath Foundation**（signpath.org）面向开源项目提供免费代码签名：
  1. 用公开仓库与 OSI 许可证申请；
  2. 审核通过后安装 SignPath GitHub App；
  3. 在 workflow 中调用 SignPath action 对 `setup.exe` 签名；
  4. 仍不改变 macOS 情况（Apple 公证必须付费）。
- 不申请也可发布：SmartScreen 警告可通过「仍要运行」继续；随着下载量积累，信誉会改善。
- 不要购买来源不明的廉价证书；预览期不签名是合理选择。

---

## 9. 发布检查清单（单页）

**发布前**

- [ ] 字体已内嵌
- [ ] 版本号 = tag = Release 标题
- [ ] packager 元数据/图标/许可资源生效
- [ ] LICENSE、THIRD_PARTY_NOTICES、OFL 随包
- [ ] 全量测试与 fmt 通过
- [ ] Release Notes 写明预览范围/已知限制/安装步骤
- [ ] SHA256SUMS 已生成并核对

**发布后**

- [ ] Pre-release 标记正确，未占用 Latest
- [ ] 匿名下载可用
- [ ] 反馈 Issue 已固定
- [ ] 记录本次产物哈希与构建 commit

---

## 10. 风险与常见问题

| 问题 | 处理 |
|---|---|
| macOS 提示「已损坏，无法打开」 | 通常是未 ad-hoc 签名或下载损坏；重新 `codesign --sign -`，并让用户按 §7 放行 |
| Apple Silicon 启动即退出 | 检查 `.app` 是否签名（`codesign -dv`）；确保使用 aarch64 产物 |
| 中文显示为方块 | 字体未内嵌或资源未随包；回到 §3.1 检查 |
| Windows SmartScreen 拦截 | 预期行为；说明「更多信息 → 仍要运行」，或走 SignPath |
| 包体过大 | 完整字体 22MB + 二进制；40–60MB 已接受，无需子集化 |
| 自动更新不可用 | 预览期手动下载；没有可信代码签名/公证的自动更新仍会被系统拦截 |
| 用户数据丢失 | Release Notes 明确「预览版，勿用于生产数据」；工程格式可能变化 |
| GitHub Actions 权限失败 | 检查 Actions 是否启用及 workflow 的只读 `contents: read` 权限 |

---

## 附录 A：Release Notes 模板

```markdown
# CanScope 0.1.0-preview.1

技术预览版（仅 ad-hoc 签名，未使用 Developer ID 签名或公证）。当前仅支持离线 ASC 回放与分析，不包含硬件在线采集。

## 平台
- macOS Apple Silicon（aarch64）：CanScope_0.1.0-preview.1_macos-aarch64.dmg
- Windows x64：CanScope_0.1.0-preview.1_windows-x86_64-setup.exe
- Linux x86_64：CanScope_0.1.0-preview.1_linux-x86_64.deb / CanScope_0.1.0-preview.1_linux-x86_64.rpm

## 安装
- macOS：见下方 Gatekeeper 放行步骤
- Windows：SmartScreen → 更多信息 → 仍要运行
- Linux：DEB 包可由软件中心安装；RPM 包可通过 `sudo dnf install ./CanScope_*_linux-x86_64.rpm` 安装

## 已知限制
- 仅离线回放；无在线采集/硬件连接
- macOS 应用仅做 ad-hoc 签名、未公证，系统首次打开可能会警告
- 不支持自动更新；请手动下载新版本
- 工程格式可能在正式版前调整，请勿用于生产数据
- UI 仍在打磨，部分页面视觉可能变化

## 校验
下载与安装包同一 CI artifact 中的 SHA256SUMS；使用 shasum -a 256 -c、sha256sum -c 或 Windows certutil 校验。

## 反馈
请在 Issues 使用 `preview` 标签，附系统版本、架构、复现步骤与日志 CSV。
```

---

## 附录 B：参考

- [n5-release-detailed-design.md](n5-release-detailed-design.md)：打包/签名/更新/日志的完整设计（含付费签名路径）
- [work-mode-detailed-design.md](work-mode-detailed-design.md)：离线/在线工作模式（本次预览不包含在线）
- cargo-packager：<https://github.com/crabnebula-dev/cargo-packager>
- SignPath Foundation：<https://signpath.org/>
- GitHub Releases 文档：<https://docs.github.com/en/repositories/releasing-projects-on-github>
