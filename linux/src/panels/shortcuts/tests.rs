use super::*;

/// Draws the panel over a stand-in for a video into PNG files in `dir`, to look at it. Called by
/// `app::tests::render_png`, which has initialised GTK.
pub(crate) fn render_png(dir: &str) {
    use gtk::prelude::*;
    use std::cell::RefCell;

    i18n::set_language(i18n::Lang::En);
    let widget: gtk::Widget = gtk::DrawingArea::new().upcast();
    for (w, h) in [(1280.0_f32, 720.0_f32), (800.0, 480.0)] {
        let at = crate::controls::layout::panel_rect(w, h, 47.0, ShortcutsPanel::width_for(w));
        let panel = shortcuts_panel(&widget, at.w, at.h, false);
        let snap = gtk::Snapshot::new();
        let backdrop = gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0);
        snap.append_color(&backdrop, &gtk::graphene::Rect::new(0.0, 0.0, w, h));
        let cache = RefCell::new(crate::draw::paint::Cache::new());
        let p = Painter::new(&snap, &widget, &cache);
        p.glass(at, theme::SETTINGS_RADIUS, theme::SETTINGS_BG);
        p.translate(at.x, at.y);
        draw(&panel, &p);
        let node = snap.to_node().expect("something was drawn");
        crate::platform::test_support::save_png(
            &node,
            &format!("{dir}/shortcuts-{}x{}.png", w as i32, h as i32),
        );
    }
}
