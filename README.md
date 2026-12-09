<p align="center">
  <img src="assets/icons/macos/icon_1024x1024.png" alt="CanScope" width="256" />
</p>

<h1 align="center">CanScope</h1>

<p align="center">
  <strong>A Cross-Platform CAN Bus Offline Playback &amp; Analysis Tool</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-blue" alt="Platform" />
  <img src="https://img.shields.io/badge/license-GPL--3.0--only-blue" alt="License: GPL-3.0-only" />
  <img src="https://img.shields.io/badge/Rust-1.85%2B-orange" alt="Rust" />
</p>

---

## ✨ Features

- 📂 **ASC / CSV Log Loading** — Load CAN logs in ASC or the supported first-version CSV format; BLF / TRC support is planned
- 🗂️ **DBC Signal Decoding** — Load DBC databases and decode signal values automatically; supports Intel / Motorola byte order, multiplexed signals, floating-point signals, and value table mapping
- 🚀 **Virtual Scrolling** — Browse 100k+ frames smoothly with virtual scrolling at 60 fps
- ▶️ **Playback Control** — Play / Pause / Stop / Seek / Frame stepping — replay CAN data like a video player
- 🎨 **Cross-Platform** — One codebase, native experience on Windows / macOS / Linux
- 🔌 **Zero Hardware Dependency** — Phase 1 is purely offline analysis; no CAN hardware required

## 🖼️ Screenshots

<!-- TODO: add application screenshots -->

## ⚙️ Requirements

The first preview targets macOS on Apple Silicon. Windows, Intel macOS, and Linux
packages will be listed here only after they have been tested.

To build from source, install Rust 1.85 or newer. Prebuilt preview packages do not
require Rust or Node.js.

## 🚀 Quick Start

```bash
# Clone the repository
git clone https://github.com/bit-dots/CanScope.git
cd CanScope

# Run the native desktop application
cargo run -p canscope-desktop
```

## 📦 Build

```bash
# Build the native desktop application
cargo build -p canscope-desktop --release

# Test the native desktop application and app state
cargo test -p canscope-desktop -p canscope-app-core
```

## 🧱 Architecture

```
┌──────────────────────────────────────────┐
│          canscope-desktop                │
│       egui / eframe / wgpu UI            │
├──────────────────────────────────────────┤
│          canscope-app-core               │
│       Application state and commands    │
├──────────────────────────────────────────┤
│ canscope-chartdata │ parser / dbc / core │
│  Signal data/LOD   │ Decode and playback │
└──────────────────────────────────────────┘
```

## 🛠️ Tech Stack

| Layer | Technology |
|-------|------------|
| Desktop Framework | egui / eframe |
| Backend Language | Rust |
| GPU Rendering | wgpu |
| Protocol Parsing | nom |
| Charts | Native wgpu renderer |

## 🤝 Development

```bash
# Run the native desktop app
cargo run -p canscope-desktop

# Run native app tests
cargo test -p canscope-desktop -p canscope-app-core
```

## 📥 Preview installation

Preview packages will be published on
[GitHub Releases](https://github.com/bit-dots/CanScope/releases). The first
preview is planned for macOS Apple Silicon. Check the release notes for exact
platform support, installation steps, and SHA256 checksums. Preview builds are
not signed or notarized; do not use them with production data.

## 📄 License

[GPL-3.0-only](LICENSE)

Third-party components remain under their respective licenses; see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
