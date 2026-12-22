//! Renders off screen and reads back without stalling: each frame is copied to
//! one of three buffers and collected once the GPU has finished with it.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub const W: u32 = 1280;
pub const H: u32 = 720;
/// Frame number and slider value, little endian, padded to 16 bytes.
const HEADER: usize = 16;

const SHADER: &str = r#"
struct P { time: f32, slider: f32, pad: vec2f }
@group(0) @binding(0) var<uniform> p: P;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) q: vec4f) -> @location(0) vec4f {
    let uv = q.xy / vec2f(1280.0, 720.0);
    let c = vec2f(0.5 + 0.35 * cos(p.time * 2.0), 0.5 + 0.35 * sin(p.time * 3.0));
    let d = distance(uv * vec2f(1.777, 1.0), c * vec2f(1.777, 1.0));
    let glow = smoothstep(0.12 + p.slider * 0.002, 0.1, d);
    let grid = step(0.96, fract(uv.x * 32.0 + p.time)) * 0.15;
    return vec4f(vec3f(0.07, 0.08, 0.1) + vec3f(1.0, 0.48, 0.27) * glow + grid, 1.0);
}
"#;

/// Packs the picture as NV12 (BT.709, full range): four bytes per output pixel,
/// 720 rows of Y, then 360 rows of interleaved U and V.
const PACK: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
fn y(x: i32, row: i32) -> f32 {
    return dot(textureLoad(src, vec2i(x, row), 0).rgb, vec3f(0.2126, 0.7152, 0.0722));
}
fn uv(x: i32, row: i32) -> vec2f {
    let p = vec2i(x, row) * 2;
    let c = (textureLoad(src, p, 0) + textureLoad(src, p + vec2i(1, 0), 0)
        + textureLoad(src, p + vec2i(0, 1), 0) + textureLoad(src, p + vec2i(1, 1), 0)).rgb / 4.0;
    let l = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    return vec2f((c.b - l) / 1.8556, (c.r - l) / 1.5748) + 128.0 / 255.0;
}
@fragment fn fs(@builtin(position) q: vec4f) -> @location(0) vec4f {
    let p = vec2i(q.xy);
    if (p.y < 720) {
        let x = p.x * 4;
        return vec4f(y(x, p.y), y(x + 1, p.y), y(x + 2, p.y), y(x + 3, p.y));
    }
    let x = p.x * 2;
    return vec4f(uv(x, p.y - 720), uv(x + 1, p.y - 720));
}
"#;

struct Pending {
    buffer: wgpu::Buffer,
    done: Receiver<bool>,
    id: u32,
    slider: u32,
}

pub struct Gpu {
    pub name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    target: wgpu::Texture,
    pack: Option<(wgpu::RenderPipeline, wgpu::BindGroup, wgpu::Texture)>,
    free: Vec<wgpu::Buffer>,
    pending: VecDeque<Pending>,
}

impl Gpu {
    pub fn new(yuv: bool) -> Self {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).expect("device");
        let info = adapter.get_info();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let pipeline_for = |source: &str| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState { module: &module, entry_point: None, compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: None,
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = pipeline_for(SHADER);
        let buffer = |size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
        let uniform = buffer(16, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let free = (0..3).map(|_| buffer(if yuv { W * H * 3 / 2 } else { W * H * 4 } as u64, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST)).collect();
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let texture = |width, height| device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let target = texture(W, H);
        let pack = yuv.then(|| {
            let pipeline = pipeline_for(PACK);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&target.create_view(&Default::default())),
                }],
            });
            (pipeline, bind, texture(W / 4, H * 3 / 2))
        });
        Self { name: format!("{} ({:?})", info.name, info.backend), device, queue, pipeline, bind, uniform, target, pack, free, pending: VecDeque::new() }
    }

    /// Starts frame `id` and returns the newest finished one, if any.
    pub fn frame(&mut self, id: u32, slider: u32, time: f32) -> Option<Vec<u8>> {
        if let Some(buffer) = self.free.pop() {
            self.queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[time, slider as f32, 0.0, 0.0]));
            let mut enc = self.device.create_command_encoder(&Default::default());
            draw(&mut enc, &self.pipeline, &self.bind, &self.target);
            let out = match &self.pack {
                Some((pipeline, bind, packed)) => {
                    draw(&mut enc, pipeline, bind, packed);
                    packed
                }
                None => &self.target,
            };
            enc.copy_texture_to_buffer(
                out.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(out.width() * 4), rows_per_image: None },
                },
                out.size(),
            );
            self.queue.submit([enc.finish()]);
            let (tx, done) = channel();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r.is_ok()); });
            self.pending.push_back(Pending { buffer, done, id, slider });
        }
        self.device.poll(wgpu::PollType::Poll).expect("poll");
        let mut out = None;
        while let Some(p) = self.pending.front() {
            match p.done.try_recv() {
                Err(TryRecvError::Empty) => break,
                r => {
                    let p = self.pending.pop_front().unwrap();
                    if r == Ok(true) {
                        let map = p.buffer.slice(..).get_mapped_range().expect("mapped");
                        let mut v = Vec::with_capacity(HEADER + map.len());
                        v.extend_from_slice(bytemuck::cast_slice(&[p.id, p.slider, 0, 0]));
                        v.extend_from_slice(&map);
                        drop(map);
                        p.buffer.unmap();
                        out = Some(v);
                    }
                    self.free.push(p.buffer);
                }
            }
        }
        out
    }
}

fn draw(enc: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, bind: &wgpu::BindGroup, to: &wgpu::Texture) {
    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &to.create_view(&Default::default()),
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind, &[]);
    pass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes the packed frame as the page does and compares it with RGBA.
    #[test]
    fn packed_picture_matches_rgba() {
        let grab = |yuv| {
            let mut g = Gpu::new(yuv);
            (1..200).find_map(|i| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                g.frame(i, 50, 0.4)
            }).expect("frame")[HEADER..].to_vec()
        };
        let (rgba, nv12) = (grab(false), grab(true));
        let (w, h) = (W as usize, H as usize);
        assert_eq!((rgba.len(), nv12.len()), (w * h * 4, w * h * 3 / 2));
        // Even positions away from edges, where chroma is not averaged across a border.
        let mut checked = 0;
        for y in (0..h).step_by(18) {
            for x in (0..w).step_by(16) {
                let at = |x: usize, y: usize| &rgba[(y * w + x) * 4..][..3];
                let p = at(x, y);
                if [at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)].iter().any(|q| *q != p) {
                    continue;
                }
                let l = nv12[y * w + x] as f32;
                let c = &nv12[w * h + y / 2 * w + x..][..2];
                let (u, v) = (c[0] as f32 - 128.0, c[1] as f32 - 128.0);
                let got = [l + 1.5748 * v, l - 0.1873 * u - 0.4681 * v, l + 1.8556 * u];
                for (g, want) in got.iter().zip(p) {
                    assert!((g - *want as f32).abs() <= 3.0, "{x},{y}: {got:?} {p:?}");
                }
                checked += 1;
            }
        }
        assert!(checked > 1000, "only {checked} positions checked");
    }
}
