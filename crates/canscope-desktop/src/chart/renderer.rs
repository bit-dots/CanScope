use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use egui::PaintCallbackInfo;
use egui_wgpu::{CallbackResources, ScreenDescriptor};
use wgpu::{CommandBuffer, CommandEncoder, Device, Queue, RenderPass};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct LodInstance {
    pub x_ndc: f32,
    pub y_min_ndc: f32,
    pub y_max_ndc: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub struct ChartRenderer {
    instances: Arc<[LodInstance]>,
}

impl ChartRenderer {
    pub fn new(instances: Vec<LodInstance>) -> Self {
        Self {
            instances: Arc::from(instances),
        }
    }
}

struct ChartRendererResources {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    instance_count: u32,
}

impl egui_wgpu::CallbackTrait for ChartRenderer {
    fn prepare(
        &self,
        _device: &Device,
        _queue: &Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut CommandEncoder,
        _callback_resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        let shader = _device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("canscope-chart-lod"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @location(0) x_ndc: f32,
    @location(1) y_min_ndc: f32,
    @location(2) y_max_ndc: f32,
    @location(3) color: vec4<f32>,
) -> VertexOutput {
    var xs = array<f32, 6>(-0.003, -0.003, 0.003, -0.003, 0.003, 0.003);
    var ys = array<f32, 6>(-1.0, 1.0, -1.0, 1.0, -1.0, 1.0);
    let y = select(y_min_ndc, y_max_ndc, ys[vertex_index] > 0.0);
    var out: VertexOutput;
    out.position = vec4<f32>(x_ndc + xs[vertex_index], y, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_main(@location(0) color: vec4<f32>) -> @location(0) vec4<f32> {
    return color;
}
"#
                .into(),
            ),
        });

        let pipeline_layout = _device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("canscope-chart-lod-layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let pipeline = _device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("canscope-chart-lod-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LodInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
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
                            offset: 12,
                            shader_location: 3,
                        },
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8UnormSrgb,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let buffer = _device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("canscope-chart-lod-instance-buffer"),
            size: (self.instances.len().max(1) * std::mem::size_of::<LodInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !self.instances.is_empty() {
            _queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&self.instances));
        }
        _callback_resources.insert(ChartRendererResources {
            pipeline,
            buffer,
            instance_count: self.instances.len() as u32,
        });
        Vec::new()
    }

    fn paint(
        &self,
        info: PaintCallbackInfo,
        render_pass: &mut RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        if let Some(resources) = callback_resources.get::<ChartRendererResources>() {
            if resources.instance_count == 0 {
                return;
            }
            let pixels_per_point = info.pixels_per_point;
            let rect = info.viewport_in_pixels();
            render_pass.set_viewport(
                rect.left_px as f32,
                rect.top_px as f32,
                rect.width_px as f32,
                rect.height_px as f32,
                0.0,
                1.0,
            );
            let _ = pixels_per_point;
            render_pass.set_pipeline(&resources.pipeline);
            render_pass.set_vertex_buffer(0, resources.buffer.slice(..));
            render_pass.draw(0..6, 0..resources.instance_count);
        }
    }
}
