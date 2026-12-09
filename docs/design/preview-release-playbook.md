# 预览版发布实操手册（开源 / 零付费）

> 版本：1.0
> 日期：2026-12-08
> 状态：**待执行** —— 按本文步骤即可产出可下载的技术预览版
> 上位文档：[n5-release-detailed-design.md](n5-release-detailed-design.md)、[egui-implementation-plan.md](egui-implementation-plan.md) §10
> 适用：`canscope-desktop`（egui/eframe 原生端），公开仓库 <https://github.com/bit-dots/CanScope>
> 目标：**不购买 Apple Developer Program、不购买 Windows 代码签名证书**，通过 GitHub Releases 发布未签名/未公证的技术预览版

---

## 0. 方案口径

### 0.1 能做什么

- 免费打包并发布 macOS / Windows / Linux 预览版；
- macOS 使用 **ad-hoc 签名**（免费）保证 Apple Silicon 可运行；不公证；
- Windows 不签名（SmartScreen 提示）或申请 **SignPath Foundation** 的免费 OSS 签名；
- Linux 直接分发 `.AppImage` / `.deb`，不需要平台代码签名；
- Hosting、CI、Releases 全部使用 GitHub 免费能力；
- 包体 40–60MB 可接受，采用**完整字体内嵌**，不做字体子集化。

### 0.2 明确不支持（预览期）

- macOS notarization / Gatekeeper 无提示启动；
- Windows SmartScreen 无提示启动；
- 应用内自动更新（预览期手动下载新版本）；
- 实时硬件/在线采集（当前仅离线回放）；
- 拖放/命令行打开、单实例/文件关联。

### 0.3 预览版定义

发布物为 GitHub **Pre-release**，版本号采用 SemVer 预发布段：`0.1.0-preview.1`、`0.1.0-preview.2`……  
Release 标题与说明必须写清：技术预览、未签名、仅离线回放、数据格式可能变化。

---

## 1. 发布前提条件（Gate）

> 以下带 **[阻断]** 的项未完成，不得发布任何打包产物；其余项按预览范围决定。

### 1.1 代码与构建

- **[阻断] 字体可随包运行**。当前 `fonts.rs` 使用 `env!("CARGO_MANIFEST_DIR")` 从源码树读取字体，打包后路径失效（中文会回退失败/豆腐块）。必须改为内嵌或资源目录解析（见 §3.1）。
- **[阻断] 版本号**：`crates/canscope-desktop/Cargo.toml` 改为 `0.1.0-preview.1`（或对应 preview 序号）。
- **[阻断] 打包元数据**：`[package.metadata.packager]` 配置产品名、标识、图标、许可资源（见 §3.2）。
- **[阻断] 应用图标**：已有 `assets/icons/macos/AppIcon.icns`、`assets/icons/windows/app.ico`、`assets/icons/icon.png`，确认被 packager 引用；启动后 Dock/任务栏图标正确。
- **[阻断] 许可证与仓库说明**：仓库当前没有 `LICENSE`（但 `README.md` 徽章已写明 `MIT`）。发布前必须在根目录补齐 `LICENSE`（建议 `MIT` 与 `README.md` 一致，或 `MIT OR Apache-2.0` 并同步更新徽章），在 `Cargo.toml` 补充 `license` / `repository`，并将 `README.md` / `README_zh.md` 从旧版 Tauri 说明更新为原生 `egui` 版本与「预览版安装」小节。
- **[阻断] 第三方声明**：仓库已有 `THIRD_PARTY_NOTICES.md`（覆盖 `egui-lucide`、`egui_extras` SVG 依赖与三套字体的 OFL）。发布前核对是否需补充 `egui` / `eframe` / `wgpu` 等直接依赖，并确保 `THIRD_PARTY_NOTICES.md` 与三份 `OFL.txt` 原文随包分发。
- **[阻断] 测试与格式**：`cargo test -p canscope-desktop -p canscope-app-core --locked` 全绿，`cargo fmt --check` 与 `cargo clippy --workspace --all-targets --locked` 通过（`--locked` 确保 `Cargo.lock` 一致性，CI 中不要使用 `--offline`）。
- **[阻断] 干净环境冒烟**：在**非仓库目录**安装打包产物并完成 §4.3 清单。
- **[阻断] 发布说明**：包含已知限制、平台支持、安装步骤、校验和（模板见附录 A）。
- **[建议] 日志与诊断**：应用内日志文件写入尚未实现；预览版至少说明如何用日志面板「导出 CSV」。对外公开预览建议先补文件日志与 panic 捕获。
- **[建议] N4.5 视觉验收**：U9 的三平台/DPI/legacy 对照尚未完成；预览版需在说明中标注 UI 可能继续调整。

