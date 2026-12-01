//! egui 多窗口 + 联动测试。
//!
//! 打开两个原生窗口。两者共享"时间范围/光标"状态：
//! - 在任意窗口拖动滑块，另一个窗口应立即同步；
//! - 黄色竖线为共享光标，两个窗口同步移动；
//! - 两个窗口各自通过自定义 wgpu render pass 绘制 100 信号图表。
//!
//! 约 8 秒后自动关闭并打印每个窗口的 prepare/paint 耗时。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bench_data::{make_lod_series, summarize};
use bench_wgpu::{build_instances, BarInstance, BarPipeline};
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};

const TARGET_FRAMES: u32 = 480;

#[derive(Default)]
struct Metrics {
    prepare: Vec<f64>,
    paint: Vec<f64>,
    frame: Vec<f64>,
}

type SharedMetrics = Arc<Mutex<Metrics>>;

struct Shared {
    range: f32,
    cursor: f32,
    frames: u32,
    printed: bool,
}

type SharedHandle = Arc<Mutex<Shared>>;

struct ChartState {
    pipeline: BarPipeline,
    instances: Vec<BarInstance>,
}

struct ChartCallback {
    metrics: SharedMetrics,
}

impl CallbackTrait for ChartCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let start = Instant::now();
        if let Some(state) = callback_resources.get::<ChartState>() {
            state.pipeline.update(queue, &state.instances);
        }
        self.metrics
            .lock()
            .unwrap()
            .prepare
            .push(start.elapsed().as_secs_f64() * 1000.0);
        Vec::new()
    }

    fn paint(
        &self,
        info: egui::epaint::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let start = Instant::now();
        if let Some(state) = callback_resources.get::<ChartState>() {
            let viewport = info.viewport_in_pixels();
            render_pass.set_viewport(
                viewport.left_px as f32,
                viewport.top_px as f32,
                viewport.width_px.max(1) as f32,
                viewport.height_px.max(1) as f32,
                0.0,
                1.0,
            );
            state.pipeline.paint(render_pass);
        }
        self.metrics
            .lock()
            .unwrap()
            .paint
            .push(start.elapsed().as_secs_f64() * 1000.0);
    }
}

struct App {
    shared: SharedHandle,
    metrics: SharedMetrics,
    second: egui::ViewportId,
}

fn cjk_font_bytes() -> Option<Vec<u8>> {
    let path = std::env::var("SPIKE_CJK_FONT")
        .unwrap_or_else(|_| "/System/Library/Fonts/Supplemental/Arial Unicode.ttf".to_owned());
    std::fs::read(path).ok()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        if let Some(bytes) = cjk_font_bytes() {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes).into());
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(family)
                    .or_default()
                    .push("cjk".to_owned());
            }
            cc.egui_ctx.set_fonts(fonts);
        }
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .expect("egui-wgpu render state unavailable");
        let series = make_lod_series(100, 1500);
        let instances = build_instances(&series);
        let pipeline =
            BarPipeline::new(&render_state.device, render_state.target_format, &instances);
        render_state
            .renderer
            .write()
            .callback_resources
            .insert(ChartState {
                pipeline,
                instances,
            });

        Self {
            shared: Arc::new(Mutex::new(Shared {
                range: 30.0,
                cursor: 0.0,
                frames: 0,
                printed: false,
            })),
            metrics: Arc::new(Mutex::new(Metrics::default())),
            second: egui::ViewportId::from_hash_of("spike-linked-window"),
        }
    }
}

fn draw_window(shared: &SharedHandle, metrics: &SharedMetrics, ui: &mut egui::Ui, title: &str) {
    let (range, cursor) = {
        let state = shared.lock().unwrap();
        (state.range, state.cursor)
    };

    egui::Frame::new()
        .fill(egui::Color32::from_rgb(28, 30, 34))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.heading(title);
            ui.label("拖动任意窗口的滑块，另一窗口应同步；黄色竖线为共享光标。");
            let mut value = range;
            if ui
                .add(egui::Slider::new(&mut value, 0.0..=60.0).text("共享时间范围 (s)"))
                .changed()
            {
                shared.lock().unwrap().range = value;
            }

            let size = egui::vec2(ui.available_width(), ui.available_height().max(200.0));
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                ChartCallback {
                    metrics: metrics.clone(),
                },
            ));
            let x = rect.left() + (cursor / 60.0) * rect.width();
            ui.painter().line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                egui::Stroke::new(2.0, egui::Color32::YELLOW),
            );
        });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let start = Instant::now();

        let should_close = {
            let mut shared = self.shared.lock().unwrap();
            shared.frames += 1;
            shared.cursor = (shared.cursor + 0.15) % 60.0;
            if shared.frames >= TARGET_FRAMES && !shared.printed {
                shared.printed = true;
                true
            } else {
                false
            }
        };

        draw_window(&self.shared, &self.metrics, ui, "窗口 A（主）");

        let shared = self.shared.clone();
        let metrics = self.metrics.clone();
        ctx.show_viewport_immediate(
            self.second,
            egui::ViewportBuilder::default()
                .with_inner_size([720.0, 520.0])
                .with_position([760.0, 80.0]),
            move |ui, _class| {
                draw_window(&shared, &metrics, ui, "窗口 B（联动）");
            },
        );

        self.metrics
            .lock()
            .unwrap()
            .frame
            .push(start.elapsed().as_secs_f64() * 1000.0);

        if should_close {
            println!("{{\"framework\":\"egui\",\"bench\":\"multi-window\",\"windows\":2,\"instances\":150000}}");
            let metrics = self.metrics.lock().unwrap();
            println!("{}", summarize("egui-multi-frame", metrics.frame.clone()));
            println!(
                "{}",
                summarize("egui-multi-prepare", metrics.prepare.clone())
            );
            println!("{}", summarize("egui-multi-paint", metrics.paint.clone()));
            drop(metrics);
            ctx.send_viewport_cmd_to(self.second, egui::ViewportCommand::Close);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([720.0, 640.0])
            .with_position([20.0, 80.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "spike-egui-multi",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)) as Box<dyn eframe::App>)),
    )
}
