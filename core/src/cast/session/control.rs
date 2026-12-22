//! The rules of the window's commands to a TV: where a jump may go, and volume and mute.

/// A jump ends at least this long before the end: at the very end the TV would stop.
const SEEK_END_MARGIN: f64 = 1.0;
/// Unmuting never gives back less than this: a TV muted at 0 would stay silent.
const LEAST_UNMUTED: f64 = 10.0;

/// Where a jump to `secs` goes, kept inside the file. `None` for a number that is no position.
pub fn seek_target(secs: f64, duration: Option<f64>) -> Option<f64> {
    let end = duration.map_or(f64::MAX, |d| (d - SEEK_END_MARGIN).max(0.0));
    (!secs.is_nan()).then(|| secs.clamp(0.0, end))
}

/// Volume of the TV as the window shows it. A TV has no mute here: muting is volume 0, with the old one kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TvVolume {
    level: f64,
    muted_from: Option<f64>,
}

impl TvVolume {
    pub fn new(level: f64) -> TvVolume {
        TvVolume {
            level: whole(level),
            muted_from: None,
        }
    }

    /// 0 to 100.
    pub fn level(&self) -> f64 {
        self.level
    }

    pub fn is_muted(&self) -> bool {
        self.muted_from.is_some()
    }

    /// Sets a volume, or takes over what the TV says. Anything above 0 ends the mute.
    pub fn set(&mut self, level: f64) {
        self.level = whole(level);
        if self.level > 0.0 {
            self.muted_from = None;
        }
    }

    pub fn toggle_mute(&mut self) {
        self.level = match self.muted_from.take() {
            Some(level) => level,
            None => {
                self.muted_from = Some(self.level.max(LEAST_UNMUTED));
                0.0
            }
        };
    }

    /// What to send to the TV.
    pub fn to_send(&self) -> u8 {
        self.level as u8
    }
}

fn whole(level: f64) -> f64 {
    if level.is_nan() {
        return 0.0;
    }
    level.round().clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_stays_inside_the_file() {
        assert_eq!(seek_target(30.0, Some(100.0)), Some(30.0));
        assert_eq!(seek_target(-5.0, Some(100.0)), Some(0.0));
        assert_eq!(seek_target(100.0, Some(100.0)), Some(99.0));
        assert_eq!(seek_target(5.0, Some(0.5)), Some(0.0));
        assert_eq!(
            seek_target(5000.0, None),
            Some(5000.0),
            "length not known yet"
        );
        assert_eq!(seek_target(f64::NAN, Some(100.0)), None);
    }

    #[test]
    fn the_volume_is_a_whole_number_from_0_to_100() {
        let mut v = TvVolume::new(130.0);
        assert_eq!(v.level(), 100.0);
        v.set(42.4);
        assert_eq!((v.level(), v.to_send()), (42.0, 42));
        v.set(-3.0);
        assert_eq!((v.level(), v.is_muted()), (0.0, false));
        v.set(f64::NAN);
        assert_eq!(v.level(), 0.0);
    }

    #[test]
    fn unmuting_gives_the_old_volume_back_and_never_silence() {
        let mut v = TvVolume::new(42.0);
        v.toggle_mute();
        assert_eq!((v.level(), v.is_muted()), (0.0, true));
        v.toggle_mute();
        assert_eq!((v.level(), v.is_muted()), (42.0, false));
        v.set(0.0);
        v.toggle_mute();
        v.toggle_mute();
        assert_eq!(v.level(), LEAST_UNMUTED);
    }

    #[test]
    fn a_volume_above_zero_ends_the_mute_wherever_it_comes_from() {
        let mut v = TvVolume::new(42.0);
        v.toggle_mute();
        v.set(0.0);
        assert!(v.is_muted(), "the TV confirms the mute");
        v.set(25.0);
        assert_eq!((v.level(), v.is_muted()), (25.0, false));
    }
}
