//! How fast the graphics card draws for the editor's window.

use std::sync::Arc;
use std::time::Instant;
use swoomo_media::{Frame, Yuv};
use swoomo_render::{Area, CursorImage, Format, Gpu, Scene, Shadow};

fn main() -> anyhow::Result<()> {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    d.backends = wgpu::Backends::VULKAN;
    let adapter = pollster::block_on(wgpu::Instance::new(d).request_adapter(&Default::default()))?;
    println!("{}", adapter.get_info().name);
    let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() }))?;
    let (w, h) = (1280u32, 720u32);
    let cursor = CursorImage { width: 1, height: 1, hot: (0.0, 0.0), rgba: vec![0; 4] };
    let mut g = Gpu::with(device.clone(), queue, "test".into(), w, h, Format::Bgrx, Arc::new(vec![cursor]))?;
    let recording = Frame::Yuv(Yuv { data: vec![90; Yuv::len(1920, 1080)], width: 1920, height: 1080 });
    let screen = g.screen().create_view(&Default::default());
    for (name, view, changed) in [("zoomed 2x", 2.0, true), ("whole", 1.0, true), ("whole, same picture", 1.0, false), ("zoomed 2x", 2.0, true), ("zoomed 2x, same picture", 2.0, false)] {
        let (vw, vh) = (w as f32 / view, h as f32 / view);
        let s = Scene {
            background: [[0.3, 0.2, 0.8], [0.9, 0.4, 0.5]],
            wall: None,
            card: Area::new(71.0, 40.0, 1138.0, 640.0),
            corner: 9.0,
            inset: 0.0,
            inset_color: [0.0; 3],
            shadow: Shadow { strength: 0.5, blur: 27.0, down: 9.0 },
            source: Area::new(0.0, 0.0, 1920.0, 1080.0),
            view: Area::new((w as f32 - vw) / 2.0, (h as f32 - vh) / 2.0, vw, vh),
            dim: 0.0,
            lights: vec![],
            lenses: vec![],
            rings: vec![],
            cursor: None,
            notes: vec![],
            camera: None,
        };
        let start = Instant::now();
        for n in 0..400 {
            g.show(&s, &recording, changed, None, &screen)?;
            if n % 3 == 2 {
                device.poll(wgpu::PollType::wait_indefinitely())?;
            }
        }
        println!("{name}: {:.0} a second", 400.0 / start.elapsed().as_secs_f64());
    }
    Ok(())
}
