use std::rc::Rc;

use super::*;
use crate::image::edit::History;
use crate::image::save::{Dropped, EditError, Refusal};
use crate::panels::tests::{set_language, setting, t, t_in};
use crate::theme::SETTINGS_W;

mod curves;
mod frame;
mod keys;
mod look;
mod pages;
mod picture;
mod pointer;

const SIZE: (u32, u32) = (4000, 3000);
const TALL: f32 = 900.0;

fn texts() -> PanelTexts {
    PanelTexts {
        text: t,
        note_height: Rc::new(|text: &str, width: f32| {
            let line = |line: &str| (line.chars().count() as f32 * 7.0 / width).ceil() * 17.0;
            text.lines().map(line).sum()
        }),
        setting: setting(),
    }
}

/// The panel with an app around it that does what the requests say, with the history of the real session.
struct Bench {
    panel: EditPanel,
    history: History,
    saved: Adjustments,
    comparing: bool,
    crop_tool: bool,
    saving: bool,
    ready: bool,
    closed: bool,
}

impl Bench {
    fn new() -> Self {
        Self::with(SIZE, Ok(()), TALL)
    }

    fn with(size: (u32, u32), can_overwrite: Result<(), Refusal>, height: f32) -> Self {
        let start = EditStart {
            size,
            can_overwrite,
            adjustments: Adjustments::default(),
        };
        let state = EditState {
            adjustments: Adjustments::default(),
            can_undo: false,
            can_redo: false,
            dirty: false,
            analysis_ready: true,
            comparing: false,
            crop_tool: false,
            saving: false,
            output_size: size,
        };
        Self {
            panel: EditPanel::new(&start, state, height, texts()),
            history: History::new(Adjustments::default()),
            saved: Adjustments::default(),
            comparing: false,
            crop_tool: false,
            saving: false,
            ready: true,
            closed: false,
        }
    }

    fn state(&self) -> EditState {
        EditState {
            adjustments: self.history.current().clone(),
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            dirty: *self.history.current() != self.saved,
            analysis_ready: self.ready,
            comparing: self.comparing,
            crop_tool: self.crop_tool,
            saving: self.saving,
            output_size: SIZE,
        }
    }

    /// Does what the panel asks, as the app does.
    fn run(&mut self, out: Vec<EditRequest>) -> Vec<EditRequest> {
        for request in &out {
            match request {
                EditRequest::Set(a) => self.history.set(a.clone()),
                EditRequest::BeginGesture => self.history.begin(),
                EditRequest::Commit => self.history.commit(),
                EditRequest::Undo => _ = self.history.undo(),
                EditRequest::Redo => _ = self.history.redo(),
                EditRequest::Reset => self.history.reset(),
                EditRequest::Compare(on) => self.comparing = *on,
                EditRequest::CropTool(on) => self.crop_tool = *on,
                EditRequest::Save(_) | EditRequest::SaveTo(_) => self.saving = true,
                EditRequest::Close => self.closed = true,
                EditRequest::AutoWhite
                | EditRequest::Enhance
                | EditRequest::PickGray(_)
                | EditRequest::WhiteAt(..)
                | EditRequest::AskLosses
                | EditRequest::CancelSave => {}
            }
        }
        let state = self.state();
        let last = out.iter().rev().find(|r| {
            use EditRequest::{Redo, Reset, Set, Undo};
            matches!(r, Set(_) | Undo | Redo | Reset)
        });
        // What the others bring only the session knows.
        if matches!(last, None | Some(EditRequest::Set(_))) {
            assert_eq!(self.panel.state.adjustments, state.adjustments);
        }
        self.panel.set_state(state);
        out
    }

    fn a(&self) -> &Adjustments {
        self.history.current()
    }

    /// How many steps can be undone.
    fn steps(&self) -> usize {
        let mut history = self.history.clone();
        let mut n = 0;
        while history.can_undo() {
            history.undo();
            n += 1;
        }
        n
    }

    fn part(&self, id: PartId) -> PartView {
        let part = self.panel.parts().into_iter().find(|p| p.id == id);
        part.unwrap_or_else(|| panic!("no {id:?}"))
    }

    fn press(&mut self, id: PartId) -> Vec<EditRequest> {
        assert!(self.part(id).enabled, "{id:?} is disabled");
        let out = self.panel.press(id);
        self.run(out)
    }

    fn down(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        let out = self.panel.pointer_down(x, y);
        self.run(out)
    }

    fn to(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        let out = self.panel.pointer_move(x, y);
        self.run(out)
    }

    fn up(&mut self, x: f32, y: f32) -> Vec<EditRequest> {
        let out = self.panel.pointer_up(x, y);
        self.run(out)
    }

    fn click(&mut self, id: PartId) -> Vec<EditRequest> {
        let (x, y) = self.part(id).rect.center();
        let mut out = self.down(x, y);
        out.extend(self.up(x, y));
        out
    }

    fn key(&mut self, key: EditKey) -> Vec<EditRequest> {
        self.key_with(key.into())
    }

    fn key_with(&mut self, press: KeyPress) -> Vec<EditRequest> {
        let out = self.panel.key(press);
        self.run(out)
    }

    fn settle(&mut self) -> Vec<EditRequest> {
        let out = self.panel.settle();
        self.run(out)
    }

    /// Where the knob of a slider is, or would be at `fraction`.
    fn on_track(&self, id: PartId, at: Option<f32>) -> (f32, f32) {
        match self.part(id).kind {
            PartKind::Slider {
                fraction, track, ..
            } => (track.x + track.w * at.unwrap_or(fraction), track.y),
            kind => panic!("{id:?} is no slider: {kind:?}"),
        }
    }

    fn graph(&self) -> Graph {
        match self.part(PartId::Graph).kind {
            PartKind::Graph(graph) => graph,
            kind => panic!("no graph: {kind:?}"),
        }
    }

    /// A point of the graph, 0 to 1 across and up, in the panel.
    fn in_graph(&self, x: f32, y: f32) -> (f32, f32) {
        let plot = self.graph().plot;
        (plot.x + plot.w * x, plot.y + plot.h * (1.0 - y))
    }
}

fn sets(out: &[EditRequest]) -> usize {
    out.iter()
        .filter(|r| matches!(r, EditRequest::Set(_)))
        .count()
}
