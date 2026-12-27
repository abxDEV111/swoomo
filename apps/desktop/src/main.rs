//! Swoomo's window. The recording itself runs in another process, `swoomo`.

mod app;
mod bar;
mod desktop;
mod editor;
mod engine;
mod eye;
mod icons;
mod logo;
mod manage;
mod panels;
mod picker;
mod places;
mod projects;
mod report;
mod settings;
mod settings_window;
mod shelf;
mod shortcuts;
mod theme;
mod tray;
mod update;
mod videos;
mod wayland;
mod words;

use eframe::egui;
use std::path::PathBuf;
use swoomo_control::{Server, Who, send};
use winit::platform::wayland::LayerRoom;

const RENDERER: &str = "SWOOMO_RENDERER";

const HELP: &str = "\
Swoomo, a screen recorder with smooth zooms

  swoomo-app             open the recording bar
  swoomo-app --edit DIR  edit a recording
  swoomo-app --projects  show all recordings
  swoomo-app --record    start recording at once, with the last settings
  swoomo-app --report    print what helps to find a mistake, without names

For recording from a terminal, see `swoomo --help`.
";

#[derive(Default)]
struct Args {
    record: bool,
    /// Records a made-up screen, for tests.
    fake: bool,
    /// Opens a finished recording. Used when the app restarts itself.
    done: Option<PathBuf>,
    /// What to say about that recording, or what went wrong.
    note: Option<String>,
    /// Opens the editor instead of the bar.
    edit: Option<PathBuf>,
    /// U8. The same for the window with all projects.
    projects: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args::default();
    let mut all = std::env::args_os().skip(1);
    while let Some(v) = all.next() {
        match v.to_str() {
            Some("--record") => a.record = true,
            Some("--fake") => a.fake = true,
            Some("--done") => a.done = Some(all.next().ok_or("--done needs a project")?.into()),
            Some("--note") => a.note = all.next().map(|n| n.to_string_lossy().into_owned()),
            Some("--edit") => a.edit = Some(all.next().ok_or("--edit needs a recording\n")?.into()),
            Some("--projects") => a.projects = true,
            Some("--version") => {
                println!("swoomo-app {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            // U10. For `swoomo report`.
            Some("--report") => {
                words::follow(settings::Settings::load().language);
                print!("{}", report::Report::make().text(true));
                std::process::exit(0);
            }
            // U9. `swoomo install --undo` takes away what leads to a program
            // that is no longer there.
            Some("--forget") => {
                if shortcuts::gnome::added()
                    && let Err(e) = shortcuts::gnome::remove()
                {
                    eprintln!("the shortcuts of the desktop are still there: {e:#}");
                }
                std::process::exit(0);
            }
            _ => return Err(HELP.into()),
        }
    }
    Ok(a)
}

fn main() -> std::process::ExitCode {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            print!("{e}");
            return 2.into();
        }
    };
    report::start(if a.edit.is_some() { "editor" } else if a.projects { "projects" } else { "bar" });
    words::follow(settings::Settings::load().language);
    desktop::follow_scheme(theme::repaint);
    if let Some(p) = a.edit {
        return start(|gl| edit(&p, gl));
    }
    let who = if a.projects { Who::Projects } else { Who::App };
    let server = match Server::listen(who) {
        Ok(s) => s,
        Err(e) => {
            // Already open: bring that one to the front.
            return match send(who, if a.record { "toggle" } else { "show" }) {
                Ok(_) => 0.into(),
                Err(_) => {
                    eprintln!("swoomo-app: {e:#}");
                    1.into()
                }
            };
        }
    };
    if a.projects {
        return start(|gl| all_projects(server, gl));
    }
    start(|gl| run(a, server, gl))
}

/// Opens a window with the graphics card, or else with plain OpenGL.
fn start(run: impl FnOnce(bool) -> eframe::Result) -> std::process::ExitCode {
    let gl = std::env::var(RENDERER).is_ok_and(|v| v == "gl");
    if gl {
        ignore_stale_glx_error();
    }
    let Err(e) = run(gl) else { return 0.into() };
    if gl {
        eprintln!("swoomo-app: cannot open a window: {e}");
        return 1.into();
    }
    // A process can open its event loop only once, so the second try with
    // plain OpenGL needs a fresh one.
    use std::os::unix::process::CommandExt;
    let again = desktop::this_app().args(std::env::args_os().skip(1)).env(RENDERER, "gl").exec();
    eprintln!("swoomo-app: cannot open a window: {e}; {again:?}");
    1.into()
}

