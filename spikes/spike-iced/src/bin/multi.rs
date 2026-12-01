//! iced 多窗口 + 联动测试（daemon + 两个原生窗口）。
//!
//! 两个窗口共享"时间范围/光标"状态：
//! - 在任意窗口拖动滑块，另一个窗口应立即同步；
//! - 光标进度条两个窗口同步移动；
//! - 两个窗口各自通过 `iced::widget::shader` 绘制 100 信号图表。
//!
//! 约 8 秒后自动关闭并打印 prepare/paint 耗时。

use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bench_data::{make_lod_series, summarize, SeriesLod};
use bytemuck::{Pod, Zeroable};
use iced::widget::shader::{Pipeline, Primitive, Program, Shader, Viewport};
use iced::widget::{column, container, progress_bar, slider, text};
use iced::{Element, Length, Task};

const TARGET_FRAMES: u32 = 480;
const MAX_INSTANCES: usize = 200_000;

static PREPARE_MS: Mutex<Vec<f64>> = Mutex::new(Vec::new());
static PAINT_MS: Mutex<Vec<f64>> = Mutex::new(Vec::new());

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct BarInstance {
    x: f32,
    y0: f32,
    y1: f32,
    _pad: f32,
    color: [f32; 4],
}

fn build_instances(series: &[SeriesLod]) -> Vec<BarInstance> {
    let n = series.len().max(1) as f32;
    let mut out = Vec::with_capacity(series.iter().map(|s| s.buckets.len()).sum());
    for (i, s) in series.iter().enumerate() {
        let lane_center = 1.0 - 2.0 * (i as f32 + 0.5) / n;
        let lane_scale = 1.0 / n;
        for bucket in &s.buckets {
            let x = bucket.t / 60.0 * 2.0 - 1.0;
            let a = lane_center + bucket.min.clamp(-1.0, 1.0) * lane_scale * 0.9;
            let b = lane_center + bucket.max.clamp(-1.0, 1.0) * lane_scale * 0.9;
            out.push(BarInstance {
                x,
                y0: a.min(b),
                y1: a.max(b),
                _pad: 0.0,
                color: [s.color[0], s.color[1], s.color[2], 1.0],
            });
        }
    }
    out
}

const SHADER: &str = r#"
struct BarIn {
    @location(0) x: f32,
    @location(1) y0: f32,
    @location(2) y1: f32,
    @location(3) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, bar: BarIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let c = corners[vi];
    let half_width = 0.0006;
    var out: VsOut;
    out.pos = vec4<f32>(
        bar.x + (c.x - 0.5) * 2.0 * half_width,
        mix(bar.y0, bar.y1, c.y),
        0.0,
        1.0,
    );
    out.color = bar.color;
    return out;
}

@fragment
fn fs(input: VsOut) -> @location(0) vec4<f32> {
    return input.color;
}
"#;

#[derive(Debug)]
struct BarsPipeline {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    count: u32,
}

impl Pipeline for BarsPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("iced-multi-bars-shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("iced-multi-bars-layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });
        let attributes = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32,
                offset: 4,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32,
                offset: 8,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 3,
            },
        ];
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BarInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attributes,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("iced-multi-bars-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[vertex_layout],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("iced-multi-bars-instances"),
            size: (MAX_INSTANCES * std::mem::size_of::<BarInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            buffer,
            count: 0,
        }
    }
}

#[derive(Debug)]
struct BarsPrimitive {
    instances: Arc<Vec<BarInstance>>,
}

impl Primitive for BarsPrimitive {
    type Pipeline = BarsPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _bounds: &iced::Rectangle,
        _viewport: &Viewport,
    ) {
        let start = Instant::now();
        queue.write_buffer(
            &pipeline.buffer,
            0,
            bytemuck::cast_slice(self.instances.as_slice()),
        );
        pipeline.count = self.instances.len() as u32;
        PREPARE_MS
            .lock()
            .unwrap()
            .push(start.elapsed().as_secs_f64() * 1000.0);
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        let start = Instant::now();
        render_pass.set_pipeline(&pipeline.pipeline);
        render_pass.set_vertex_buffer(0, pipeline.buffer.slice(..));
        render_pass.draw(0..6, 0..pipeline.count);
        PAINT_MS
            .lock()
            .unwrap()
            .push(start.elapsed().as_secs_f64() * 1000.0);
        true
    }
}

