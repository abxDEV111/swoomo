//! The list of all keys. It has a window of its own, and the settings show it.

use crate::theme::{button, colors, cut_off, dim, medium, sheet, title};
use crate::words::{editor as w, numbers};
use eframe::egui::{self, Label, ScrollArea, Sense, Ui, vec2};

/// A key, and what it does.
fn all() -> [(&'static str, &'static str); 32] {
    let w = w();
    [
        (w.key_space, w.key_space_does),
        (w.key_arrows, w.key_arrows_does),
        (w.key_comma, w.key_comma_does),
        (w.key_up, w.key_up_does),
        (w.key_shift_up, w.key_shift_up_does),
        (w.key_home, w.key_home_does),
        ("C", w.key_cut_does),
        ("Shift+C", w.key_cut_markers_does),
        (w.key_ctrl_click, w.key_ctrl_click_does),
        (w.key_pull, w.key_pull_does),
        ("Ctrl+A", w.key_all_does),
        (w.key_delete, w.key_delete_does),
        (w.key_brackets, w.key_brackets_does),
        ("Z", w.key_zoom_does),
        ("Shift+Z", w.key_automatic_does),
        ("T", w.key_text_does),
        ("Shift+T", w.key_title_does),
        ("H", w.key_highlight_does),
        ("B", w.key_blur_does),
        ("G", w.key_magnify_does),
        ("M", w.key_marker_does),
        (w.key_views, w.key_views_does),
        (w.key_plus, w.key_plus_does),
        ("F", w.key_whole_does),
        (w.key_wheel, w.key_wheel_does),
        (w.key_alt, w.key_alt_does),
        (w.key_tab, w.key_tab_does),
        ("Ctrl+Z", w.key_undo_does),
        ("Ctrl+Shift+Z", w.key_redo_does),
        ("Esc", w.key_escape_does),
        ("F2", w.key_rename_does),
        ("Ctrl+/", w.key_list_does),
    ]
}

/// All keys of the editor, and what they do.
pub fn key_table(ui: &mut Ui) {
    let font = medium(12.0);
    let width = |t: &str| ui.painter().layout_no_wrap(t.into(), font.clone(), colors().text).size().x + 14.0;
    let all = all().map(|(key, what)| (numbers().keys(key), what));
    let widest = all.iter().map(|k| width(&k.0)).fold(0.0, f32::max).min(ui.available_width() * 0.45);
    ui.spacing_mut().item_spacing = vec2(16.0, 7.0);
    for (key, what) in all {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(widest, 22.0), Sense::hover());
            let name = cut_off(ui, &key, font.clone(), colors().text, widest - 14.0);
            let body = r.with_max_x(r.left() + name.size().x + 14.0);
            ui.painter().rect_filled(body, 6.0, colors().raised);
            ui.painter().galley(body.center() - name.size() / 2.0, name, colors().text);
            ui.add(Label::new(dim(what)).wrap());
        });
    }
}

/// The list in a window. It is half as high as the one behind it, or a little
/// more if that is very low, and scrolls. Returns true when it should close.
pub fn help(ctx: &egui::Context) -> bool {
    const MARGIN: f32 = 20.0;
    /// The button below, and the space above it.
    const CLOSE: f32 = 48.0;
    const LEAST: f32 = 280.0;
    let m = egui::Modal::new(egui::Id::unique("keys")).frame(sheet(ctx).inner_margin(MARGIN)).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 2.0 * MARGIN - 24.0).min(600.0));
        let top = ui.cursor().top();
        title(ui, w().keys);
        ui.add_space(4.0);
        let head = ui.cursor().top() - top;
        let high = (ctx.content_rect().height() / 2.0).max(LEAST);
        ScrollArea::vertical().auto_shrink([false, true]).max_height(high - 2.0 * MARGIN - head - CLOSE).show(ui, |ui| {
            // Beside the bar that scrolls.
            ui.set_width(ui.available_width() - 12.0);
            key_table(ui);
        });
        ui.add_space(8.0);
        button(ui, w().close).clicked()
    });
    m.should_close() || m.inner
}