/// Without a graphics card, plain OpenGL is about ten times faster.
fn needs_card(cc: &eframe::CreationContext) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if cc.wgpu_render_state.as_ref().is_some_and(|g| g.adapter.get_info().device_type == eframe::wgpu::DeviceType::Cpu) {
        return Err("no graphics card".into());
    }
    Ok(())
}

fn edit(project: &std::path::Path, gl: bool) -> eframe::Result {
    let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    // Tests choose the size of the window themselves.
    let large = std::env::var_os("SWOOMO_WINDOW").is_none_or(|v| v != "usual");
    // Pictures that wait in a queue come later than their sound.
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("{name} - Swoomo"))
        .with_app_id("swoomo")
        .with_icon(logo::window_icon())
        // For when someone makes it smaller.
        .with_inner_size(editor::SIZE)
        .with_min_inner_size(editor::LEAST_SIZE);
    // Not on X11, not even `false`: it has no effect on a window that nobody has
    // seen yet, and CentOS 7 ends the program over it. `start_large` does it there.
    if large && !engine::on_x11() {
        viewport = viewport.with_maximized(true);
    }
    let options = eframe::NativeOptions {
        renderer: if gl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        viewport,
        centered: true,
        persist_window: false,
        wgpu_options,
        ..Default::default()
    };
    eframe::run_native(
        "swoomo",
        options,
        Box::new(move |cc| {
            needs_card(cc)?;
            if large {
                desktop::start_large(cc);
            }
            Ok(Box::new(editor::Editor::new(cc, project)?))
        }),
    )
}

/// U8.
fn all_projects(server: Server, gl: bool) -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer: if gl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("{} - Swoomo", words::projects().title))
            .with_app_id("swoomo")
            .with_icon(logo::window_icon())
            .with_inner_size(projects::SIZE)
            .with_min_inner_size(projects::LEAST_SIZE),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "swoomo",
        options,
        Box::new(move |cc| {
            needs_card(cc)?;
            Ok(Box::new(projects::Projects::new(cc, server)))
        }),
    )
}

fn run(a: Args, server: Server, gl: bool) -> eframe::Result {
    let x11 = engine::on_x11();
    let cover = if x11 { None } else { wayland::can_cover() };
    if cover == Some(wayland::Cover::Layer) {
        wayland::next_covers(LayerRoom::Free);
    }
    let (size, place) = app::first_window();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Swoomo")
        .with_app_id("swoomo")
        .with_icon(logo::window_icon())
        .with_inner_size(size)
        .with_decorations(false)
        .with_transparent(true)
        // Creating a fixed-size window with plain OpenGL crashes the X11
        // library of CentOS 7. `App` fixes the size a moment later.
        .with_resizable(cover.is_some() || (x11 && gl))
        .with_maximized(cover == Some(wayland::Cover::Usual))
        .with_always_on_top();
    if let Some(p) = place {
        viewport = viewport.with_position(p);
    }
    let options = eframe::NativeOptions {
        renderer: if gl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        viewport,
        persist_window: false,
        ..Default::default()
    };
    let start = engine::Start { fake: a.fake, record: a.record, done: a.done, note: a.note };
    eframe::run_native(
        "swoomo",
        options,
        Box::new(move |cc| {
            needs_card(cc)?;
            Ok(Box::new(app::App::new(cc, server, start)))
        }),
    )
}

/// The start of Xlib's `XErrorEvent`.
#[repr(C)]
struct XError {
    kind: std::ffi::c_int,
    display: *mut std::ffi::c_void,
    resource: std::ffi::c_ulong,
    serial: std::ffi::c_ulong,
    code: u8,
    request: u8,
    minor: u8,
}

/// Mesa 18.3 (Debian 10, CentOS 7) sends a late error about an old GL context.
/// winit treats any X error as fatal, so drop this one: an extension request
/// (128 and up) with GLX minor code 16, `X_GLXVendorPrivate`.
fn ignore_stale_glx_error() {
    winit::platform::x11::register_xlib_error_hook(Box::new(|_, event| {
        // SAFETY: Xlib passes a valid XErrorEvent for the length of the call.
        let e = unsafe { &*event.cast::<XError>() };
        e.request >= 128 && e.minor == 16
    }));
}
