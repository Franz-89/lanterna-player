use super::*;
use crate::i18n::Lang;

fn tip(id: WidgetId, tweak: impl FnOnce(&mut ButtonState)) -> Option<String> {
    let mut view = ButtonState {
        has_subtitles: true,
        ..ButtonState::default()
    };
    tweak(&mut view);
    tooltip_for_widget(id, &view, &|cmd| {
        input::tooltip_key(cmd, input::KeyScope::Timed)
    })
}

fn image_tip(id: WidgetId, tweak: impl FnOnce(&mut ButtonState)) -> Option<String> {
    let mut view = ButtonState::default();
    tweak(&mut view);
    tooltip_for_widget(id, &view, &|cmd| {
        input::tooltip_key(cmd, input::KeyScope::Image)
    })
}

#[test]
fn picture_buttons_name_what_they_do_with_the_key_of_the_picture_scope() {
    i18n::set_language(Lang::En);
    assert_eq!(
        image_tip(WidgetId::Zoom, |_| {}).as_deref(),
        Some("Actual size (z)")
    );
    assert_eq!(
        image_tip(WidgetId::Zoom, |v| v.image_zoomed = true).as_deref(),
        Some("Fit (z)")
    );
    assert_eq!(
        image_tip(WidgetId::Rotate, |_| {}).as_deref(),
        Some("Rotate clockwise (r)")
    );
    assert_eq!(
        image_tip(WidgetId::Slideshow, |_| {}).as_deref(),
        Some("Start slideshow (Space)")
    );
    assert_eq!(
        image_tip(WidgetId::Slideshow, |v| v.slideshow = true).as_deref(),
        Some("Stop slideshow (Space)")
    );
    assert_eq!(
        image_tip(WidgetId::Info, |_| {}).as_deref(),
        Some("Information (i)")
    );
    assert_eq!(
        image_tip(WidgetId::Motion, |_| {}).as_deref(),
        Some("Play motion (l)")
    );
    assert_eq!(
        image_tip(WidgetId::Motion, |v| v.motion = true).as_deref(),
        Some("Stop motion (l)")
    );
    // The arrows move through the folder in the picture scope.
    assert_eq!(
        image_tip(WidgetId::Previous, |_| {}).as_deref(),
        Some("Previous file (\u{2190})")
    );
    assert_eq!(
        image_tip(WidgetId::Next, |_| {}).as_deref(),
        Some("Next file (\u{2192})")
    );
}

#[test]
fn bar_tooltips_include_key_from_bindings_and_localised_label() {
    i18n::set_language(Lang::It);
    let tip = |id| tip(id, |_| {});
    assert_eq!(
        tip(WidgetId::Fullscreen).as_deref(),
        Some("Schermo intero (f)")
    );
    assert_eq!(
        super::tests::tip(WidgetId::PlayPause, |v| v.paused = true).as_deref(),
        Some("Riproduci (k)")
    );
    assert_eq!(tip(WidgetId::Mute).as_deref(), Some("Disattiva audio (m)"));
    assert_eq!(tip(WidgetId::Subtitles).as_deref(), Some("Sottotitoli (c)"));
    assert_eq!(
        super::tests::tip(WidgetId::Subtitles, |v| v.has_subtitles = false).as_deref(),
        Some("Sottotitoli non disponibili")
    );
    assert_eq!(tip(WidgetId::Settings).as_deref(), Some("Impostazioni"));
    assert_eq!(
        tip(WidgetId::Pip).as_deref(),
        Some("Picture-in-Picture (i)")
    );
    assert_eq!(
        tip(WidgetId::Previous).as_deref(),
        Some("File precedente (p)")
    );
    assert_eq!(tip(WidgetId::Next).as_deref(), Some("File successivo (n)"));
    assert_eq!(
        tip(WidgetId::Elapsed).as_deref(),
        Some("Mostra il tempo rimanente")
    );
    assert_eq!(
        super::tests::tip(WidgetId::Total, |v| v.show_remaining = true).as_deref(),
        Some("Mostra il tempo trascorso")
    );
    assert_eq!(tip(WidgetId::Seek), None);
}

#[test]
fn the_play_button_names_what_it_will_do() {
    i18n::set_language(Lang::En);
    let play = |paused, ended| {
        tip(WidgetId::PlayPause, |v| {
            v.paused = paused;
            v.ended = ended;
        })
    };
    assert_eq!(play(false, false).as_deref(), Some("Pause (k)"));
    assert_eq!(play(true, false).as_deref(), Some("Play (k)"));
    assert_eq!(play(true, true).as_deref(), Some("Replay (k)"));
}
