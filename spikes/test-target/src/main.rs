//! Fullscreen window that changes every frame and flashes on each click.
//! Fullscreen makes window coordinates equal monitor coordinates.
//!
//! Usage: test-target [seconds]   (default 75; Esc quits)

use spike_common::{Csv, Marker, now_ns, run_dir};
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

struct App {
    end_ns: i64,
    window: Option<(Rc<Window>, Surface)>,
    frame: u64,
    clicks: u32,
    flash_until: u64,
    pointer: (f64, f64),
    frames_csv: Csv,
    clicks_csv: Csv,
}

impl App {
    fn draw(&mut self) -> anyhow::Result<()> {
        let Some((window, surface)) = &mut self.window else { return Ok(()) };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        let err = |e: softbuffer::SoftBufferError| anyhow::anyhow!("{e}");
        surface.resize(w, h).map_err(err)?;
        let mut buf = surface.buffer_mut().map_err(err)?;
        let (w, h) = (w.get() as usize, h.get() as usize);

        buf.fill(0x0018_1a1f);
        let bar = (self.frame as usize * 8) % w;
        for row in buf.chunks_exact_mut(w).skip(h / 2).take(40) {
            row[bar..(bar + 60).min(w)].fill(0x00ff_7a45);
        }
        if self.frame < self.flash_until {
            for row in buf.chunks_exact_mut(w).skip(h * 3 / 4).take(120) {
                row[w / 2 - 150..w / 2 + 150].fill(0x00ff_ffff);
            }
        }
        Marker { frame: self.frame as u16, clicks: self.clicks as u8 }.draw(&mut buf, w, h);
        window.pre_present_notify();
        buf.present().map_err(err)?;
        self.frames_csv.row(format_args!("{},{},{}", self.frame, now_ns(), self.clicks))?;
        self.frame += 1;
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Swoomo test target")
            .with_fullscreen(Some(Fullscreen::Borderless(None)));
        let window = Rc::new(el.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(window.clone()).expect("context");
        let surface = Surface::new(&ctx, window.clone()).expect("surface");
        window.request_redraw();
        self.window = Some((window, surface));
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.logical_key == Key::Named(NamedKey::Escape) => el.exit(),
            WindowEvent::CursorMoved { position, .. } => self.pointer = (position.x, position.y),
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                let t = now_ns();
                self.clicks += 1;
                self.flash_until = self.frame + 12;
                let b = match button {
                    MouseButton::Left => "left",
                    MouseButton::Right => "right",
                    MouseButton::Middle => "middle",
                    _ => "other",
                };
                let (x, y) = self.pointer;
                self.clicks_csv
                    .row(format_args!("{},{t},{x:.2},{y:.2},{b}", self.clicks))
                    .expect("write click");
            }
            WindowEvent::RedrawRequested => {
                self.draw().expect("draw");
                if now_ns() >= self.end_ns {
                    el.exit();
                } else if let Some((w, _)) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

fn main() -> anyhow::Result<()> {
    let secs: i64 = std::env::args().nth(1).map_or(Ok(75), |s| s.parse())?;
    let dir = run_dir()?;
    let start = now_ns();
    let mut app = App {
        end_ns: start + secs * 1_000_000_000,
        window: None,
        frame: 0,
        clicks: 0,
        flash_until: 0,
        pointer: (0.0, 0.0),
        frames_csv: Csv::create(&dir, "target_frames.csv", "frame,present_ns,clicks")?,
        clicks_csv: Csv::create(&dir, "target_clicks.csv", "click,received_ns,x,y,button")?,
    };
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(&mut app)?;
    app.frames_csv.flush()?;
    app.clicks_csv.flush()?;
    let secs = (now_ns() - start) as f64 / 1e9;
    println!("{} frames in {secs:.1} s = {:.1} fps, {} clicks", app.frame, app.frame as f64 / secs, app.clicks);
    Ok(())
}