### 1.2 GitHub 仓库前提

- 仓库为 **Public**（免费 Actions/Releases，且符合开源定位）；
- 根目录存在 `LICENSE` 与更新后的 `README.md`（含「预览版安装」小节）；
- 已推送待发布的 commit；明确预览版 tag 的基线分支（`egui` 或合并后的 `main`，见 §5.2）；
- Actions 已启用，且 Workflow permissions 允许写 Releases（见 §5.1）；
- （可选，GPG 校验和）仓库 Secrets 配置 `GPG_PRIVATE_KEY`、`GPG_PASSPHRASE`。

### 1.3 平台与产物范围

首版建议范围（按实际能力裁剪并在 Release Notes 声明）：

| 平台 | 架构 | 产物 | 状态 |
|---|---|---|---|
| macOS | aarch64（Apple Silicon） | `.dmg` | 首发必须 |
| macOS | x86_64 | `.dmg` | 有 Intel 测试机再做 |
| Windows | x86_64 | `nsis` 安装包或便携 `.zip` | 有 Windows 验证后再发 |
| Linux | x86_64 | `.AppImage` / `.deb` | 有 Linux 验证后再发 |

未验证的平台**不要**上传产物，避免“能下载但打不开”的反馈噪音。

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
CanScope_0.1.0-preview.1_macos-x86_64.dmg
CanScope_0.1.0-preview.1_windows-x86_64-setup.exe
CanScope_0.1.0-preview.1_windows-x86_64-portable.zip
CanScope_0.1.0-preview.1_linux-x86_64.AppImage
CanScope_0.1.0-preview.1_linux-amd64.deb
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
- 同时建议在 `crates/canscope-desktop/Cargo.toml`（或根 `Cargo.toml` 的 `[workspace.package]`）补充标准 Cargo 元数据：`license`、`repository = "https://github.com/bit-dots/CanScope"`。
- Windows 打包图标使用 `assets/icons/windows-round/app.ico`，与原生窗口当前使用的图标资源保持一致。
- 字体已内嵌，`resources` 只放声明与 OFL，用于满足许可随包分发。
- 不同 `cargo-packager` 版本的 key 名和 workspace 二进制路径解析略有差异，以 `cargo packager --help` 为准；首次打包后检查产物中的 `Info.plist`、资源路径与安装器元数据。

### 3.3 [阻断] 许可证与声明

1. 根目录新增 `LICENSE`（建议 `MIT OR Apache-2.0`，与 Rust 生态一致；需仓库所有者确认）；
2. README 增加 License 小节与预览版安装说明；
3. 补全 `THIRD_PARTY_NOTICES.md`：
   - egui / eframe / egui-wgpu / wgpu / egui_extras / egui-lucide / resvg / usvg / tiny-skia；
   - IBM Plex Sans / JetBrains Mono / Noto Sans SC 的 OFL；
   - 可选用 `cargo-about`（免费）生成依赖清单后人工校对。

### 3.4 [建议] 日志文件

预览版反馈非常依赖日志。最低要求：Release Notes 写明「状态栏 → 日志 → 导出 CSV」。  
后续可接入 `tracing_appender` 写用户配置目录（N5 D-N5-4），本轮不阻塞。

---

## 4. 本地构建与验证

### 4.1 工具

