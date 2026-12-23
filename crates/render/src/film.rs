//! L6. The camera's picture, over the finished frame.

use crate::gpu::{INPUT, pass_rows, pipeline, send, texture};
use crate::{Area, CameraAt, taps};
use std::ops::Range;
use swoomo_media::Image;
use wgpu::TextureFormat::{R32Float, Rgba8Unorm, Rgba16Float};

/// Numbers both ways of drawing share, worked out once per frame.
pub struct FilmPlan {
    /// The output pixels that the picture touches.
    pub x: Range<u32>,
    pub y: Range<u32>,
    pub columns: taps::Taps,
    pub rows: taps::Taps,
}

impl FilmPlan {
    /// None when nothing of it can be seen.
    pub fn new(c: &CameraAt, out: (u32, u32), film: (u32, u32)) -> Option<Self> {
        let range = |at: f32, size: f32, most: u32| {
            let (a, b) = ((at.floor() - 1.0).clamp(0.0, most as f32) as u32, ((at + size).ceil() + 1.0).clamp(0.0, most as f32) as u32);
            (a < b).then_some(a..b)
        };
        let axis = |out: &Range<u32>, at: f32, size: f32, from: f32, part: f32, whole: u32| {
            let (from, part) = (f64::from(from) * f64::from(whole), f64::from(part) * f64::from(whole));
            let step = part / f64::from(size);
            let first = (from.floor().max(0.0) as u32).min(whole - 1);
            let last = ((from + part).ceil() as u32).clamp(first + 1, whole);
            taps::Taps::new(out.end - out.start, from + (f64::from(out.start) - f64::from(at)) * step, step, first..last)
        };
        let (a, s) = (c.area, c.source);
        let (x, y) = (range(a.x, a.width, out.0)?, range(a.y, a.height, out.1)?);
        let mut columns = axis(&x, a.x, a.width, if c.mirror { 1.0 - s.x - s.width } else { s.x }, s.width, film.0);
        if c.mirror {
            columns.flip(film.0);
        }
        Some(Self { rows: axis(&y, a.y, a.height, s.y, s.height, film.1), columns, x, y })
    }
}

/// The same as `Look` in camera.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    area: [f32; 4],
    corner: [f32; 4],
    shadow: [f32; 4],
    counts: [i32; 4],
}

/// Made when the first camera picture comes.
pub struct Film {
    layout: wgpu::BindGroupLayout,
    across: wgpu::RenderPipeline,
    save: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
    numbers: wgpu::Buffer,
    columns: wgpu::Texture,
    rows: wgpu::Texture,
    picture: Option<wgpu::Texture>,
    /// The picture in the output's width, with the columns it was made with and
    /// the rows that are ready.
    scaled: Option<(wgpu::Texture, taps::Taps, Range<u32>)>,
}

/// One camera picture that is ready to be drawn.
pub struct Ready {
    group: wgpu::BindGroup,
    /// Left, top, width and height of what changes.
    part: (u32, u32, u32, u32),
}

impl Film {
    pub fn new(d: &wgpu::Device, (width, height): (u32, u32)) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let picture = |binding| {
            entry(binding, wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            })
        };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[entry(0, uniform), picture(1), picture(2), picture(3)] });
        let module = d.create_shader_module(wgpu::include_wgsl!("camera.wgsl"));
        let over = wgpu::ColorTargetState { format: Rgba8Unorm, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL };
        let numbers = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of::<Numbers>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let table = |n| texture(d, (n, taps::MOST as u32 + 1), R32Float, INPUT);
        Self {
            across: pipeline(d, &module, "across", Some(&layout), Rgba16Float.into()),
            save: pipeline(d, &module, "save", Some(&layout), over.clone()),
            show: pipeline(d, &module, "show", Some(&layout), over),
            layout,
            numbers,
            columns: table(width),
            rows: table(height),
            picture: None,
            scaled: None,
        }
    }

    fn group(&self, d: &wgpu::Device, picture: &wgpu::Texture) -> wgpu::BindGroup {
        let views = [picture, &self.columns, &self.rows].map(|t| t.create_view(&Default::default()));
        let bind = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: self.numbers.as_entire_binding() }, bind(1, &views[0]), bind(2, &views[1]), bind(3, &views[2])],
        })
    }

    /// Sends what is needed to the card.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(&mut self, d: &wgpu::Device, q: &wgpu::Queue, work: &mut wgpu::CommandEncoder, out: (u32, u32), c: &CameraAt, film: &Image, new: bool) -> Option<Ready> {
        let plan = FilmPlan::new(c, out, (film.width, film.height))?;
        let size = (film.width, film.height);
        let old = self.picture.take().filter(|t| (t.width(), t.height()) == size);
        let new = new || old.is_none();
        let picture = old.unwrap_or_else(|| texture(d, size, Rgba8Unorm, INPUT));
        if new {
            send(q, &picture, size, &film.data);
        }
        plan.rows.send(q, &self.rows);
        let numbers = Numbers {
            area: [c.area.x, c.area.y, c.area.width, c.area.height],
            corner: [c.corner, c.alpha, plan.x.start as f32, plan.y.start as f32],
            shadow: [c.shadow.strength, c.shadow.blur.max(0.01), c.shadow.down, 0.0],
            counts: [plan.columns.count as i32, plan.rows.count as i32, 0, 0],
        };
        q.write_buffer(&self.numbers, 0, bytemuck::bytes_of(&numbers));
        let old = self.scaled.take().filter(|s| s.0.height() == film.height);
        let used = plan.rows.used();
        let scaled = match old {
            Some((t, columns, ready)) if !new && columns == plan.columns && ready.start <= used.start && used.end <= ready.end => (t, columns, ready),
            old => {
                plan.columns.send(q, &self.columns);
                let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
                let to = old.map_or_else(|| texture(d, (out.0, film.height), Rgba16Float, usage), |o| o.0);
                let group = self.group(d, &picture);
                let part = Some((0, used.start, plan.x.end - plan.x.start, used.end - used.start));
                pass_rows(work, &self.across, &group, &to.create_view(&Default::default()), part, true);
                (to, plan.columns, used)
            }
        };
        let group = self.group(d, &scaled.0);
        self.scaled = Some(scaled);
        self.picture = Some(picture);
        let reach = if c.shadow.strength > 0.0 { c.shadow.blur + c.shadow.down.abs() + 1.0 } else { 0.0 };
        let around = Area::new(c.area.x - reach, c.area.y - reach, c.area.width + 2.0 * reach, c.area.height + 2.0 * reach);
        let (x0, y0) = ((around.x.floor() - 1.0).clamp(0.0, out.0 as f32) as u32, (around.y.floor() - 1.0).clamp(0.0, out.1 as f32) as u32);
        let (x1, y1) = (((around.x + around.width).ceil() + 1.0).clamp(0.0, out.0 as f32) as u32, ((around.y + around.height).ceil() + 1.0).clamp(0.0, out.1 as f32) as u32);
        Some(Ready { group, part: (x0, y0, x1 - x0, y1 - y0) })
    }

    /// Draws it over what is in `to`.
    pub fn draw(&self, work: &mut wgpu::CommandEncoder, r: &Ready, to: &wgpu::TextureView, screen: bool) {
        pass_rows(work, if screen { &self.show } else { &self.save }, &r.group, to, Some(r.part), false);
    }
}
