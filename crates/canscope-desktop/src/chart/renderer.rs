use std::sync::Arc;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use egui::PaintCallbackInfo;
use egui_wgpu::{CallbackResources, ScreenDescriptor};
use wgpu::{CommandBuffer, CommandEncoder, Device, Queue, RenderPass};

use crate::bench::BenchMetrics;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct LodInstance {
    pub x_ndc: f32,
    pub y_min_ndc: f32,
    pub y_max_ndc: f32,
    pub half_width_ndc: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub struct ChartRenderer {
    instances: Arc<[LodInstance]>,
    revision: u64,
    layout_revision: u64,
    target_format: wgpu::TextureFormat,
    metrics: Option<Arc<BenchMetrics>>,
}

impl ChartRenderer {
    pub fn new(
        instances: Vec<LodInstance>,
        revision: u64,
        layout_revision: u64,
        target_format: wgpu::TextureFormat,
        metrics: Option<Arc<BenchMetrics>>,
    ) -> Self {
        Self {
            instances: Arc::from(instances),
            revision,
            layout_revision,
            target_format,
            metrics,
        }
    }
}

struct ChartRendererResources {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    buffer_size: u64,
    instance_count: u32,
    revision: u64,
    layout_revision: u64,
    target_format: wgpu::TextureFormat,
}

impl egui_wgpu::CallbackTrait for ChartRenderer {
    fn prepare(
        &self,
        device: &Device,
        queue: &Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<CommandBuffer> {
        let started = self.metrics.as_ref().map(|_| Instant::now());
        let mut pipeline_created = false;
        let mut buffer_allocated = false;
        let mut buffer_written = false;
        let required_size =
            (self.instances.len().max(1) * std::mem::size_of::<LodInstance>()) as u64;
        let required_capacity = required_size.next_power_of_two();
        if let Some(resources) = callback_resources.get_mut::<ChartRendererResources>() {
            if resources.target_format != self.target_format {
                resources.pipeline = create_pipeline(device, self.target_format);
                resources.target_format = self.target_format;
                pipeline_created = true;
            }
            if resources.revision != self.revision
                || resources.layout_revision != self.layout_revision
            {
                if required_capacity > resources.buffer_size {
                    resources.buffer = create_instance_buffer(device, required_capacity);
                    resources.buffer_size = required_capacity;
                    buffer_allocated = true;
                }
                if !self.instances.is_empty() {
                    queue.write_buffer(&resources.buffer, 0, bytemuck::cast_slice(&self.instances));
                    buffer_written = true;
                }
                resources.instance_count = self.instances.len() as u32;
                resources.revision = self.revision;
                resources.layout_revision = self.layout_revision;
            }
        } else {
            let buffer = create_instance_buffer(device, required_capacity);
            if !self.instances.is_empty() {
                queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&self.instances));
                buffer_written = true;
            }
            callback_resources.insert(ChartRendererResources {
                pipeline: create_pipeline(device, self.target_format),
                buffer,
                buffer_size: required_capacity,
                instance_count: self.instances.len() as u32,
                revision: self.revision,
                layout_revision: self.layout_revision,
                target_format: self.target_format,
            });
            pipeline_created = true;
            buffer_allocated = true;
        }
        if let Some(metrics) = &self.metrics {
            metrics.record_gpu_resource_changes(pipeline_created, buffer_allocated, buffer_written);
        }
        if let (Some(metrics), Some(started)) = (&self.metrics, started) {
            metrics.record_prepare(started.elapsed());
        }
        Vec::new()
    }

    fn paint(
        &self,
        info: PaintCallbackInfo,
        render_pass: &mut RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let started = self.metrics.as_ref().map(|_| Instant::now());
        if let Some(resources) = callback_resources.get::<ChartRendererResources>() {
            if resources.instance_count > 0 {
                let rect = info.viewport_in_pixels();
                render_pass.set_viewport(
                    rect.left_px as f32,
                    rect.top_px as f32,
                    rect.width_px as f32,
                    rect.height_px as f32,
                    0.0,
                    1.0,
                );
                render_pass.set_pipeline(&resources.pipeline);
                render_pass.set_vertex_buffer(0, resources.buffer.slice(..));
                render_pass.draw(0..6, 0..resources.instance_count);
            }
        }
        if let (Some(metrics), Some(started)) = (&self.metrics, started) {
            metrics.record_paint(started.elapsed());
        }
    }
}

fn create_instance_buffer(device: &Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("canscope-chart-lod-instance-buffer"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_pipeline(device: &Device, target_format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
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
    @location(3) half_width_ndc: f32,
    @location(4) color: vec4<f32>,
) -> VertexOutput {
    var xs = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    var ys = array<f32, 6>(-1.0, 1.0, -1.0, 1.0, -1.0, 1.0);
    let y = select(y_min_ndc, y_max_ndc, ys[vertex_index] > 0.0);
    var out: VertexOutput;
    out.position = vec4<f32>(x_ndc + xs[vertex_index] * half_width_ndc, y, 0.0, 1.0);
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

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("canscope-chart-lod-layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                        format: wgpu::VertexFormat::Float32,
                        offset: 12,
                        shader_location: 3,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 16,
                        shader_location: 4,
                    },
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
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
    })
}