```bash
cargo install cargo-packager --locked
# macOS 首次 ad-hoc 签名无需额外工具；GPG 可选
```

在仓库根目录：

```bash
cargo build -p canscope-desktop --release
```

### 4.2 打包命令（以 macOS 首发为例）

```bash
cd crates/canscope-desktop
cargo packager --release --formats app --out-dir ../../dist
cd ../..

# Apple Silicon 必须带签名；ad-hoc 免费
codesign --force --deep --sign - "dist/CanScope.app"
codesign --verify --deep --strict --verbose=2 "dist/CanScope.app"

# 生成 dmg（简单版，无背景/无 Applications 快捷方式）
hdiutil create -volname "CanScope" \
  -srcfolder "dist/CanScope.app" \
  -ov -format UDZO \
  "dist/CanScope_0.1.0-preview.1_macos-aarch64.dmg"
```

Windows（在 Windows 上执行）：

```powershell
cd crates/canscope-desktop
cargo packager --release --formats nsis --out-dir ../../dist
# 或 msi：--formats wix
# 便携版：直接压缩 target/release/canscope-desktop.exe（字体已内嵌）
```

Linux（在 Linux 上执行）：

```bash
sudo apt-get install -y libxkbcommon-dev libwayland-dev libx11-xcb-dev libvulkan-dev pkg-config
cd crates/canscope-desktop
cargo packager --release --formats deb,appimage --out-dir ../../dist
```

> 输出目录/文件名以实际 packager 版本为准；如果 `dist/CanScope.app` 不存在，用 `find dist -name "*.app"` 确认后调整签名命令。

### 4.3 冒烟清单（必须在干净环境）

- [ ] 从 `dist`（或 `/Applications`）启动，而不是 `cargo run`；
- [ ] 中文界面无豆腐块，控制台无字体缺失警告；
- [ ] Dock/任务栏显示 CanScope 图标；
- [ ] 新建工程 → 打开 ASC → 播放/暂停/停止/seek；
- [ ] 报文表、曲线、DBC 解码、侧栏正常；
- [ ] 保存工程 → 关闭 → 重新打开，数据与布局恢复；
- [ ] 设置中切换主题并重启，偏好保留；
- [ ] macOS：从浏览器下载 dmg → 拖入 Applications → 按 §7 步骤可打开；
- [ ] 卸载/删除应用后用户配置目录行为符合预期（不删除用户数据）。

### 4.4 校验和

> 注意：**必须只对安装包文件（而不是 `.app` 目录）生成校验和**，且**在 `dist/` 目录内部执行**，这样 `SHA256SUMS` 里记录的是纯文件名（不带 `dist/` 前缀），用户下载到同一目录后才能直接运行 `shasum -a 256 -c SHA256SUMS` / `sha256sum -c SHA256SUMS`。

```bash
cd dist
# 仅针对安装包文件，避免遇到 CanScope.app 目录报错
shasum -a 256 *.dmg *.exe *.zip *.AppImage *.deb 2>/dev/null > ../SHA256SUMS   # macOS
sha256sum *.dmg *.exe *.zip *.AppImage *.deb 2>/dev/null > ../SHA256SUMS       # Linux
```

---

## 5. GitHub 操作（手动首发）

### 5.1 一次性仓库设置

1. 确认仓库为 **Public**：`Settings → General → Danger Zone` 可见公开状态。
2. 确认 `LICENSE`、`README.md` 已在默认分支。
3. 开启 Releases：`Settings → General → Features → Releases`（默认开启）。
4. Actions 权限：`Settings → Actions → General → Workflow permissions` 选择 **Read and write permissions** 并保存（或在 workflow 内声明 `permissions: contents: write`）。
5. 本地认证 GitHub CLI：

```bash
gh auth login
gh auth status
```

### 5.2 提交、打 tag

