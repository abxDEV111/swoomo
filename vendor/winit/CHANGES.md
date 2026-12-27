# What Swoomo changed in winit

This is [winit](https://github.com/rust-windowing/winit) 0.30.13, under the Apache License 2.0, which is in `LICENSE`. The original is at <https://crates.io/crates/winit/0.30.13>.

**Why:** the recording bar must stay at its place above all other windows (R9). On KDE, Sway and Hyprland, only a "layer" can do that (`wlr-layer-shell`), and winit cannot make one. There has been [a request to add it](https://github.com/rust-windowing/winit/pull/4044) since December 2024. Once winit has it, this folder can go.

**Added**

- `src/platform_impl/linux/wayland/window/role.rs`: a window is either a usual one or a layer. The rest of winit asks this file.
- `winit::platform::wayland::next_window_is_layer`: the next window becomes a layer, if the desktop has them.

**Changed for that**, all in `src/platform_impl/linux/wayland/`

- `window/mod.rs` and `window/state.rs` use `Role` and `Configure` from `role.rs` instead of the types of `sctk`. Minimising a layer takes it off the screen. `drag_window` and `drag_resize_window` say that a layer cannot do that.
- `state.rs` binds the layer shell. When a desktop closes a layer because its screen is gone, a new one takes its place.
- `event_loop/mod.rs` asks nobody to draw a window that the desktop has not answered yet.
- `mod.rs` shows `window` to the rest of the crate, and `src/platform/wayland.rs` passes the new function on.

**Left out**, because Swoomo runs only on Linux: the sources for other systems, the examples, tests, pictures and the change log.