#[derive(Debug)]
struct BarsProgram {
    instances: Arc<Vec<BarInstance>>,
}

impl Program<Message> for BarsProgram {
    type State = ();
    type Primitive = BarsPrimitive;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: iced::mouse::Cursor,
        _bounds: iced::Rectangle,
    ) -> Self::Primitive {
        BarsPrimitive {
            instances: self.instances.clone(),
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Slide(f32),
    Opened(iced::window::Id),
}

struct App {
    windows: Vec<iced::window::Id>,
    range: f32,
    cursor: f32,
    frames: u32,
    printed: bool,
    instances: Arc<Vec<BarInstance>>,
}

fn cjk_font_bytes() -> Option<Vec<u8>> {
    let path = std::env::var("SPIKE_CJK_FONT")
        .unwrap_or_else(|_| "/System/Library/Fonts/Supplemental/Arial Unicode.ttf".to_owned());
    std::fs::read(path).ok()
}

fn open_window(size: iced::Size, position: iced::Point) -> (iced::window::Id, Task<Message>) {
    let (id, task) = iced::window::open(iced::window::Settings {
        size,
        position: iced::window::Position::Specific(position),
        ..Default::default()
    });
    (id, task.map(Message::Opened))
}

fn boot() -> (App, Task<Message>) {
    let series = make_lod_series(100, 1500);
    let instances = Arc::new(build_instances(&series));
    let (a, open_a) = open_window(iced::Size::new(720.0, 640.0), iced::Point::new(20.0, 80.0));
    let (b, open_b) = open_window(iced::Size::new(720.0, 520.0), iced::Point::new(760.0, 80.0));

    (
        App {
            windows: vec![a, b],
            range: 30.0,
            cursor: 0.0,
            frames: 0,
            printed: false,
            instances,
        },
        Task::batch([open_a, open_b]),
    )
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Tick => {
            app.frames += 1;
            app.cursor = (app.cursor + 0.15) % 60.0;
            if app.frames >= TARGET_FRAMES && !app.printed {
                app.printed = true;
                print_metrics();
                let mut tasks: Vec<Task<Message>> = app
                    .windows
                    .iter()
                    .map(|id| iced::window::close(*id))
                    .collect();
                tasks.push(iced::exit());
                return Task::batch(tasks);
            }
            Task::none()
        }
        Message::Slide(value) => {
            app.range = value;
            Task::none()
        }
        Message::Opened(_) => Task::none(),
    }
}

fn view(app: &App, window: iced::window::Id) -> Element<'_, Message> {
    let title = if app.windows.first() == Some(&window) {
        "窗口 A（主）"
    } else {
        "窗口 B（联动）"
    };

    let content = column![
        text(title).size(20),
        text(format!(
            "共享时间范围: {:.1}s    共享光标: {:.1}s",
            app.range, app.cursor
        )),
        text("拖动任意窗口的滑块，另一窗口应同步；进度条为共享光标。"),
        slider(0.0..=60.0, app.range, Message::Slide),
        progress_bar(0.0..=1.0, app.cursor / 60.0),
        Shader::new(BarsProgram {
            instances: app.instances.clone()
        })
        .width(Length::Fill)
        .height(Length::Fill),
    ]
    .spacing(10);

    container(content)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn print_metrics() {
    println!(
        "{{\"framework\":\"iced\",\"bench\":\"multi-window\",\"windows\":2,\"instances\":150000}}"
    );
    let prepare = PREPARE_MS.lock().unwrap().clone();
    let paint = PAINT_MS.lock().unwrap().clone();
    println!("{}", summarize("iced-multi-prepare", prepare));
    println!("{}", summarize("iced-multi-paint", paint));
}

fn main() -> iced::Result {
    let builder = iced::daemon(boot, update, view)
        .theme(iced::Theme::Dark)
        .subscription(|_| iced::time::every(Duration::from_millis(16)).map(|_| Message::Tick));

    let builder = match cjk_font_bytes() {
        Some(bytes) => builder
            .font(bytes)
            .default_font(iced::Font::with_name("Arial Unicode MS")),
        None => builder,
    };

    builder.run()
}
