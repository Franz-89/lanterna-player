//! The pages of the gear panel, the quick settings over the bar.

use super::text::Ctx;
use super::{
    Action, Entry, ItemKind, MenuState, PROJECTIONS, SleepMenu, SpeechMenu, build, speech, tracks,
};
use crate::ProjectionOverride;
use crate::common::messages;
use crate::input::{Platform, Texts};
use crate::media::profile::BarSet;
use crate::media::sleep::{SleepAction, SleepSetting};
use crate::model3d::{ModelLayer, ModelLayers};
use crate::settings::choices::slideshow_choices;

/// What the rows of the gear pages are built from, besides the track lists and the language: the open
/// panel is rebuilt when two of these differ. The apps fill it from what they already track.
#[derive(Debug, Clone, PartialEq)]
pub struct GearDeps {
    pub speed: f64,
    pub audio: Option<i64>,
    pub subtitle: Option<i64>,
    pub secondary: Option<i64>,
    /// The original of the translation on screen.
    pub original: Option<i64>,
    pub speech: SpeechMenu,
    pub chapter: Option<usize>,
    pub sleep: SleepMenu,
    pub casting: bool,
    pub rotation: u32,
    pub projection: Option<ProjectionOverride>,
    pub is_360: bool,
    pub slideshow_interval_secs: u32,
    /// The layers a model has on.
    pub model_layers: Option<ModelLayers>,
}

/// A page: the root list, or one it opens in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GearPage {
    Root,
    Speed,
    Subtitles,
    SecondarySubtitles,
    Audio,
    Chapters,
    Sleep,
    /// The pages of a picture.
    Rotate,
    View360,
    SlideshowInterval,
}

impl GearPage {
    /// The page Back returns to.
    pub const fn parent(self) -> Option<Self> {
        match self {
            GearPage::Root => None,
            GearPage::SecondarySubtitles => Some(GearPage::Subtitles),
            _ => Some(GearPage::Root),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GearRowKind {
    /// Opens a page; `value` is the choice made there.
    Page {
        target: GearPage,
        value: String,
    },
    /// Does something and closes the panel.
    Action {
        action: Action,
        kind: ItemKind,
        checked: bool,
    },
    Divider,
}

/// A row of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct GearRow {
    pub label: String,
    pub enabled: bool,
    pub kind: GearRowKind,
}

/// What a row is, whatever its label, its value and its check say: a row that stays the same row keeps the
/// keyboard focus when the page is built again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GearRowKey {
    Page(GearPage),
    /// The bits of the speed.
    Speed(u64),
    Audio(i64),
    Subtitle(Option<i64>),
    SecondarySubtitle(Option<i64>),
    ShowOriginal(i64),
    GenerateSubtitles,
    LoadSubtitles,
    Chapter(usize),
    SleepSetting(SleepSetting),
    SleepAction(SleepAction),
    Rotate(u32),
    /// The place of the mode in [`PROJECTIONS`].
    Projection(usize),
    ResetView,
    SlideshowInterval(u32),
    ModelLayer(ModelLayer),
}

impl GearRow {
    pub fn is_divider(&self) -> bool {
        matches!(self.kind, GearRowKind::Divider)
    }

    pub fn is_interactive(&self) -> bool {
        self.enabled && !self.is_divider()
    }

    /// The page the row opens.
    pub fn page(&self) -> Option<GearPage> {
        match self.kind {
            GearRowKind::Page { target, .. } => Some(target),
            _ => None,
        }
    }

    /// The choice a row that opens a page shows, when there is one.
    pub fn value(&self) -> Option<&str> {
        match &self.kind {
            GearRowKind::Page { value, .. } if !value.is_empty() => Some(value),
            _ => None,
        }
    }

    /// Whether a choice is the one made; `None` for a row that is not a choice.
    pub fn checked(&self) -> Option<bool> {
        match self.kind {
            GearRowKind::Action {
                kind: ItemKind::Radio | ItemKind::Check,
                checked,
                ..
            } => Some(checked),
            _ => None,
        }
    }

