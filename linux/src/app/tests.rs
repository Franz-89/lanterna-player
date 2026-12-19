/// Draws the start screen, the settings panel, the shortcuts panel, the playlist panel, the
/// bar with an A-B repeat and the Insta360 and DJI samples as 360 views into PNG files, to look at
/// them: needs a display, so it only runs on request
/// (`cargo test -- --ignored render_png`, in the GNOME session). GTK can be initialised on one
/// thread only, so all the renders run in this one test. The files go to `LANTERNA_PANEL_PNG`
/// (a folder, default `/tmp`).
#[test]
#[ignore = "needs a display; writes PNG files"]
fn render_png() {
    gtk::init().expect("a display");
    let dir = std::env::var("LANTERNA_PANEL_PNG").unwrap_or_else(|_| "/tmp".into());
    crate::panels::shortcuts::tests::render_png(&dir);
    crate::empty_state::widget::tests::render_png(&dir);
    crate::controls::layer::tests::render_png(&dir);
    crate::video::render_sphere_png(&dir);
}
