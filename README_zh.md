<p align="center">
  <img src="assets/icons/macos/icon_1024x1024.png" alt="CanScope" width="256" />
</p>

<h1 align="center">CanScope</h1>

<p align="center">
  <strong>跨平台 CAN 总线离线回放分析工具</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/preview-macOS%20%7C%20Windows-blue" alt="预览版平台" />
  <img src="https://img.shields.io/badge/license-GPL--3.0--only-blue" alt="许可证：GPL-3.0-only" />
  <img src="https://img.shields.io/badge/Rust-1.85%2B-orange" alt="Rust" />
</p>

---

## ✨ 特性

- 📂 **ASC / CSV 日志加载** — 支持 ASC 与首版 CSV 格式；BLF / TRC 当前尚未支持，详见[统一功能状态表](docs/design/REQUIREMENTS.md#0-开发进度)
- 🗂️ **DBC 信号解码** — 加载 DBC 数据库，自动解码信号值，支持 Intel / Motorola 字节序、多路复用、浮点信号、值表映射
- 🚀 **虚拟滚动** — 基于虚拟滚动的报文列表，10 万帧以上流畅浏览不失帧
- ▶️ **回放控制** — 播放 / 暂停 / 停止 / Seek 跳转 / 逐帧步进，像视频播放器一样回放 CAN 数据
- 🎨 **跨平台** — 同一套代码，Windows / macOS / Linux 原生体验
- 🔌 **零硬件依赖** — 首阶段纯离线分析，无需任何 CAN 硬件即可使用

## 🖼️ 截图

<!-- TODO: 添加应用截图 -->

## ⚙️ 环境要求

首个预览版目标为 Apple Silicon Mac 和 Windows x64。安装包仅由 GitHub Actions 构建，并在 CI 构建与检查通过后提供；发布流程不在本机生成安装包。

从源码构建需要 Rust 1.85 或更高版本。使用预编译预览版不需要安装 Rust 或 Node.js。

## 🚀 快速开始

```bash
# 克隆仓库
git clone https://github.com/bit-dots/CanScope.git
cd CanScope

# 运行原生桌面应用
cargo run -p canscope-desktop
```

## 📦 构建

```bash
# 编译原生桌面应用
cargo build -p canscope-desktop --release

# 测试桌面应用与应用状态
cargo test -p canscope-desktop -p canscope-app-core
```

## 🧱 架构

```
┌──────────────────────────────────────────┐
│          canscope-desktop                │
│       egui / eframe / wgpu UI            │
├──────────────────────────────────────────┤
│          canscope-app-core               │
│       应用状态与命令                     │
├──────────────────────────────────────────┤
│ canscope-chartdata │ parser / dbc / core │
│ 图表数据与 LOD    │ 解析、解码与回放     │
└──────────────────────────────────────────┘
```

## 🛠️ 技术栈

| 层 | 技术 |
|---|------|
| 桌面框架 | egui / eframe |
| 后端语言 | Rust |
| GPU 渲染 | wgpu |
| 协议解析 | nom |
| 图表 | 原生 wgpu 渲染器 |

## 🤝 开发指南

```bash
# 运行原生桌面应用
cargo run -p canscope-desktop

# 运行原生桌面应用测试
cargo test -p canscope-desktop -p canscope-app-core
```

## 📥 预览版安装

预览版将发布在 [GitHub Releases](https://github.com/bit-dots/CanScope/releases)。
首个预览版目标为 Apple Silicon Mac 和 Windows x64，CI 构建与检查通过后再发布。安装包和 `SHA256SUMS` 均由 GitHub Actions 生成，本机不生成安装包。macOS 应用仅使用 ad-hoc 签名，没有 Apple Developer ID 签名或公证；Windows 安装包未签名，可能触发 SmartScreen。请勿用于生产数据。

## 📄 许可证

[GPL-3.0-only](LICENSE)

第三方组件仍遵循各自的许可证，详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
