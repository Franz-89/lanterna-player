//! What the parts do, and how a change becomes one step to undo.

use super::layout::{CHANNELS, EFFECTS, ORIENTATIONS, SHAPES, TABS};
use super::sliders::Slider;
use super::{Channel, EditPanel, EditRequest, Page, PartId, Tab, Wish};
use crate::engine::player::EditSave;
use crate::image::edit::{Adjustments, Crop, Curve, Effect, Ratio, Shape, crop_inside, fit_shape};

/// What a part of a group of choices stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Choice {
    Tab(Tab),
    Shape(Option<Ratio>),
    /// True for a tall frame.
    Orientation(bool),
    Channel(Channel),
    Effect(Effect),
}

/// The group of choices a part belongs to: one stop of the keyboard, whose arrows choose.
pub(super) fn group(id: PartId) -> Option<&'static [PartId]> {
    [
        &TABS[..],
        &SHAPES[..],
        &ORIENTATIONS[..],
        &CHANNELS[..],
        &EFFECTS[..],
    ]
    .into_iter()
    .find(|group| group.contains(&id))
}

pub(super) const fn choice(id: PartId) -> Option<Choice> {
    Some(match id {
        PartId::TabCrop => Choice::Tab(Tab::Crop),
        PartId::TabLight => Choice::Tab(Tab::Light),
        PartId::TabColor => Choice::Tab(Tab::Color),
        PartId::TabCurves => Choice::Tab(Tab::Curves),
        PartId::TabEffects => Choice::Tab(Tab::Effects),
        PartId::ShapeFree => Choice::Shape(None),
        PartId::ShapeOriginal => Choice::Shape(Some(Ratio::Original)),
        PartId::ShapeSquare => Choice::Shape(Some(Ratio::Square)),
        PartId::ShapeFourThree => Choice::Shape(Some(Ratio::FourThree)),
        PartId::ShapeThreeTwo => Choice::Shape(Some(Ratio::ThreeTwo)),
        PartId::ShapeSixteenNine => Choice::Shape(Some(Ratio::SixteenNine)),
        PartId::Landscape => Choice::Orientation(false),
        PartId::Portrait => Choice::Orientation(true),
        PartId::ChannelAll => Choice::Channel(Channel::All),
        PartId::ChannelRed => Choice::Channel(Channel::Red),
        PartId::ChannelGreen => Choice::Channel(Channel::Green),
        PartId::ChannelBlue => Choice::Channel(Channel::Blue),
        PartId::EffectNone => Choice::Effect(Effect::None),
        PartId::EffectBlackWhite => Choice::Effect(Effect::BlackWhite),
        PartId::EffectSepia => Choice::Effect(Effect::Sepia),
        PartId::EffectWarm => Choice::Effect(Effect::Warm),
        PartId::EffectCool => Choice::Effect(Effect::Cool),
        PartId::EffectVintage => Choice::Effect(Effect::Vintage),
        _ => return None,
    })
}

impl EditPanel {
    /// The choice is the one of its group.
    pub(super) fn chosen(&self, choice: Choice) -> bool {
        match choice {
            Choice::Tab(tab) => self.tab == tab,
            Choice::Shape(ratio) => self.ratio == ratio,
            Choice::Orientation(portrait) => self.portrait == portrait,
            Choice::Channel(channel) => self.channel == channel,
            Choice::Effect(effect) => self.state.adjustments.effect == effect,
        }
    }

    pub(super) fn enabled(&self, id: PartId) -> bool {
        let (state, a) = (&self.state, &self.state.adjustments);
        match id {
            PartId::Landscape | PartId::Portrait => {
                !matches!(self.ratio, None | Some(Ratio::Original | Ratio::Square))
            }
            PartId::Enhance | PartId::AutoWhite | PartId::PickGray => state.analysis_ready,
            PartId::RemovePoint => self
                .point
                .is_some_and(|i| !self.curve(self.channel).is_end(i)),
            PartId::ResetCurve => !self.curve(self.channel).is_identity(),
            PartId::EffectAmount => a.effect != Effect::None,
            PartId::Undo => state.can_undo,
            PartId::Redo => state.can_redo,
            PartId::Reset => *a != Adjustments::default(),
            PartId::Overwrite => {
                self.can_overwrite.is_ok() && (state.dirty || *a != Adjustments::default())
            }
            _ => true,
        }
    }

