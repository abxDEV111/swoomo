//! E18, E19. Texts and shapes on the graphics card. Each one is a finished
//! picture that only has to be placed.

use crate::gpu::{INPUT, begin, pipeline, send, texture};
use crate::{Area, MOST_RINGS, NoteAt, NoteImage, Scene};
use std::num::NonZeroU64;
use std::sync::Arc;
use wgpu::TextureFormat::Rgba8Unorm;

/// Left, top, width and height of a part of the output.
type Part = (u32, u32, u32, u32);

/// Pictures that were not used for this many frames leave the card, and earlier
/// if all of them take more than this many bytes.
const KEPT: u64 = 60;
const MOST: u64 = 256 << 20;
/// How far apart the numbers of two of them stand in their buffer. This is
/// enough for every card.
const STEP: usize = 256;

/// The same as `Look` in notes.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Numbers {
    area: [f32; 4],
    clip: [f32; 4],
    look: [f32; 4],
}

/// Two pipelines: for a file, and for the screen.
struct Both([wgpu::RenderPipeline; 2]);

impl Both {
    fn get(&self, screen: bool) -> &wgpu::RenderPipeline {
        &self.0[usize::from(screen)]
    }
}

struct Sent {
    /// Kept, so that no other picture can get the same address.
    image: Arc<NoteImage>,
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
    used: u64,
}

/// Made when the first text or shape comes.
pub struct Notes {
    layout: wgpu::BindGroupLayout,
    note: Both,
    ground: Both,
    marks: Both,
    /// Of all that show, one after the other.
    numbers: wgpu::Buffer,
    sent: Vec<Sent>,
    frame: u64,
}

/// One that is ready to be drawn.
struct Ready {
    group: wgpu::BindGroup,
    part: Part,
    above: bool,
}

pub struct AllReady {
    all: Vec<Ready>,
    marks: Option<Part>,
}

/// The output pixels that something touches.
pub fn touched(a: Area, out: (u32, u32)) -> Option<Part> {
    let range = |at: f32, size: f32, most: u32| {
        let (a, b) = ((at.floor() - 1.0).clamp(0.0, most as f32) as u32, ((at + size).ceil() + 1.0).clamp(0.0, most as f32) as u32);
        (a < b).then_some((a, b - a))
    };
    let ((x, width), (y, height)) = (range(a.x, a.width, out.0)?, range(a.y, a.height, out.1)?);
    Some((x, y, width, height))
}

/// Around all clicks and the pointer. `pointer` is its place in the canvas.
fn marks(s: &Scene, pointer: Option<Area>, zoom: f32, out: (u32, u32)) -> Option<Part> {
    let ring = |r: &crate::Ring| { let reach = r.radius.max(r.width - r.radius); Area::new(r.x - reach, r.y - reach, 2.0 * reach, 2.0 * reach) };
    let all = s.rings.iter().take(MOST_RINGS).map(ring).chain(pointer);
    let a = all.reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Area::new(x, y, (a.x + a.width).max(b.x + b.width) - x, (a.y + a.height).max(b.y + b.height) - y)
    })?;
    touched(Area::new((a.x - s.view.x) * zoom, (a.y - s.view.y) * zoom, a.width * zoom, a.height * zoom), out)
}

fn room_for(d: &wgpu::Device, count: usize) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (count * STEP) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// What the shader needs for one of them. Which numbers count is said when it
/// is drawn.
fn group(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, numbers: &wgpu::Buffer, texture: &wgpu::Texture) -> wgpu::BindGroup {
    let one = wgpu::BufferBinding { buffer: numbers, offset: 0, size: NonZeroU64::new(size_of::<Numbers>() as u64) };
    d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(one) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())) },
        ],
    })
}

