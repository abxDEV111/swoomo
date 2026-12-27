//! Drawing on the graphics card. The formulas are in scene.wgsl and
//! colors.wgsl.

use crate::film::{Film, Ready};
use crate::notes::{AllReady, Notes};
use crate::{Area, CursorImage, FilmOf, Format, LARGEST, MOST_LENSES, MOST_LIGHTS, MOST_RINGS, NoteImage, Plan, Scene, check, taps};
use anyhow::{Context, bail, ensure};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::sync::mpsc::{Receiver, channel};
use swoomo_media::Frame;
use wgpu::TextureFormat::{R8Unorm, R32Float, Rgba8Unorm, Rgba16Float};

/// Frames on the way at once.
pub const DEPTH: usize = 3;

/// The same as `Frame` in scene.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    from: [f32; 4],
    to: [f32; 4],
    inset_color: [f32; 4],
    card: [f32; 4],
    picture: [f32; 4],
    view: [f32; 4],
    cursor: [f32; 4],
    corners: [f32; 4],
    shadow: [f32; 4],
    counts: [i32; 4],
    trail: [f32; 4],
    rings: [[[f32; 4]; 2]; MOST_RINGS],
    dim: [f32; 4],
    lights: [[[f32; 4]; 3]; MOST_LIGHTS],
    source: [f32; 4],
    part: [f32; 4],
    lenses: [[[f32; 4]; 3]; MOST_LENSES],
}

/// A finished frame on its way back to the processor.
struct Reading {
    buffer: wgpu::Buffer,
    ready: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

/// The first thing that went wrong on the card.
type Failure = Arc<Mutex<Option<String>>>;

pub struct Gpu {
    name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    width: u32,
    height: u32,
    format: Format,
    pipeline: wgpu::RenderPipeline,
    /// For the screen, where red comes first.
    to_screen: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    frame: wgpu::Buffer,
    columns: wgpu::Texture,
    rows: wgpu::Texture,
    recording: Option<wgpu::Texture>,
    across: wgpu::RenderPipeline,
    /// The recording in the output's width, with how it was made: the columns
    /// and the rows that are ready.
    scaled: Option<(wgpu::Texture, taps::Taps, Range<u32>)>,
    /// The recording's picture in the video's format, on its way there.
    coded: Option<wgpu::Texture>,
    from_yuv: wgpu::RenderPipeline,
    to_yuv: wgpu::RenderPipeline,
    cursors: Arc<Vec<CursorImage>>,
    /// Sent to the card when first used.
    pointers: Vec<Option<wgpu::TextureView>>,
    nothing: wgpu::TextureView,
    /// L1. The picture behind the recording. Kept with it, so that no other one
    /// can get the same address.
    wall: Option<(Arc<NoteImage>, wgpu::TextureView)>,
    target: wgpu::Texture,
    /// The finished frame in the video's format.
    packed: Option<wgpu::Texture>,
    reading: VecDeque<Reading>,
    spare: Vec<wgpu::Buffer>,
    film: Option<Film>,
    notes: Option<Notes>,
    failure: Failure,
}

pub(crate) fn texture(d: &wgpu::Device, (width, height): (u32, u32), format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub(crate) const INPUT: wgpu::TextureUsages = wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::COPY_DST);

const OUTPUT: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT.union(wgpu::TextureUsages::COPY_SRC).union(wgpu::TextureUsages::TEXTURE_BINDING);

/// One triangle over the whole output.
fn pass(work: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, to: &wgpu::TextureView) {
    pass_rows(work, pipeline, group, to, None, true);
}

/// Without `clear`, everything is drawn over what is there.
pub(crate) fn begin<'a>(work: &'a mut wgpu::CommandEncoder, to: &wgpu::TextureView, clear: bool) -> wgpu::RenderPass<'a> {
    work.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: to,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    })
}

/// The same as `pass` for a part only: left, top, width and height.
pub(crate) fn pass_rows(work: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, to: &wgpu::TextureView, part: Option<(u32, u32, u32, u32)>, clear: bool) {
    let mut pass = begin(work, to, clear);
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    if let Some((x, y, width, height)) = part {
        pass.set_scissor_rect(x, y, width, height);
    }
    pass.draw(0..3, 0..1);
}