    /// Presses a part, as a screen reader does. A slider, the graph and what is disabled do nothing.
    pub fn press(&mut self, id: PartId) -> Vec<EditRequest> {
        if self.has(id) && self.enabled(id) {
            self.activate(id)
        } else {
            Vec::new()
        }
    }

    /// Sets a slider to a value of its [`SliderRange`](super::SliderRange), as a screen reader does: one step.
    pub fn set_value(&mut self, id: PartId, value: f64) -> Vec<EditRequest> {
        match Slider::of(id) {
            Some(slider) if self.has(id) && self.enabled(id) && value.is_finite() => {
                self.set_slider(slider, value)
            }
            _ => Vec::new(),
        }
    }

    /// Closes the editor, or asks first when changes would be lost. While a save runs it closes after it.
    pub fn request_close(&mut self) -> Vec<EditRequest> {
        let mut out = self.finish();
        if self.state.saving {
            self.closing = true;
        } else if self.state.dirty {
            self.open_page(Page::Close);
        } else {
            out.push(EditRequest::Close);
        }
        out
    }

    pub(super) fn activate(&mut self, id: PartId) -> Vec<EditRequest> {
        let mut out = self.finish();
        if let Some(choice) = choice(id) {
            if let Some(a) = self.choose(choice, &mut out) {
                out.extend(self.step(a));
            }
            return out;
        }
        match id {
            PartId::Close => out.extend(self.request_close()),
            PartId::TurnLeft => out.extend(self.turn(false)),
            PartId::TurnRight => out.extend(self.turn(true)),
            PartId::Mirror => out.extend(self.whole(Adjustments::mirrored)),
            PartId::Enhance => self.ask(EditRequest::Enhance, &mut out),
            PartId::AutoWhite => self.ask(EditRequest::AutoWhite, &mut out),
            PartId::PickGray => {
                self.uncompare(&mut out);
                self.pick_gray(!self.picking, &mut out);
            }
            PartId::RemovePoint => out.extend(self.remove_point()),
            PartId::ResetCurve => {
                self.point = None;
                out.extend(self.step(self.with_curve(Curve::default())));
            }
            PartId::Undo => self.ask(EditRequest::Undo, &mut out),
            PartId::Redo => self.ask(EditRequest::Redo, &mut out),
            PartId::Reset => self.ask(EditRequest::Reset, &mut out),
            PartId::Compare => self.compare(!self.state.comparing, &mut out),
            PartId::SaveCopy => self.save(EditSave::Copy, &mut out),
            PartId::Overwrite => out.push(EditRequest::AskLosses),
            PartId::CancelSave => out.push(EditRequest::CancelSave),
            PartId::PageOverwrite => {
                self.close_page();
                self.save(EditSave::Overwrite, &mut out);
            }
            PartId::PageSaveCopy => {
                self.closing = self.page == Some(Page::Close);
                self.close_page();
                self.save(EditSave::Copy, &mut out);
            }
            PartId::PageDiscard => out.push(EditRequest::Close),
            PartId::PageBack => self.close_page(),
            _ => {}
        }
        out
    }

