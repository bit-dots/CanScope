# UI 框架 Spike（egui vs iced）

> **结论（2026-12-01）：选定 egui / eframe**（加权评分 4.45 vs 3.90）。实施方案见 `docs/design/egui-implementation-plan.md`。

用于在选定原生 UI 框架前，量化两个高风险项：

1. **10 万行虚拟化表格**：只构建可见行时，CPU 帧耗时与内存是否可控；
2. **100 信号 wgpu 曲线**：能否在框架内嵌入自定义 wgpu render pass / shader，并达到帧预算。

> 本目录是实验代码，不参与主工程构建（独立 Cargo workspace）。结论会写回
> `docs/design/native-desktop-architecture.md` §7.6。

## 目录

| crate | 内容 |
|---|---|
| `bench-data` | 确定性合成数据（10 万行表格 / 100 信号 LOD）+ RSS / 分位数工具 |
| `bench-wgpu` | 独立 wgpu 30 离屏渲染器：150k 个 instanced 竖带，单 draw call |
| `spike-egui` | egui 0.37：无头表格基准；eframe + egui-wgpu 自定义 render pass |
| `spike-iced` | iced 0.14：窗口化虚拟表格；`iced::widget::shader` 自定义 wgpu primitive |

## 运行

```bash
cd spikes

# 表格（10 万行）
cargo run -p spike-egui --release --bin egui-table -- --rows 100000 --frames 240
cargo run -p spike-iced --release --bin iced-table -- --frames 180

# 图表（100 信号 x 1500 LOD 桶 = 150k 实例）
cargo run -p bench-wgpu  --release --bin chart -- --series 100 --buckets 1500 --frames 240
cargo run -p spike-egui --release --bin egui-chart -- --frames 180
cargo run -p spike-iced --release --bin iced-chart -- --frames 180

# 中文 IME / 文本编辑（手动测试，窗口保持打开，按下方清单验证后关闭）
cargo run -p spike-egui --release --bin egui-ime
cargo run -p spike-iced --release --bin iced-ime

# 多窗口 + 联动（两个窗口共享范围/光标，约 8 秒后自动关闭）
cargo run -p spike-egui --release --bin egui-multi
cargo run -p spike-iced --release --bin iced-multi
```

IME 测试程序默认加载 macOS 的 `Arial Unicode.ttf`（含 CJK），可通过环境变量覆盖：

```bash
SPIKE_CJK_FONT=/path/to/cjk-font.ttf cargo run -p spike-egui --release --bin egui-ime
```

说明：

- `spike-egui` 的表格是**无头**运行（含布局 + tessellation），不弹窗；
- `bench-wgpu` 完全离屏，不弹窗；
- `spike-egui` / `spike-iced` 的图表基准会打开约 2~3 秒的小窗口后自动关闭；
- 所有基准输出 JSON 行：`p50_ms` / `p95_ms` / `max_ms` / `rss_mb`。

## 测量口径

- **表格**：只构建可见行（约 38 行 / 帧），滚动偏移逐帧增加。
  - egui：`Context::run_ui` + `tessellate` 的整帧 CPU 时间；
  - iced：`view()` 构建元素树的耗时（窗口化，不包含 wgpu 提交）。
- **图表**：每帧写入 150,000 个实例（`x, y0, y1, color`，32B/实例，约 4.8MB）并绘制。
  - `prepare` 是**最坏情况**：整窗数据每帧重新上传；真实实现只在上传数据/视图变化时更新。
  - `paint` 只包含 bind + draw 调用开销。
- `rss_mb` 为进程常驻内存（含框架运行时基线），仅用于横向对比。

## 初步结果（2026-12-01，macOS 26.5 / Apple Silicon / Rust 1.96 / release）

| 基准 | egui 0.37 | iced 0.14 |
|---|---|---|
| 10 万行表格 | p95 **0.41ms**（含 tessellation），RSS 13.8MB | view p95 **0.10ms**，update ≈0，RSS 100.2MB |
| 100 信号图表（150k 实例） | prepare p95 **2.08ms**，paint p95 **0.006ms**，RSS 122.6MB | prepare p95 **2.56ms**，paint p95 **0.008ms**，RSS 106.3MB |
| 独立 wgpu 离屏（参照） | submit p95 0.035ms / 含 GPU 等待 p95 0.86ms，RSS 39.8MB | 同左（wgpu 版本不同：egui/独立用 30，iced 用 27） |
| 双窗口 + 联动（每窗 150k 实例） | 整帧 p95 **4.21ms**（含 UI），prepare p95 1.79ms，RSS 144.7MB | prepare p95 **1.56ms**，paint p95 0.001ms，RSS 194.5MB |

**结论（阶段性）**：两个框架在表格与图表这两个性能项上都远低于 8ms 预算；框架选择应主要由 **中文 IME / 文本编辑、多窗口、表格/树控件工作量、生态与维护** 决定，而不是这两项性能。`prepare` 的差异（1.4~2.6ms）主要来自每帧 4.8MB 的整窗上传，真实实现可显著降低。

## 中文 IME / 文本编辑检查清单（手动）

`egui-ime` / `iced-ime` 会打开一个窗口，请逐项验证并记录问题：

1. 预填的中文是否正常渲染（CJK 字体加载）；
2. 单行输入：切换中文输入法输入，**候选窗是否跟随光标**；
3. 组合输入：拼音 preedit 是否正确显示、上屏无丢字/重复；
4. 多行输入：回车换行、跨行选择、复制/粘贴/撤销（Cmd+Z）/全选（Cmd+A）；
5. 快捷键冲突：输入法激活时，Cmd/Ctrl 快捷键是否被错误吞掉；
6. 记录任何崩溃、乱码、候选窗位置错误，附复现步骤。

> 当前 CLI 环境没有屏幕录制权限，无法自动截图；窗口启动冒烟测试已通过（运行 3 秒无崩溃，随后手动结束），视觉与 IME 行为需人工确认。

## 尚未覆盖（下一阶段）

1. **中文 IME / 文本编辑**（最高风险）：测试程序已就绪，等待人工按上方清单验证；
2. **多窗口 + 联动**：两个原生窗口、DPI 切换、后台节流；
3. **真实数据管线**：接入 `canscope-chartdata` 的列式存储与 LOD，而不是合成数据；
4. **Windows / Linux**：wgpu 后端（DX12 / Vulkan / GL）与 WebView 无关，但驱动差异需实测；
5. **gpu 时间**：当前只测 CPU 提交；后续可用 timestamp query 补测。
