//! The bar's window on Wayland. Apps cannot say where their windows appear
//! there, and GNOME puts new ones into a corner. So the window covers the whole
//! screen instead: see-through, and open to clicks only where something is
//! drawn. The bar can then be anywhere in it.

use std::sync::OnceLock;
use swoomo_capture::x11::Area;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use winit::platform::wayland::{LayerRoom, next_window_is_layer};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

/// Whether this desktop has layers.
static LAYERS: OnceLock<bool> = OnceLock::new();

/// None of the events used here say anything of interest.
struct Deaf;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Deaf {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(Deaf: ignore WlCompositor);
delegate_noop!(Deaf: ignore WlRegion);

/// R9. How the bar's window can cover the screen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// As a usual window that is maximised. GNOME.
    Usual,
    /// As a layer above all windows. KDE, Sway and Hyprland have the layer shell,
    /// and some of them would tile a usual window.
    Layer,
}

pub fn can_cover() -> Option<Cover> {
    let ask = || -> anyhow::Result<Cover> {
        let conn = Connection::connect_to_env()?;
        let (globals, _) = registry_queue_init::<Deaf>(&conn)?;
        let layers = globals.contents().with_list(|l| l.iter().any(|g| g.interface == "zwlr_layer_shell_v1"));
        Ok(if layers { Cover::Layer } else { Cover::Usual })
    };
    ask().ok()
}

/// The next window lies above all others, where the desktop can do that.
pub fn next_covers(room: LayerRoom) {
    if *LAYERS.get_or_init(|| !crate::engine::on_x11() && can_cover() == Some(Cover::Layer)) {
        next_window_is_layer(room);
    }
}

/// Lets clicks through beside the bar.
pub struct Region {
    surface: WlSurface,
    compositor: WlCompositor,
    queue: EventQueue<Deaf>,
    conn: Connection,
}

impl Region {
    /// For the app's own window, which must outlive this.
    pub fn new(cc: &eframe::CreationContext) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = cc.display_handle().ok()?.as_raw() else { return None };
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else { return None };
        // SAFETY: both belong to the window that eframe has just made. eframe
        // closes it after it has dropped the app.
        let (conn, id) = unsafe {
            let conn = Connection::from_backend(Backend::from_foreign_display(display.display.as_ptr().cast()));
            (conn, ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()).ok()?)
        };
        let surface = WlSurface::from_id(&conn, id).ok()?;
        let (globals, queue) = registry_queue_init::<Deaf>(&conn).ok()?;
        let compositor = globals.bind(&queue.handle(), 1..=4, ()).ok()?;
        Some(Self { surface, compositor, queue, conn })
    }

    /// Only these parts take clicks, in points of the window. Counts from the
    /// next picture on.
    pub fn set(&self, parts: &[Area]) {
        let region = self.compositor.create_region(&self.queue.handle(), ());
        for a in parts {
            region.add(a.x, a.y, a.width as i32, a.height as i32);
        }
        self.surface.set_input_region(Some(&region));
        region.destroy();
        let _ = self.conn.flush();
    }
}