    /// Takes a choice. What it changes of the picture is given back, for a step or a run of keys.
    pub(super) fn choose(
        &mut self,
        choice: Choice,
        out: &mut Vec<EditRequest>,
    ) -> Option<Adjustments> {
        let mut a = self.state.adjustments.clone();
        match choice {
            Choice::Tab(tab) => {
                self.select_tab(tab, out);
                return None;
            }
            Choice::Channel(channel) => {
                if self.channel != channel {
                    self.channel = channel;
                    self.point = None;
                }
                return None;
            }
            Choice::Shape(None) => {
                self.ratio = None;
                self.wish = None;
                return None;
            }
            Choice::Shape(ratio) => {
                self.ratio = ratio;
                self.refit(&mut a);
            }
            Choice::Orientation(portrait) => {
                self.portrait = portrait;
                self.refit(&mut a);
            }
            Choice::Effect(effect) => a.effect = effect,
        }
        Some(a)
    }

    fn select_tab(&mut self, tab: Tab, out: &mut Vec<EditRequest>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.scroll = 0.0;
        let crop = tab == Tab::Crop;
        if self.state.crop_tool != crop {
            self.state.crop_tool = crop;
            out.push(EditRequest::CropTool(crop));
        }
        self.pick_gray(false, out);
        self.keep_valid();
    }

    pub(super) fn pick_gray(&mut self, on: bool, out: &mut Vec<EditRequest>) {
        if self.picking != on {
            self.picking = on;
            out.push(EditRequest::PickGray(on));
            self.keep_valid();
        }
    }

    /// Something the session does by itself.
    fn ask(&mut self, request: EditRequest, out: &mut Vec<EditRequest>) {
        self.uncompare(out);
        out.push(request);
        self.done();
    }

    fn save(&mut self, to: EditSave, out: &mut Vec<EditRequest>) {
        self.uncompare(out);
        out.push(EditRequest::Save(to));
        self.state.saving = true;
        self.done();
    }

    pub(super) fn open_page(&mut self, page: Page) {
        if self.page.is_none() {
            self.back = Some((self.focus, self.scroll));
        }
        self.page = Some(page);
        self.scroll = 0.0;
        self.focus = PartId::PageBack;
        self.keep_valid();
        self.show_focus();
    }

    pub(super) fn close_page(&mut self) {
        self.page = None;
        self.dropped.clear();
        if let Some((focus, scroll)) = self.back.take() {
            self.focus = focus;
            self.scroll = scroll;
        }
        self.keep_valid();
    }

    pub(super) fn compare(&mut self, on: bool, out: &mut Vec<EditRequest>) {
        if self.state.comparing != on {
            self.state.comparing = on;
            out.push(EditRequest::Compare(on));
        }
    }

    /// A change must be seen, so the original goes away first.
    pub(super) fn uncompare(&mut self, out: &mut Vec<EditRequest>) {
        self.compare(false, out);
    }

    /// The pointer starts to drag.
    pub(super) fn begin(&mut self, out: &mut Vec<EditRequest>) {
        self.uncompare(out);
        self.gesture = Some(self.state.adjustments.clone());
        out.push(EditRequest::BeginGesture);
    }

    /// Shows `a`, inside a gesture.
    pub(super) fn apply(&mut self, a: Adjustments, out: &mut Vec<EditRequest>) {
        let a = a.clamped();
        if a != self.state.adjustments {
            self.state.adjustments = a.clone();
            self.state.dirty = true;
            self.state.can_undo = true;
            self.state.can_redo = false;
            out.push(EditRequest::Set(a));
        }
    }

    /// Makes `a` one step of its own.
    pub(super) fn step(&mut self, a: Adjustments) -> Vec<EditRequest> {
        let mut out = self.finish();
        let a = a.clamped();
        if a != self.state.adjustments {
            self.uncompare(&mut out);
            out.push(EditRequest::BeginGesture);
            self.apply(a, &mut out);
            out.push(EditRequest::Commit);
        }
        self.done();
        out
    }