当前 `egui` 分支为原生客户端开发分支，`main` 仍保留 legacy Tauri 基线：
- **开源项目常见做法（预览期推荐）**：不急于覆盖 `main`，直接基于当前 `egui` 分支打预发布 tag；等正式版（如 N5 / `v0.1.0`）再合并到 `main`。
- 如果已确认要切换主线，再将 `egui` 合并到 `main`（注意若两分支已有分叉，`--ff-only` 会失败，需按项目合并策略处理）。

```bash
# 方式 A：直接在 egui 分支打预览版 tag（推荐，不破坏 main 上的 legacy 基线）
git checkout egui
git pull --ff-only origin egui
git tag -a v0.1.0-preview.1 -m "CanScope 0.1.0-preview.1"
git push origin v0.1.0-preview.1
```

### 5.3 创建 Pre-release（CLI）

> 需先按附录 A 准备好 `docs/release/preview-notes.md`（当前仓库尚无此文件），或改用 `--generate-notes` 自动汇总提交记录。

```bash
gh release create v0.1.0-preview.1 \
  dist/CanScope_0.1.0-preview.1_macos-aarch64.dmg \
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
5. 上传 dmg/zip/msi/AppImage/deb 与 `SHA256SUMS`；
6. 粘贴发布说明（附录 A 模板）；
7. **Publish release**。

### 5.5 发布后验证

- [ ] Release 页面标记为 Pre-release；
- [ ] 匿名（退出 GitHub 或隐私窗口）可下载全部资产；
- [ ] 下载 dmg 的 SHA256 与 `SHA256SUMS` 一致；
- [ ] 按 §7 在一台未装过开发环境的机器完成安装与冒烟；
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

## 6. GitHub Actions 自动化（第二阶段）

> 手动首发验证通过后再启用；首次运行需按实际 packager 输出调整路径。

`.github/workflows/preview-release.yml`：

```yaml
name: preview-release

on:
  push:
    tags: ["v*-preview.*"]
  workflow_dispatch:

permissions:
  contents: write