impl Notes {
    pub fn new(d: &wgpu::Device, scene: &wgpu::BindGroupLayout) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: None };
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[entry(0, uniform), entry(1, picture)] });
        let own = d.create_shader_module(wgpu::include_wgsl!("notes.wgsl"));
        let all = d.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let over = wgpu::ColorTargetState { format: Rgba8Unorm, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL };
        Self {
            note: Both(["save", "show"].map(|e| pipeline(d, &own, e, Some(&layout), over.clone()))),
            ground: Both(["save_ground", "show_ground"].map(|e| pipeline(d, &all, e, Some(scene), Rgba8Unorm.into()))),
            marks: Both(["save_marks", "show_marks"].map(|e| pipeline(d, &all, e, Some(scene), over.clone()))),
            layout,
            numbers: room_for(d, 16),
            sent: vec![],
            frame: 0,
        }
    }

    /// The picture on the card. It is sent when it is new.
    fn picture(&mut self, d: &wgpu::Device, q: &wgpu::Queue, image: &Arc<NoteImage>) -> wgpu::BindGroup {
        let at = self.sent.iter().position(|s| Arc::ptr_eq(&s.image, image)).unwrap_or_else(|| {
            let most = d.limits().max_texture_dimension_2d;
            let mut small = None;
            while let Some(i) = Some(small.as_ref().unwrap_or(image)).filter(|i: &&Arc<NoteImage>| i.width.max(i.height) > most) {
                small = Some(Arc::new(i.half()));
            }
            let i = small.as_ref().unwrap_or(image);
            let texture = texture(d, (i.width, i.height), Rgba8Unorm, INPUT);
            send(q, &texture, (i.width, i.height), &i.rgba);
            let group = group(d, &self.layout, &self.numbers, &texture);
            self.sent.push(Sent { image: image.clone(), texture, group, used: 0 });
            self.sent.len() - 1
        });
        self.sent[at].used = self.frame;
        self.sent[at].group.clone()
    }

    /// Sends what is needed to the card.
    pub fn prepare(&mut self, d: &wgpu::Device, q: &wgpu::Queue, out: (u32, u32), s: &Scene, pointer: Option<Area>, zoom: f32) -> AllReady {
        self.frame += 1;
        let shown: Vec<(&NoteAt, Part)> = s.notes.iter().filter_map(|n| Some((n, n.part(out)?))).collect();
        let bytes = shown.len() * STEP;
        if self.numbers.size() < bytes as u64 {
            self.numbers = room_for(d, shown.len().next_power_of_two());
            for s in &mut self.sent {
                s.group = group(d, &self.layout, &self.numbers, &s.texture);
            }
        }
        let mut numbers = vec![0; bytes];
        let all = shown.iter().zip(numbers.chunks_mut(STEP)).map(|((n, part), to)| {
            let (clip, corner) = n.clip_or_all(out);
            let four = |a: Area| [a.x, a.y, a.width, a.height];
            let one = Numbers { area: four(n.area), clip: four(clip), look: [n.alpha, corner, 0.0, 0.0] };
            to[..size_of::<Numbers>()].copy_from_slice(bytemuck::bytes_of(&one));
            Ready { group: self.picture(d, q, &n.image), part: *part, above: n.above }
        }).collect();
        if bytes > 0 {
            q.write_buffer(&self.numbers, 0, &numbers);
        }
        self.tidy();
        AllReady { all, marks: marks(s, pointer, zoom, out) }
    }

    /// Counts a frame without any, so that the pictures leave the card.
    pub fn rest(&mut self) {
        self.frame += 1;
        self.tidy();
    }

    fn tidy(&mut self) {
        let size = |s: &Sent| u64::from(s.texture.width()) * u64::from(s.texture.height()) * 4;
        let full = self.sent.iter().map(size).sum::<u64>() > MOST;
        let old = if full { self.frame } else { self.frame.saturating_sub(KEPT) };
        self.sent.retain(|s| s.used >= old);
    }

    /// Everything below the camera, in one go. A card needs much longer to begin
    /// again for each of them.
    pub fn below(&self, work: &mut wgpu::CommandEncoder, r: &AllReady, scene: &wgpu::BindGroup, to: &wgpu::TextureView, screen: bool) {
        let mut pass = begin(work, to, true);
        pass.set_pipeline(self.ground.get(screen));
        pass.set_bind_group(0, scene, &[]);
        pass.draw(0..3, 0..1);
        self.draw(&mut pass, r, false, screen);
        if let Some((x, y, width, height)) = r.marks {
            pass.set_pipeline(self.marks.get(screen));
            pass.set_bind_group(0, scene, &[]);
            pass.set_scissor_rect(x, y, width, height);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn above(&self, work: &mut wgpu::CommandEncoder, r: &AllReady, to: &wgpu::TextureView, screen: bool) {
        if r.all.iter().any(|n| n.above) {
            self.draw(&mut begin(work, to, false), r, true, screen);
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass, r: &AllReady, above: bool, screen: bool) {
        pass.set_pipeline(self.note.get(screen));
        for (i, n) in r.all.iter().enumerate().filter(|(_, n)| n.above == above) {
            let (x, y, width, height) = n.part;
            pass.set_bind_group(0, &n.group, &[(i * STEP) as u32]);
            pass.set_scissor_rect(x, y, width, height);
            pass.draw(0..3, 0..1);
        }
    }
}

impl NoteAt {
    /// Which pixels change. None when nothing of it can be seen.
    pub(crate) fn part(&self, out: (u32, u32)) -> Option<Part> {
        let (x, y, width, height) = touched(self.area, out).filter(|_| self.alpha > 0.0)?;
        let Some((clip, _)) = self.clip else { return Some((x, y, width, height)) };
        let (cx, cy, cw, ch) = touched(clip, out)?;
        let (l, t) = (x.max(cx), y.max(cy));
        let (r, b) = ((x + width).min(cx + cw), (y + height).min(cy + ch));
        (l < r && t < b).then(|| (l, t, r - l, b - t))
    }

    /// Without a clip, one that is larger than the output.
    pub(crate) fn clip_or_all(&self, out: (u32, u32)) -> (Area, f32) {
        self.clip.unwrap_or((Area::new(-9.0, -9.0, out.0 as f32 + 18.0, out.1 as f32 + 18.0), 0.0))
    }
}