    /// Makes `a` part of the run of keys on `id`, which it opens when there is none.
    pub(super) fn nudge(&mut self, id: PartId, a: Adjustments) -> Vec<EditRequest> {
        let mut out = Vec::new();
        if self.run != Some(id) {
            out = self.settle();
        }
        let a = a.clamped();
        if a != self.state.adjustments {
            if self.run.is_none() {
                self.uncompare(&mut out);
                out.push(EditRequest::BeginGesture);
                self.run = Some(id);
            }
            self.apply(a, &mut out);
        }
        self.keep_valid();
        out
    }

    /// A run of key presses is open: the app calls [`EditPanel::settle`] when [`KEY_RUN`](super::KEY_RUN) has passed
    /// since the last key.
    pub fn settles(&self) -> bool {
        self.run.is_some()
    }

    /// Ends the run of key presses, which becomes one step to undo.
    pub fn settle(&mut self) -> Vec<EditRequest> {
        if self.run.take().is_none() {
            return Vec::new();
        }
        self.done();
        vec![EditRequest::Commit]
    }

    /// Ends whatever is open, before something else is done.
    pub(super) fn finish(&mut self) -> Vec<EditRequest> {
        let mut out = self.release();
        out.extend(self.settle());
        out
    }

    /// After a finished action: what went wrong before it is no longer worth saying.
    pub(super) fn done(&mut self) {
        self.message = None;
        self.keep_valid();
    }

    pub(super) fn with_slider(&mut self, slider: Slider, value: f64) -> Adjustments {
        let mut a = self.state.adjustments.clone();
        slider.set(&mut a, value);
        if slider == Slider::Straighten {
            self.refit(&mut a);
        }
        a
    }

    pub(super) fn set_slider(&mut self, slider: Slider, value: f64) -> Vec<EditRequest> {
        let a = self.with_slider(slider, value);
        self.step(a)
    }

    /// The shape the crop keeps.
    pub(super) fn shape(&self) -> Option<Shape> {
        self.ratio.map(|ratio| Shape {
            ratio,
            portrait: self.portrait,
        })
    }

    /// The crop the user made last, before a shape or an angle took from it.
    fn wanted(&self) -> Crop {
        let crop = self.state.adjustments.crop;
        match self.wish {
            Some(wish) if wish.made == crop => wish.wanted,
            _ => crop,
        }
    }

    /// Fits the crop to the shape and to the angle of `a`.
    fn refit(&mut self, a: &mut Adjustments) {
        let wanted = self.wanted();
        let turned = a.turned_size(self.source.0, self.source.1);
        let shaped = match self.shape() {
            Some(shape) => fit_shape(wanted, turned, shape),
            None => wanted,
        };
        let made = crop_inside(shaped, a.straighten, turned);
        a.crop = made;
        self.wish = Some(Wish { wanted, made });
    }

    /// The crop still has the shape that is kept. A crop made elsewhere, as an undone one, may not.
    pub(super) fn crop_has_shape(&self) -> bool {
        let Some(shape) = self.shape() else {
            return true;
        };
        let a = &self.state.adjustments;
        let turned = a.turned_size(self.source.0, self.source.1);
        let width = f64::from(a.crop.width) * f64::from(turned.0);
        let wanted = f64::from(a.crop.height) * f64::from(turned.1) * shape.aspect(turned);
        (width - wanted).abs() <= (width.max(wanted) * 0.01).max(1.5)
    }

    fn turn(&mut self, clockwise: bool) -> Vec<EditRequest> {
        self.portrait = !self.portrait;
        self.whole(|a| a.turned(clockwise))
    }

    /// Turns or mirrors the whole picture; the crop the user made goes along with the one that is shown.
    fn whole(&mut self, change: impl Fn(&Adjustments) -> Adjustments) -> Vec<EditRequest> {
        let wanted = Adjustments {
            crop: self.wanted(),
            ..self.state.adjustments.clone()
        };
        let a = change(&self.state.adjustments).clamped();
        self.wish = Some(Wish {
            wanted: change(&wanted).crop,
            made: a.crop,
        });
        self.step(a)
    }
}
