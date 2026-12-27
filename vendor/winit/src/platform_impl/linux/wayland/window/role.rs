//! Not part of the original winit: added for Swoomo.
//!
//! What a window is for the desktop: a usual one, or a layer that covers the
//! screen above all others, through `wlr-layer-shell`. KDE, Sway and Hyprland
//! have it, and with it they neither tile the window nor put others over it.

use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use sctk::globals::GlobalData;
use sctk::reexports::client::protocol::wl_output::WlOutput;
use sctk::reexports::client::protocol::wl_seat::WlSeat;
use sctk::reexports::client::protocol::wl_surface::WlSurface;
use sctk::reexports::client::{Connection, Dispatch, Proxy, QueueHandle};
use sctk::reexports::csd_frame::WindowState;
use sctk::reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
use sctk::reexports::protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1 as Shell};
use sctk::reexports::protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{Anchor, Event, KeyboardInteractivity, ZwlrLayerSurfaceV1};
use sctk::shell::xdg::window::{DecorationMode, Window, WindowConfigure};
use sctk::shell::xdg::XdgSurface;
use sctk::shell::{Unsupported, WaylandSurface};

use crate::platform_impl::wayland::state::WinitState;
use crate::platform_impl::wayland::{make_wid, WindowId};

static NEXT: Mutex<Option<LayerRoom>> = Mutex::new(None);

/// What a layer covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerRoom {
    /// What the desktop's own bars leave free. It gets the keyboard after a click.
    Free,
    /// The whole screen. It has the keyboard for as long as it is there.
    Everything,
}

/// The next window of this program is to be a layer.
pub fn next_window_is_layer(room: LayerRoom) {
    *NEXT.lock().unwrap() = Some(room);
}

pub(super) fn take_next() -> Option<LayerRoom> {
    NEXT.lock().unwrap().take()
}

/// What the desktop asks of a window. Like the one of `sctk`, which cannot be
/// made here.
#[derive(Debug, Clone)]
pub struct Configure {
    pub new_size: (Option<NonZeroU32>, Option<NonZeroU32>),
    pub suggested_bounds: Option<(u32, u32)>,
    pub decoration_mode: DecorationMode,
    pub state: WindowState,
}

impl From<WindowConfigure> for Configure {
    fn from(c: WindowConfigure) -> Self {
        Self {
            new_size: c.new_size,
            suggested_bounds: c.suggested_bounds,
            decoration_mode: c.decoration_mode,
            state: c.state,
        }
    }
}

impl Configure {
    pub fn layer((width, height): (u32, u32)) -> Self {
        Self {
            new_size: (NonZeroU32::new(width), NonZeroU32::new(height)),
            suggested_bounds: None,
            decoration_mode: DecorationMode::Server,
            // The desktop alone says how large it is, as with these.
            state: WindowState::MAXIMIZED,
        }
    }

    pub fn is_maximized(&self) -> bool {
        self.state.contains(WindowState::MAXIMIZED)
    }

    pub fn is_fullscreen(&self) -> bool {
        self.state.contains(WindowState::FULLSCREEN)
    }

    pub fn is_resizing(&self) -> bool {
        self.state.contains(WindowState::RESIZING)
    }

    pub fn is_tiled(&self) -> bool {
        self.state.intersects(WindowState::TILED)
    }
}

#[derive(Clone)]
pub enum Role {
    Window(Window),
    Layer(Covering),
}

/// Desktops take a layer away together with its screen. Then it needs a new one.
/// The one of `sctk` cannot be replaced, because it takes the surface with it.
#[derive(Clone)]
pub struct Covering(Arc<Inner>);

struct Inner {
    surface: WlSurface,
    room: LayerRoom,
    layer: Mutex<Option<ZwlrLayerSurfaceV1>>,
}

impl Covering {
    pub fn new(room: LayerRoom, shell: &Shell, surface: WlSurface, queue: &QueueHandle<WinitState>) -> Self {
        let this = Self(Arc::new(Inner { surface, room, layer: Mutex::new(None) }));
        this.show(shell, queue);
        this
    }

    fn show(&self, shell: &Shell, queue: &QueueHandle<WinitState>) {
        let id = make_wid(&self.0.surface);
        let new = shell.get_layer_surface(
            &self.0.surface,
            None,
            Layer::Overlay,
            "swoomo".into(),
            queue,
            id,
        );
        new.set_anchor(Anchor::all());
        let everything = self.0.room == LayerRoom::Everything;
        new.set_exclusive_zone(if everything { -1 } else { 0 });
        if everything {
            new.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        } else if new.version() >= 4 {
            new.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        }
        *self.0.layer.lock().unwrap() = Some(new);
    }

