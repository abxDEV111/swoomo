//! The stand-in for a recording, drawn to a texture that egui shows directly.

use eframe::egui::TextureId;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;

const SHADER: &str = r#"
struct P { time: f32, a: f32, b: f32, c: f32 }
@group(0) @binding(0) var<uniform> p: P;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) q: vec4f) -> @location(0) vec4f {
    let uv = q.xy / vec2f(1280.0, 720.0);
    let c = vec2f(0.5 + 0.35 * cos(p.time * 2.0), 0.5 + 0.35 * sin(p.time * 3.0));
    let d = distance(uv * vec2f(1.777, 1.0), c * vec2f(1.777, 1.0));
    let glow = smoothstep(0.12, 0.1, d);
    let grid = step(0.96, fract(uv.x * 32.0 + p.time)) * 0.15;
    return vec4f(vec3f(0.07, 0.08, 0.1) + vec3f(1.0, 0.48, 0.27) * glow + grid, 1.0);
}
"#;

pub struct Scene {
    pub id: TextureId,
    view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Scene {
    pub fn new(gpu: &RenderState) -> Self {
        let d = &gpu.device;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: None, compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: None, compilation_options: Default::default(), targets: &[Some(format.into())] }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let view = d.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 1280, height: 720, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }).create_view(&Default::default());
        let id = gpu.renderer.write().register_native_texture(d, &view, wgpu::FilterMode::Linear);
        Self { id, view, pipeline, uniform, bind }
    }

    pub fn draw(&self, gpu: &RenderState, time: f32) {
        gpu.queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[time, 0.0, 0.0, 0.0]));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([enc.finish()]);
    }
}