    /// `None` for a divider.
    pub fn key(&self) -> Option<GearRowKey> {
        use GearRowKey as K;
        let action = match &self.kind {
            GearRowKind::Page { target, .. } => return Some(K::Page(*target)),
            GearRowKind::Divider => return None,
            GearRowKind::Action { action, .. } => action,
        };
        match action {
            Action::Speed(speed) => Some(K::Speed(speed.to_bits())),
            Action::Audio(id) => Some(K::Audio(*id)),
            Action::Subtitle(id) => Some(K::Subtitle(*id)),
            Action::SecondarySubtitle(id) => Some(K::SecondarySubtitle(*id)),
            Action::ShowOriginalSubtitle(id) => Some(K::ShowOriginal(*id)),
            Action::SpeechToggle => Some(K::GenerateSubtitles),
            Action::LoadSubtitles => Some(K::LoadSubtitles),
            Action::Chapter(index) => Some(K::Chapter(*index)),
            Action::SleepSetting(setting) => Some(K::SleepSetting(*setting)),
            Action::SleepAction(action) => Some(K::SleepAction(*action)),
            Action::Rotate(degrees) => Some(K::Rotate(*degrees)),
            Action::Projection(choice) => PROJECTIONS
                .iter()
                .position(|(mode, _)| mode == choice)
                .map(K::Projection),
            Action::ResetView => Some(K::ResetView),
            Action::SlideshowInterval(secs) => Some(K::SlideshowInterval(*secs)),
            Action::ToggleModelLayer(layer) => Some(K::ModelLayer(*layer)),
            // No page lists the others.
            _ => None,
        }
    }
}

const DIVIDER: GearRow = GearRow {
    label: String::new(),
    enabled: false,
    kind: GearRowKind::Divider,
};

fn page_row(label: String, enabled: bool, target: GearPage, value: String) -> GearRow {
    GearRow {
        label,
        enabled,
        kind: GearRowKind::Page { target, value },
    }
}

/// The entries of a menu as rows; submenus are left out.
fn rows(entries: Vec<Entry>) -> Vec<GearRow> {
    entries
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Separator => Some(DIVIDER),
            Entry::Item {
                action,
                label,
                kind,
                checked,
                enabled,
                ..
            } => Some(GearRow {
                label,
                enabled,
                kind: GearRowKind::Action {
                    action,
                    kind,
                    checked,
                },
            }),
            Entry::Submenu { .. } => None,
        })
        .collect()
}

/// The title of `page` (the root has none) and its rows.
pub fn gear_page(
    page: GearPage,
    s: &MenuState,
    platform: Platform,
    text: Texts,
) -> (Option<String>, Vec<GearRow>) {
    let c = &Ctx::new(s, platform, text);
    let (title, rows) = match page {
        GearPage::Root => return (None, root(c)),
        GearPage::Speed => ("menu_speed", rows(build::speeds(c))),
        GearPage::Subtitles => ("menu_subtitles", subtitles(c)),
        GearPage::SecondarySubtitles => ("second_subtitle", rows(tracks::secondary_tracks(c))),
        GearPage::Audio => ("menu_audio", rows(tracks::audio_tracks(c))),
        GearPage::Chapters => ("acc_chapters", rows(build::chapters(c, false))),
        GearPage::Sleep => ("menu_sleep_timer", rows(build::sleep(c))),
        GearPage::Rotate => ("menu_rotate", rows(build::rotations(c))),
        GearPage::View360 => ("menu_360", rows(view360(c))),
        GearPage::SlideshowInterval => ("setting_slideshow_interval", rows(intervals(c))),
    };
    (Some(c.text(title)), rows)
}

/// Whether `page` still has a row that leads to it: a page that lost its reason (one audio track left, the file
/// without chapters) gives way to its parent.
pub fn gear_page_applies(page: GearPage, s: &MenuState, platform: Platform) -> bool {
    let can = s.facts.availability(platform);
    match page {
        GearPage::Audio => s.audio.len() > 1,
        GearPage::Chapters => !s.chapters.is_empty(),
        GearPage::Rotate => can.rotate,
        GearPage::View360 => can.view360,
        GearPage::SecondarySubtitles => {
            can.subtitles && s.subtitles.iter().any(|t| Some(t.id) != s.subtitle_current)
        }
        GearPage::Root
        | GearPage::Speed
        | GearPage::Subtitles
        | GearPage::Sleep
        | GearPage::SlideshowInterval => true,
    }
}