    /// Nothing of it is on the screen any more.
    fn hide(&self) {
        if let Some(old) = self.0.layer.lock().unwrap().take() {
            old.destroy();
        }
        self.0.surface.attach(None, 0, 0);
        self.0.surface.commit();
    }

    /// The desktop has taken it away.
    pub fn again(&self, shell: &Shell, queue: &QueueHandle<WinitState>) {
        self.hide();
        self.show(shell, queue);
        self.0.surface.commit();
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(layer) = self.layer.get_mut().unwrap().take() {
            layer.destroy();
        }
        self.surface.destroy();
    }
}

impl Dispatch<Shell, GlobalData> for WinitState {
    fn event(_: &mut Self, _: &Shell, _: <Shell as Proxy>::Event, _: &GlobalData, _: &Connection, _: &QueueHandle<Self>) {
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, WindowId> for WinitState {
    fn event(state: &mut Self, layer: &ZwlrLayerSurfaceV1, event: Event, id: &WindowId, _: &Connection, queue: &QueueHandle<Self>) {
        match event {
            Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);
                state.configured(*id, Configure::layer((width, height)));
            },
            Event::Closed => state.layer_closed(*id, queue),
            _ => (),
        }
    }
}

/// Everything that winit asks of a window. A layer has no frame, no title, and
/// nobody moves it.
impl Role {
    pub fn window(&self) -> Option<&Window> {
        match self {
            Self::Window(w) => Some(w),
            Self::Layer(_) => None,
        }
    }

    pub fn wl_surface(&self) -> &WlSurface {
        match self {
            Self::Window(w) => w.wl_surface(),
            Self::Layer(l) => &l.0.surface,
        }
    }

    pub fn commit(&self) {
        self.wl_surface().commit();
    }

    pub fn set_buffer_scale(&self, scale: u32) -> Result<(), Unsupported> {
        match self {
            Self::Window(w) => w.set_buffer_scale(scale),
            Self::Layer(l) => {
                if l.0.surface.version() >= 3 {
                    l.0.surface.set_buffer_scale(scale as i32);
                }
                Ok(())
            },
        }
    }

    pub fn set_window_geometry(&self, x: i32, y: i32, width: i32, height: i32) {
        if let Self::Window(w) = self {
            w.xdg_surface().set_window_geometry(x, y, width, height);
        }
    }

    pub fn set_app_id(&self, id: String) {
        self.window().map(|w| w.set_app_id(id));
    }

    pub fn set_title(&self, title: &str) {
        self.window().map(|w| w.set_title(title));
    }

    pub fn set_fullscreen(&self, output: Option<&WlOutput>) {
        self.window().map(|w| w.set_fullscreen(output));
    }

    pub fn unset_fullscreen(&self) {
        self.window().map(|w| w.unset_fullscreen());
    }

    pub fn set_maximized(&self) {
        self.window().map(|w| w.set_maximized());
    }

    pub fn unset_maximized(&self) {
        self.window().map(|w| w.unset_maximized());
    }

    /// A layer cannot be minimised, and nothing could bring it back. It goes.
    pub fn set_minimized(&self) {
        match self {
            Self::Window(w) => w.set_minimized(),
            Self::Layer(l) => l.hide(),
        }
    }

    pub fn set_min_size(&self, size: Option<(u32, u32)>) {
        self.window().map(|w| w.set_min_size(size));
    }

    pub fn set_max_size(&self, size: Option<(u32, u32)>) {
        self.window().map(|w| w.set_max_size(size));
    }

    pub fn request_decoration_mode(&self, mode: Option<DecorationMode>) {
        self.window().map(|w| w.request_decoration_mode(mode));
    }

    pub fn resize(&self, seat: &WlSeat, serial: u32, edge: ResizeEdge) {
        self.window().map(|w| w.resize(seat, serial, edge));
    }

    pub fn move_(&self, seat: &WlSeat, serial: u32) {
        self.window().map(|w| w.move_(seat, serial));
    }

    pub fn show_window_menu(&self, seat: &WlSeat, serial: u32, position: (i32, i32)) {
        self.window().map(|w| w.show_window_menu(seat, serial, position));
    }
}
