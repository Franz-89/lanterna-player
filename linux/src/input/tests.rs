use super::*;
use gtk::gdk;
use lanterna_core::input::{Platform, ROWS, When};

/// The GDK keys that give a key of the table: the first one is what most keyboards send.
fn gdk_keys(key: Key) -> Vec<gdk::Key> {
    match key {
        Key::Space => vec![gdk::Key::space],
        Key::Enter => vec![gdk::Key::Return, gdk::Key::KP_Enter],
        Key::Escape => vec![gdk::Key::Escape],
        Key::Backspace => vec![gdk::Key::BackSpace],
        Key::Tab => vec![gdk::Key::Tab, gdk::Key::ISO_Left_Tab],
        Key::Left => vec![gdk::Key::Left, gdk::Key::KP_Left],
        Key::Right => vec![gdk::Key::Right, gdk::Key::KP_Right],
        Key::Up => vec![gdk::Key::Up, gdk::Key::KP_Up],
        Key::Down => vec![gdk::Key::Down, gdk::Key::KP_Down],
        Key::PageUp => vec![gdk::Key::Page_Up, gdk::Key::KP_Page_Up],
        Key::PageDown => vec![gdk::Key::Page_Down, gdk::Key::KP_Page_Down],
        Key::Home => vec![gdk::Key::Home],
        Key::End => vec![gdk::Key::End],
        Key::Print => vec![gdk::Key::Print],
        Key::Menu => vec![gdk::Key::Menu],
        Key::F(1) => vec![gdk::Key::F1],
        Key::F(10) => vec![gdk::Key::F10],
        Key::F(11) => vec![gdk::Key::F11],
        Key::F(_) => Vec::new(),
        // `=` is the unshifted Plus key of most layouts, and so on.
        Key::Char('+') => vec![gdk::Key::plus, gdk::Key::equal, gdk::Key::KP_Add],
        Key::Char('-') => vec![gdk::Key::minus, gdk::Key::underscore, gdk::Key::KP_Subtract],
        Key::Char('?') => vec![gdk::Key::question, gdk::Key::slash],
        Key::Char('[') => vec![gdk::Key::bracketleft],
        Key::Char(']') => vec![gdk::Key::bracketright],
        Key::Char('<') => vec![gdk::Key::less],
        Key::Char('>') => vec![gdk::Key::greater],
        Key::Char(',') => vec![gdk::Key::comma],
        Key::Char('.') => vec![gdk::Key::period],
        // The keys of letters and digits are named after them.
        Key::Char(c) => [c, c.to_ascii_uppercase()]
            .iter()
            .filter_map(|c| gdk::Key::from_name(c.to_string()))
            .collect(),
    }
}

#[test]
fn every_key_of_the_table_is_reached() {
    for row in ROWS.iter().filter(|r| r.is_for_window(Platform::Linux)) {
        let keys = gdk_keys(row.chord.key);
        assert!(!keys.is_empty(), "{:?}", row.chord);
        for gdk_key in keys {
            let key = commands::to_key(gdk_key, 0);
            assert_eq!(key, Some(row.chord.key), "{gdk_key:?}");
            for scope in [KeyScope::Timed, KeyScope::Image] {
                if row.scope.matches(scope) {
                    let focus = row.when == When::Focused;
                    assert_eq!(
                        map_key(row.chord.key, row.chord.mods, focus, scope),
                        Some(row.command),
                        "{:?} {scope:?}",
                        row.chord
                    );
                }
            }
        }
    }
}

#[test]
fn the_keypad_types_the_digits_of_the_table() {
    assert_eq!(commands::to_key(gdk::Key::KP_7, 0), Some(Key::Char('7')));
}

#[test]
fn hints_are_in_the_language_of_the_interface() {
    i18n::set_language(i18n::Lang::En);
    let hint = menu_hint(&[Command::CycleRepeat], KeyScope::Timed);
    assert_eq!(hint.as_deref(), Some("Ctrl+R"));
    let slideshow = tooltip_key(Command::ToggleSlideshow, KeyScope::Image);
    assert_eq!(slideshow.as_deref(), Some("Space"));
}

#[test]
fn non_latin_layouts_use_the_latin_key_of_the_same_position() {
    // Russian: the key of Q gives "й", then Latin q in the other group.
    assert_eq!(
        first_latin(&[Some('й'), Some('Й'), Some('q'), Some('Q')]),
        Some('q')
    );
    assert_eq!(first_latin(&[Some('ς'), None, Some('W')]), Some('w'));
    assert_eq!(first_latin(&[Some('й'), None]), None);
    assert_eq!(first_latin(&[]), None);
}

#[test]
fn a_wheel_notch_is_one_step() {
    let mut w = WheelSteps::default();
    assert_eq!(w.push(-1.0), -1);
    assert_eq!(w.push(1.0), 1);
    assert_eq!(w.push(2.0), 2);
    assert_eq!(w.push(0.0), 0);
    assert_eq!(w.push(f64::NAN), 0);
}

#[test]
fn smooth_scrolling_accumulates_to_steps() {
    let mut w = WheelSteps::default();
    let per = SMOOTH_PIXELS_PER_STEP;
    assert_eq!(w.push(10.0 / per), 0);
    assert_eq!(w.push(20.0 / per), 0);
    assert_eq!(w.push(15.0 / per), 1, "45 px is one step");
    assert_eq!(w.push(35.0 / per), 1, "5 px left over plus 35 px");
    assert_eq!(w.push(10.0 / per), 0);
    assert_eq!(
        w.push(-30.0 / per),
        0,
        "the other way drops the 10 px left over"
    );
    assert_eq!(w.push(-10.0 / per), -1);
    w.push(30.0 / per);
    w.reset();
    assert_eq!(w.push(30.0 / per), 0);
}

#[test]
fn empty_state_keeps_plain_up_and_down() {
    let none = gdk::ModifierType::empty();
    assert!(commands::empty_state_owns_arrows(gdk::Key::Up, none));
    assert!(commands::empty_state_owns_arrows(gdk::Key::KP_Down, none));
    assert!(!commands::empty_state_owns_arrows(
        gdk::Key::Up,
        gdk::ModifierType::CONTROL_MASK
    ));
    assert!(!commands::empty_state_owns_arrows(gdk::Key::Left, none));
}