fn root(c: &Ctx) -> Vec<GearRow> {
    let s = c.s;
    // The root of a picture is its own; the bar tells which one the file has.
    match s.facts.profile.bar {
        BarSet::Picture => return picture_root(c),
        // The root of a model is its layers; a model without any has no gear (the bar greys it).
        BarSet::Model => return model_root(c),
        BarSet::Timeline | BarSet::Compact => {}
    }
    let mut items = vec![
        page_row(
            c.text("menu_speed"),
            c.can.speed,
            GearPage::Speed,
            c.say(|t| messages::speed_label(t, s.speed)),
        ),
        page_row(
            c.text("menu_subtitles"),
            c.can.subtitles,
            GearPage::Subtitles,
            subtitle_name(c, s.subtitle_current.or(s.secondary.current)),
        ),
    ];
    if s.audio.len() > 1 {
        let current = s.audio.iter().find(|t| Some(t.id) == s.audio_current);
        items.push(page_row(
            c.text("menu_audio"),
            true,
            GearPage::Audio,
            current.map_or_else(String::new, |t| t.label.clone()),
        ));
    }
    if !s.chapters.is_empty() {
        let current = s.chapter_current.filter(|i| *i < s.chapters.len());
        items.push(page_row(
            c.text("acc_chapters"),
            !s.facts.casting,
            GearPage::Chapters,
            current.map_or_else(String::new, |i| c.chapter_label(i)),
        ));
    }
    let sleep = match s.sleep.setting {
        SleepSetting::Minutes(m) => SleepSetting::Minutes(s.sleep.minutes_left.unwrap_or(m)),
        setting => setting,
    };
    items.push(page_row(
        c.text("menu_sleep_timer"),
        true,
        GearPage::Sleep,
        c.sleep_choice(sleep),
    ));
    items
}

fn picture_root(c: &Ctx) -> Vec<GearRow> {
    let s = c.s;
    let mut items = vec![page_row(
        c.text("menu_rotate"),
        c.can.rotate,
        GearPage::Rotate,
        format!("{}°", s.rotation),
    )];
    if s.facts.profile.view360 {
        let mode = PROJECTIONS
            .iter()
            .find(|(choice, _)| *choice == s.projection)
            .map_or("projection_auto", |(_, id)| id);
        items.push(page_row(
            c.text("menu_360"),
            c.can.view360,
            GearPage::View360,
            c.text(mode),
        ));
    }
    items.push(page_row(
        c.text("setting_slideshow_interval"),
        true,
        GearPage::SlideshowInterval,
        c.say(|t| messages::seek_step(t, s.slideshow_interval_secs)),
    ));
    items
}

/// The layers of the look the open model has, as check rows.
fn model_root(c: &Ctx) -> Vec<GearRow> {
    c.s.facts
        .model
        .map(|view| rows(build::model_layer_entries(c, view)))
        .unwrap_or_default()
}

fn subtitle_name(c: &Ctx, id: Option<i64>) -> String {
    c.s.subtitles
        .iter()
        .find(|t| Some(t.id) == id)
        .map_or_else(|| c.text("subtitles_none"), |t| t.label.clone())
}

fn subtitles(c: &Ctx) -> Vec<GearRow> {
    let mut items = rows(tracks::subtitle_tracks(c));
    items.push(DIVIDER);
    items.extend(rows(speech::gear_entry(c).into_iter().collect()));
    items.extend(rows(vec![Entry::plain(
        Action::LoadSubtitles,
        c.text("load_subtitles"),
        c.can.subtitles,
    )]));
    items.push(page_row(
        c.text("second_subtitle"),
        tracks::has_secondary(c),
        GearPage::SecondarySubtitles,
        subtitle_name(c, c.s.secondary.current),
    ));
    items
}

/// The 360 modes and, while the picture is a sphere, the way back to its first view.
fn view360(c: &Ctx) -> Vec<Entry> {
    let mut items = build::projections(c);
    if c.s.facts.is_360 {
        items.push(Entry::Separator);
        items.push(Entry::plain(Action::ResetView, c.text("reset_view"), true));
    }
    items
}

fn intervals(c: &Ctx) -> Vec<Entry> {
    let (values, selected) = slideshow_choices(c.s.slideshow_interval_secs);
    values
        .into_iter()
        .enumerate()
        .map(|(i, secs)| {
            Entry::radio(
                Action::SlideshowInterval(secs),
                c.say(|t| messages::seek_step(t, secs)),
                i == selected,
            )
        })
        .collect()
}