jobs:
  build:
    strategy:
      fail-fast: false
      matrix:
        include:
          - os: macos-14
            target: aarch64-apple-darwin
            formats: app
            suffix: macos-aarch64
          - os: macos-14
            target: x86_64-apple-darwin
            formats: app
            suffix: macos-x86_64
          - os: windows-latest
            target: x86_64-pc-windows-msvc
            formats: nsis
            suffix: windows-x86_64
          - os: ubuntu-22.04
            target: x86_64-unknown-linux-gnu
            formats: deb,appimage
            suffix: linux-x86_64
    runs-on: ${{ matrix.os }}
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
        with:
          targets: ${{ matrix.target }}
      - uses: Swatinem/rust-cache@v2
      - if: runner.os == 'Linux'
        run: |
          sudo apt-get update
          sudo apt-get install -y libxkbcommon-dev libwayland-dev libx11-xcb-dev libvulkan-dev pkg-config
      - run: cargo install cargo-packager --locked
      - run: |
          cd crates/canscope-desktop
          cargo packager --release --target ${{ matrix.target }} --formats ${{ matrix.formats }} --out-dir ../../dist
      - if: runner.os == 'macOS'
        run: |
          APP=$(find dist -maxdepth 1 -name "*.app" | head -n 1)
          codesign --force --deep --sign - "$APP"
          hdiutil create -volname "CanScope" -srcfolder "$APP" -ov -format UDZO \
            "dist/CanScope_${GITHUB_REF_NAME}_${{ matrix.suffix }}.dmg"
          rm -rf "$APP"
      - uses: actions/upload-artifact@v4
        with:
          name: ${{ matrix.suffix }}
          path: dist/*

  release:
    needs: build
    runs-on: ubuntu-22.04
    steps:
      - uses: actions/download-artifact@v4
        with:
          path: dist
          merge-multiple: true
      - run: |
          cd dist
          sha256sum * > ../SHA256SUMS
      - uses: softprops/action-gh-release@v2
        with:
          prerelease: true
          generate_release_notes: true
          files: |
            dist/*
            SHA256SUMS
```

注意事项：

- `GITHUB_TOKEN` 具备 `contents: write` 即可创建 Release，无需 PAT；
- `generate_release_notes: true` 会自动汇总本次 tag 到上次 tag 间的 PR/提交记录，开源项目通常再配合手写摘要/已知限制使用；
- `macos-13` Runner 已逐步下线，Intel macOS 产物建议在 `macos-14` 上通过 `--target x86_64-apple-darwin` 交叉编译；`ubuntu-22.04` 保留较低 glibc 版本以保证 `.AppImage` 在新老发行版上的兼容性；
- 若需 GPG 签校验和，导入 `GPG_PRIVATE_KEY`/`GPG_PASSPHRASE` Secrets 后执行 `gpg --detach-sign --armor SHA256SUMS`，并上传 `.asc`；
- 未签名/未公证的 macOS 产物在 CI 中只做 ad-hoc 签名；Gatekeeper 仍需用户手动放行。

---

## 7. 用户安装说明（放入 Release Notes）

### macOS

1. 下载对应架构的 `.dmg`（Apple Silicon → aarch64；Intel → x86_64）；
2. 打开 dmg，将 CanScope 拖入「应用程序」；
3. 首次打开：
   - macOS 14 及更早：在 Finder 中右键 CanScope →「打开」→ 再点「打开」；
   - macOS 15 Sequoia：双击后前往「系统设置 → 隐私与安全性」，在底部点「仍要打开」；
   - 高级：`xattr -dr com.apple.quarantine /Applications/CanScope.app`；
4. 应用未签名/未公证，出现系统警告属预期；请用 SHA256 校验下载完整性。

### Windows

1. 运行 `*-setup.exe`（或解压便携版）；
2. SmartScreen 提示时点「更多信息 → 仍要运行」；
3. 未签名属预期；请校验 SHA256。

### Linux

```bash
chmod +x CanScope_*.AppImage
./CanScope_*.AppImage
# 或
sudo dpkg -i CanScope_*.deb
```

需要系统提供 Vulkan/GL 与 `libxkbcommon`；不同发行版依赖可能不同。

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

- [ ] 字体已内嵌，干净环境中文正常
- [ ] 版本号 = tag = Release 标题
- [ ] packager 元数据/图标/许可资源生效
- [ ] LICENSE、THIRD_PARTY_NOTICES、OFL 随包
- [ ] 全量测试与 fmt 通过
- [ ] 干净环境冒烟清单完成
- [ ] Release Notes 写明预览范围/已知限制/安装步骤
- [ ] SHA256SUMS 已生成并核对

**发布后**

- [ ] Pre-release 标记正确，未占用 Latest
- [ ] 匿名下载可用
- [ ] 一台干净机器安装成功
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
| 自动更新不可用 | 预览期手动下载；未签名应用的自动更新仍会被系统拦截 |
| 用户数据丢失 | Release Notes 明确「预览版，勿用于生产数据」；工程格式可能变化 |
| GitHub Actions 权限失败 | 检查 `permissions: contents: write` 与仓库 Actions 设置 |

---

## 附录 A：Release Notes 模板

```markdown
# CanScope 0.1.0-preview.1

技术预览版（未签名 / 未公证）。当前仅支持离线 ASC 回放与分析，不包含硬件在线采集。

## 平台
- macOS Apple Silicon（aarch64）：CanScope_0.1.0-preview.1_macos-aarch64.dmg
- macOS Intel（x86_64）：（如提供）
- Windows x86_64：（如提供）
- Linux x86_64：（如提供）

## 安装
- macOS：见下方 Gatekeeper 放行步骤
- Windows：SmartScreen → 更多信息 → 仍要运行
- Linux：chmod +x AppImage 或 dpkg -i deb

## 已知限制
- 仅离线回放；无在线采集/硬件连接
- 应用未签名，系统首次打开会警告
- 不支持自动更新；请手动下载新版本
- 工程格式可能在正式版前调整，请勿用于生产数据
- UI 仍在打磨，部分页面视觉可能变化

## 校验
下载 SHA256SUMS，使用 shasum -a 256 -c / sha256sum -c 校验。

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