pub(crate) fn pipeline(d: &wgpu::Device, module: &wgpu::ShaderModule, entry: &str, layout: Option<&wgpu::BindGroupLayout>, target: wgpu::ColorTargetState) -> wgpu::RenderPipeline {
    let layout = layout.map(|l| d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { bind_group_layouts: &[Some(l)], ..Default::default() }));
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: layout.as_ref(),
        vertex: wgpu::VertexState { module, entry_point: Some("whole"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(target)] }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// Fills the first pixels and rows of a texture.
pub(crate) fn send(q: &wgpu::Queue, to: &wgpu::Texture, (width, height): (u32, u32), bytes: &[u8]) {
    let row = width * to.format().block_copy_size(None).unwrap_or(4);
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
    q.write_texture(to.as_image_copy(), bytes, layout, wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
}

impl taps::Taps {
    /// First the starting pixels, then one row for each weight.
    pub(crate) fn send(&self, q: &wgpu::Queue, to: &wgpu::Texture) {
        let n = self.first.len();
        let mut table: Vec<f32> = self.first.iter().map(|f| *f as f32).collect();
        table.resize(n * (self.count + 1), 0.0);
        for (x, w) in self.weights.chunks_exact(self.count).enumerate() {
            for (i, w) in w.iter().enumerate() {
                table[(i + 1) * n + x] = *w;
            }
        }
        send(q, to, (n as u32, self.count as u32 + 1), bytemuck::cast_slice(&table));
    }
}

/// U10. The graphics cards of this computer with their drivers, for a report.
pub fn cards() -> Vec<String> {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    d.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let instance = wgpu::Instance::new(d);
    // Plain OpenGL shows the same cards once more.
    let of = |b| {
        let all = pollster::block_on(instance.enumerate_adapters(b)).into_iter().map(|a| a.get_info()).filter(|i| i.device_type != wgpu::DeviceType::Cpu);
        let mut all: Vec<String> = all.map(|i| [i.name, i.driver, i.driver_info].into_iter().filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join(", ")).collect();
        all.dedup();
        all
    };
    let found = of(wgpu::Backends::VULKAN);
    if found.is_empty() { of(wgpu::Backends::GL) } else { found }
}

impl Gpu {
    /// Fails without a real graphics card: imitating one is slower than
    /// drawing on the processor directly.
    pub fn new(width: u32, height: u32, format: Format, cursors: Arc<Vec<CursorImage>>) -> anyhow::Result<Self> {
        let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
        d.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
        let instance = wgpu::Instance::new(d);
        // The strong card of a laptop with two takes longer to wake up, but an
        // export runs for a while.
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&options)).context("no graphics card found")?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            bail!("no graphics card, only {}", info.name);
        }
        let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() }))?;
        // Without this, any trouble with the card would end the program.
        let failure: Failure = Arc::default();
        let f = failure.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            f.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| e.to_string());
        }));
        let mut this = Self::with(device, queue, format!("{} ({:?})", info.name, info.backend), width, height, format, cursors)?;
        this.failure = failure;
        this.check()?;
        Ok(this)
    }

    /// Uses a device that already exists. Its owner looks after its errors.
    pub fn with(device: wgpu::Device, queue: wgpu::Queue, name: String, width: u32, height: u32, format: Format, cursors: Arc<Vec<CursorImage>>) -> anyhow::Result<Self> {
        let most = device.limits().max_texture_dimension_2d.min(LARGEST);
        format.check(width, height, most)?;
        ensure!(format.layout(width, height).1 <= most, "this graphics card cannot make videos this large");
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let picture = |binding| {
            entry(binding, wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            })
        };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[entry(0, uniform), picture(1), picture(2), picture(3), picture(4), picture(5), picture(6)],
        });
        let scene = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let colors = device.create_shader_module(wgpu::include_wgsl!("colors.wgsl"));
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of::<Numbers>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let table = |n| texture(&device, (n, taps::MOST as u32 + 1), R32Float, INPUT);
        let nothing = texture(&device, (1, 1), Rgba8Unorm, INPUT).create_view(&Default::default());
        let packed = (format == Format::Yuv).then(|| texture(&device, format.layout(width, height), R8Unorm, OUTPUT));
        Ok(Self {
            name,
            width,
            height,
            format,
            pipeline: pipeline(&device, &scene, "save", Some(&layout), Rgba8Unorm.into()),
            to_screen: pipeline(&device, &scene, "show", Some(&layout), Rgba8Unorm.into()),
            from_yuv: pipeline(&device, &colors, "from_yuv", None, Rgba8Unorm.into()),
            to_yuv: pipeline(&device, &colors, "to_yuv", None, R8Unorm.into()),
            across: pipeline(&device, &scene, "across", Some(&layout), Rgba16Float.into()),
            scaled: None,
            coded: None,
            packed,
            columns: table(width),
            rows: table(height),
            recording: None,
            pointers: cursors.iter().map(|_| None).collect(),
            cursors,
            nothing,
            wall: None,
            target: texture(&device, (width, height), Rgba8Unorm, OUTPUT),
            layout,
            frame,
            reading: VecDeque::new(),
            spare: vec![],
            film: None,
            notes: None,
            failure: Failure::default(),
            device,
            queue,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> anyhow::Result<()> {
        match &*self.failure.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(why) => bail!("the graphics card reported: {why}"),
            None => Ok(()),
        }
    }

    pub fn waiting(&self) -> usize {
        self.reading.len()
    }

    /// Sends the recording's picture, and has the card convert it if needed.
    fn send_recording(&mut self, frame: &Frame, work: &mut wgpu::CommandEncoder) {
        let make = |old: Option<wgpu::Texture>, size: (u32, u32), format, usage| {
            old.filter(|t| (t.width(), t.height()) == size).unwrap_or_else(|| texture(&self.device, size, format, usage))
        };
        let to = make(self.recording.take(), frame.size(), Rgba8Unorm, INPUT | wgpu::TextureUsages::RENDER_ATTACHMENT);
        match frame {
            Frame::Bgrx(p) => send(&self.queue, &to, frame.size(), &p.data),
            Frame::Yuv(p) => {
                let coded = make(self.coded.take(), Format::Yuv.layout(p.width, p.height), R8Unorm, INPUT);
                send(&self.queue, &coded, (coded.width(), coded.height()), &p.data);
                pass(work, &self.from_yuv, &self.only(&self.from_yuv, &coded), &to.create_view(&Default::default()));
                self.coded = Some(coded);
            }
        }
        self.recording = Some(to);
    }

    /// The inputs of a step that reads one picture.
    fn only(&self, pipeline: &wgpu::RenderPipeline, from: &wgpu::Texture) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&from.create_view(&Default::default())) }],
        })
    }

    /// Replaces the pointer images.
    pub fn set_cursors(&mut self, cursors: Arc<Vec<CursorImage>>) {
        self.pointers = cursors.iter().map(|_| None).collect();
        self.cursors = cursors;
    }

    /// A picture that `show` can draw into, and a window can display.
    pub fn screen(&self) -> wgpu::Texture {
        texture(&self.device, (self.width, self.height), Rgba8Unorm, OUTPUT)
    }

    /// Draws for the screen. Nothing travels back from the card.
    pub fn show(&mut self, s: &Scene, recording: &Frame, changed: bool, film: FilmOf, to: &wgpu::TextureView) -> anyhow::Result<()> {
        let mut work = self.device.create_command_encoder(&Default::default());
        let group = self.prepare(s, recording, changed, &mut work)?;
        let (notes, film) = (self.prepare_notes(s), self.prepare_film(s, film, &mut work));
        self.layers(&mut work, &group, &notes, &film, to, true);
        self.queue.submit([work.finish()]);
        self.check()
    }

    /// Sends everything the scene needs to the card.
    fn prepare(&mut self, s: &Scene, recording: &Frame, changed: bool, work: &mut wgpu::CommandEncoder) -> anyhow::Result<wgpu::BindGroup> {
        check(s, recording, self.cursors.len())?;
        let plan = Plan::new(s, self.width, self.height, recording.size());
        plan.rows.send(&self.queue, &self.rows);
        if changed || self.recording.as_ref().is_none_or(|t| (t.width(), t.height()) != recording.size()) {
            self.send_recording(recording, work);
            // Its texture stays for reuse, but nothing in it counts any more.
            self.scaled.iter_mut().for_each(|s| s.2 = 0..0);
        }
        let (mut cursor, mut trail, mut copies) = ([0.0; 4], [0.0; 4], 1);
        if let Some(c) = s.cursor {
            let image = &self.cursors[c.image];
            if self.pointers[c.image].is_none() {
                let t = texture(&self.device, (image.width, image.height), Rgba8Unorm, INPUT);
                send(&self.queue, &t, (image.width, image.height), &image.rgba);
                self.pointers[c.image] = Some(t.create_view(&Default::default()));
            }
            cursor = [c.x - image.hot.0 * c.scale, c.y - image.hot.1 * c.scale, c.scale, 1.0];
            copies = c.copies(plan.zoom);
            trail = [c.trail.0, c.trail.1, c.alpha, 0.0];
        }
        match &s.wall {
            None => self.wall = None,
            Some(w) if self.wall.as_ref().is_some_and(|(old, _)| Arc::ptr_eq(old, w)) => {}
            Some(w) => {
                let small = w.at_most(self.device.limits().max_texture_dimension_2d);
                let i = small.as_ref().unwrap_or(w);
                let t = texture(&self.device, (i.width, i.height), Rgba8Unorm, INPUT);
                send(&self.queue, &t, (i.width, i.height), &i.rgba);
                self.wall = Some((w.clone(), t.create_view(&Default::default())));
            }
        }
        let mut rings = [[[0.0; 4]; 2]; MOST_RINGS];
        for (to, r) in rings.iter_mut().zip(&s.rings) {
            *to = [[r.x, r.y, r.radius, r.width], [r.color[0], r.color[1], r.color[2], r.alpha]];
        }
        let mut lights = [[[0.0; 4]; 3]; MOST_LIGHTS];
        for (to, l) in lights.iter_mut().zip(&s.lights) {
            *to = [[l.area.x, l.area.y, l.area.width, l.area.height], [l.corner, l.soft.max(1.0 / plan.zoom), l.part, 0.0], [l.edge.0, l.edge.1, 0.0, 0.0]];
        }
        let mut lenses = [[[0.0; 4]; 3]; MOST_LENSES];
        for (to, l) in lenses.iter_mut().zip(&s.lenses) {
            *to = [[l.x, l.y, l.radius, l.level], [l.line, l.alpha, l.rim, 0.0], [l.shadow.strength, l.shadow.blur.max(0.01), l.shadow.down, 0.0]];
        }
        let (across, down) = &plan.part;
        let color = |c: crate::Rgb| [c[0], c[1], c[2], 1.0];
        let area = |a: crate::Area| [a.x, a.y, a.width, a.height];
        let numbers = Numbers {
            from: color(s.background[0]),
            to: color(s.background[1]),
            inset_color: color(s.inset_color),
            card: area(s.card),
            picture: area(plan.picture),
            view: area(s.view),
            cursor,
            corners: [s.corner, plan.picture_corner, plan.zoom, f32::from(u8::from(s.wall.is_some()))],
            shadow: [s.shadow.strength, s.shadow.blur.max(0.01), s.shadow.down, 0.0],
            counts: [plan.columns.count as i32, plan.rows.count as i32, s.rings.len().min(MOST_RINGS) as i32, copies],
            trail,
            rings,
            dim: [s.dim, s.lights.len().min(MOST_LIGHTS) as f32, s.lenses.len().min(MOST_LENSES) as f32, 0.0],
            lights,
            source: area(s.source),
            part: [across.start, down.start, across.end, down.end].map(|v| v as f32),
            lenses,
        };
        self.queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&numbers));

        let from = self.recording.as_ref().context("no picture")?;
        let used = plan.rows.used();
        let ready = self.scaled.take().filter(|(t, ..)| t.height() == from.height());
        let ready = match ready {
            Some((t, columns, rows)) if columns == plan.columns && rows.start <= used.start && used.end <= rows.end => (t, columns, rows),
            old => {
                plan.columns.send(&self.queue, &self.columns);
                let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
                let to = old.map_or_else(|| texture(&self.device, (self.width, from.height()), Rgba16Float, usage), |o| o.0);
                let group = self.group(from, &self.nothing, from);
                pass_rows(work, &self.across, &group, &to.create_view(&Default::default()), Some((0, used.start, self.width, used.end - used.start)), true);
                (to, plan.columns, used)
            }
        };
        let pointer = s.cursor.and_then(|c| self.pointers[c.image].as_ref()).unwrap_or(&self.nothing);
        let group = self.group(&ready.0, pointer, from);
        self.scaled = Some(ready);
        Ok(group)
    }

    fn prepare_film(&mut self, s: &Scene, film: FilmOf, work: &mut wgpu::CommandEncoder) -> Option<Ready> {
        let (c, (image, new)) = (s.camera.as_ref()?, film?);
        let size = (self.width, self.height);
        self.film.get_or_insert_with(|| Film::new(&self.device, size)).prepare(&self.device, &self.queue, work, size, c, image, new)
    }

    fn prepare_notes(&mut self, s: &Scene) -> Option<AllReady> {
        if s.notes.is_empty() {
            self.notes.iter_mut().for_each(Notes::rest);
            return None;
        }
        let pointer = s.cursor.map(|c| {
            let (i, way) = (&self.cursors[c.image], (c.trail.0.abs() + 2.0 * c.scale, c.trail.1.abs() + 2.0 * c.scale));
            let (x, y) = (c.x - i.hot.0 * c.scale - way.0 / 2.0, c.y - i.hot.1 * c.scale - way.1 / 2.0);
            Area::new(x, y, i.width as f32 * c.scale + way.0, i.height as f32 * c.scale + way.1)
        });
        let notes = self.notes.get_or_insert_with(|| Notes::new(&self.device, &self.layout));
        Some(notes.prepare(&self.device, &self.queue, (self.width, self.height), s, pointer, self.width as f32 / s.view.width))
    }

    /// Everything, from the background to the camera and what lies above it.
    fn layers(&self, work: &mut wgpu::CommandEncoder, scene: &wgpu::BindGroup, notes: &Option<AllReady>, film: &Option<Ready>, to: &wgpu::TextureView, screen: bool) {
        let notes = self.notes.as_ref().zip(notes.as_ref());
        match notes {
            Some((n, r)) => n.below(work, r, scene, to, screen),
            // Much more usual, and faster in one go.
            None => pass(work, if screen { &self.to_screen } else { &self.pipeline }, scene, to),
        }
        if let (Some(f), Some(r)) = (&self.film, film) {
            f.draw(work, r, to, screen);
        }
        if let Some((n, r)) = notes {
            n.above(work, r, to, screen);
        }
    }

    /// `recording` may be scaled across already, and `original` is not.
    fn group(&self, recording: &wgpu::Texture, pointer: &wgpu::TextureView, original: &wgpu::Texture) -> wgpu::BindGroup {
        let views = [recording, &self.columns, &self.rows, original].map(|t| t.create_view(&Default::default()));
        let bind = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.frame.as_entire_binding() },
                bind(1, &views[0]),
                bind(2, &views[1]),
                bind(3, &views[2]),
                bind(4, pointer),
                bind(5, self.wall.as_ref().map_or(&self.nothing, |w| &w.1)),
                bind(6, &views[3]),
            ],
        })
    }

    pub fn draw(&mut self, s: &Scene, recording: &Frame, changed: bool, film: FilmOf) -> anyhow::Result<()> {
        ensure!(self.reading.len() < DEPTH, "too many frames on the way");
        let mut work = self.device.create_command_encoder(&Default::default());
        let group = self.prepare(s, recording, changed, &mut work)?;
        let (notes, film) = (self.prepare_notes(s), self.prepare_film(s, film, &mut work));
        self.layers(&mut work, &group, &notes, &film, &self.target.create_view(&Default::default()), false);
        let done = match &self.packed {
            Some(packed) => {
                pass(&mut work, &self.to_yuv, &self.only(&self.to_yuv, &self.target), &packed.create_view(&Default::default()));
                packed
            }
            None => &self.target,
        };
        let (row, rows) = self.format.layout(self.width, self.height);
        // Rows in a buffer start at multiples of this.
        let row = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.spare.pop().unwrap_or_else(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(row) * u64::from(rows),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        work.copy_texture_to_buffer(
            done.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            done.size(),
        );
        self.queue.submit([work.finish()]);
        let (tx, ready) = channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| drop(tx.send(r)));
        self.reading.push_back(Reading { buffer, ready });
        self.check()
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> anyhow::Result<()> {
        let r = self.reading.pop_front().context("no frame was drawn")?;
        loop {
            match r.ready.try_recv() {
                Ok(done) => break done.context("the graphics card lost a frame")?,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    let wait = wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(10)) };
                    self.device.poll(wait).context("the graphics card does not answer")?;
                }
                Err(e) => bail!("the graphics card lost a frame: {e}"),
            }
        }
        let row = self.format.layout(self.width, self.height).0 as usize;
        {
            let mapped = r.buffer.slice(..).get_mapped_range().context("cannot read a frame back")?;
            out.clear();
            for line in mapped.chunks_exact(row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize)) {
                out.extend_from_slice(&line[..row]);
            }
        }
        r.buffer.unmap();
        self.spare.push(r.buffer);
        Ok(())
    }
}
