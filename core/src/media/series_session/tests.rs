//! The session driven the way an app drives it: a fake clock that moves in beats of [`TICK_MS`], a
//! `Facts` the test edits, and every returned effect kept in order.

use super::*;
use crate::engine::player::Chapter;
use crate::media::sleep::SleepAction;
use std::path::Path;

mod clock;
mod held_end;
mod intro;
mod next;
mod notice;
mod power;
mod skip;
mod sleep;

/// The first file the rig opens.
const LOAD: u32 = 1;
const FOLLOWING: &str = "S01E02";

pub(super) type Fx = Effect<u32>;

pub(super) struct Rig {
    s: SeriesSession<u32>,
    f: Facts,
    /// What came back since the last [`Rig::take`].
    fx: Vec<Fx>,
    /// The load that is open.
    load: u32,
}

pub(super) fn chapter(title: &str, start: f64) -> Chapter {
    Chapter {
        title: title.into(),
        start,
    }
}

/// An episode of 40 s: the intro lasts from 5 s to 10 s, the credits from 30 s to the end.
pub(super) fn show_chapters() -> Vec<Chapter> {
    vec![
        chapter("Cold open", 0.0),
        chapter("Intro", 5.0),
        chapter("Story", 10.0),
        chapter("Credits", 30.0),
    ]
}

/// An episode of 40 s with the credits from 30 s and no other chapter that can be skipped.
pub(super) fn credits_only() -> Vec<Chapter> {
    vec![chapter("Story", 0.0), chapter("Credits", 30.0)]
}

impl Rig {
    pub(super) fn new() -> Self {
        let f = Facts {
            now_ms: 10_000,
            has_media: true,
            series_profile: true,
            auto_next: true,
            can_step: true,
            can_suspend: true,
            can_shutdown: true,
            ..Facts::default()
        };
        Self {
            s: SeriesSession::default(),
            f,
            fx: Vec::new(),
            load: 0,
        }
    }

    /// An episode with the intro and the credits chapters, followed by another episode.
    pub(super) fn episode() -> Self {
        let mut r = Self::new();
        r.open(&show_chapters(), Some(FOLLOWING));
        r.take();
        r
    }

    /// A file of 40 s without chapters and without a following episode.
    pub(super) fn plain() -> Self {
        let mut r = Self::new();
        r.open(&[], None);
        r.take();
        r
    }

    /// Opens the next file (a new load).
    pub(super) fn open(&mut self, chapters: &[Chapter], following: Option<&str>) {
        self.open_as(self.load + 1, chapters, following);
    }

    pub(super) fn open_as(&mut self, load: u32, chapters: &[Chapter], following: Option<&str>) {
        self.open_file(load, Path::new("/show/e1.mkv"), chapters, following, None);
    }

    pub(super) fn open_file(
        &mut self,
        load: u32,
        path: &Path,
        chapters: &[Chapter],
        following: Option<&str>,
        intro: Option<&IntroFile>,
    ) {
        self.load = load;
        let file = OpenFile {
            load,
            path,
            series: true,
            duration: 40.0,
            chapters,
            intro,
        };
        let out = self.s.loaded(file, following.map(String::from), &self.f);
        self.fx.extend(out);
    }

    pub(super) fn at(&mut self, position: f64) {
        self.f.position = position;
    }

    /// One beat of the clock.
    pub(super) fn beat(&mut self) {
        self.f.now_ms += TICK_MS;
        let out = self.s.tick(&self.f);
        self.fx.extend(out);
    }

    pub(super) fn beats(&mut self, n: u32) {
        for _ in 0..n {
            self.beat();
        }
    }

    /// Beats until `done` holds for what came back, at most `limit` of them; the number of beats it took.
    pub(super) fn beats_until(&mut self, limit: u32, done: impl Fn(&Fx) -> bool) -> u32 {
        for n in 1..=limit {
            self.beat();
            if self.fx.iter().any(&done) {
                return n;
            }
        }
        panic!("nothing happened in {limit} beats: {:?}", self.fx);
    }

    /// What came back since the last call.
    pub(super) fn take(&mut self) -> Vec<Fx> {
        std::mem::take(&mut self.fx)
    }

    pub(super) fn keep(&mut self, out: Vec<Fx>) {
        self.fx.extend(out);
    }

    pub(super) fn state_changed(&mut self) -> Vec<Fx> {
        let out = self.s.state_changed(&self.f);
        self.fx.extend(out.clone());
        out
    }

    pub(super) fn needs_clock(&self) -> bool {
        self.s.needs_clock(&self.f)
    }

    /// The end of the open file as the app reports it.
    pub(super) fn file_ended(&mut self, following: Option<&str>) -> (FileEnd, Vec<Fx>) {
        let (end, out) = self.s.file_ended(following.map(String::from), &self.f);
        self.fx.extend(out.clone());
        (end, out)
    }

    /// The sleep timer set in minutes and run out, with the player told that it paused.
    pub(super) fn run_out_the_timer(&mut self, minutes: u32) -> Vec<Fx> {
        let out = self.s.set_sleep(SleepSetting::Minutes(minutes), &self.f);
        self.keep(out);
        self.take();
        self.f.now_ms += u64::from(minutes) * 60_000;
        self.beat();
        self.take()
    }
}

pub(super) use crate::media::file_end::FileEnd;
pub(super) use crate::media::sleep::SleepSetting;

pub(super) fn plays(fx: &[Fx]) -> Vec<(u32, bool)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::PlayNext { load, at_end } => Some((*load, *at_end)),
            _ => None,
        })
        .collect()
}

pub(super) fn seeks(fx: &[Fx]) -> Vec<f64> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Seek { target, .. } => Some(*target),
            _ => None,
        })
        .collect()
}

pub(super) fn fades(fx: &[Fx]) -> Vec<f64> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::FadeGain(gain) => Some(*gain),
            _ => None,
        })
        .collect()
}

pub(super) fn skip_fx(shown: SkipShown, auto_in_secs: Option<u64>, appeared: bool) -> Fx {
    Effect::Skip {
        shown,
        auto_in_secs,
        appeared,
    }
}

/// The skip effects only, as (what is shown, seconds to the automatic skip).
pub(super) fn skip_views(fx: &[Fx]) -> Vec<(SkipShown, Option<u64>)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Skip {
                shown,
                auto_in_secs,
                ..
            } => Some((*shown, *auto_in_secs)),
            _ => None,
        })
        .collect()
}

/// The last next-episode button the effects set, `None` when the last one removed it.
pub(super) fn last_next(fx: &[Fx]) -> Option<Option<NextButton>> {
    fx.iter().rev().find_map(|e| match e {
        Effect::Next(button) => Some(button.clone()),
        _ => None,
    })
}
