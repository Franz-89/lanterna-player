//! What the ffmpeg of this computer can do for a cast, found out once.

use crate::cast::EncoderCaps;
use crate::common::process::run_capture;
use crate::media::encoders::shared_caps;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// What an ffmpeg can do.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Abilities {
    pub encoders: EncoderCaps,
    /// It has the `subtitles` filter (libass), which prints subtitles into the picture.
    pub burns_subtitles: bool,
}

/// The abilities of the ffmpeg last asked about. Finding them out runs ffmpeg a few times.
#[derive(Debug, Default)]
pub struct CastTools(Mutex<Option<(Option<PathBuf>, Abilities)>>);

impl CastTools {
    /// What `ffmpeg` can do (`None`: there is none, so nothing). Slow the first time: call it from a worker.
    pub fn abilities(&self, ffmpeg: Option<&Path>) -> Abilities {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((path, abilities)) = known.as_ref()
            && path.as_deref() == ffmpeg
        {
            return *abilities;
        }
        let abilities = ffmpeg.map_or_else(Abilities::default, |path| Abilities {
            encoders: *shared_caps(path),
            burns_subtitles: has_subtitles_filter(path),
        });
        log::info!("cast: ffmpeg {ffmpeg:?}: {abilities:?}");
        *known = Some((ffmpeg.map(Path::to_path_buf), abilities));
        abilities
    }

    /// Subtitles cannot be printed into the picture. False until the first cast has found out; never waits.
    pub fn cannot_burn_subtitles(&self) -> bool {
        self.0.try_lock().is_ok_and(|known| {
            known
                .as_ref()
                .is_some_and(|(_, a)| !a.encoders.h264 || !a.burns_subtitles)
        })
    }
}

fn has_subtitles_filter(ffmpeg: &Path) -> bool {
    let args = ["-hide_banner", "-filters"].map(OsString::from);
    match run_capture(ffmpeg, &args, Duration::from_secs(10)) {
        Ok(out) => lists_subtitles_filter(&String::from_utf8_lossy(&out)),
        Err(e) => {
            log::warn!("cast: cannot list the filters of ffmpeg: {e}");
            false
        }
    }
}

fn lists_subtitles_filter(filters: &str) -> bool {
    filters
        .lines()
        .any(|l| l.split_whitespace().nth(1) == Some("subtitles"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subtitles_filter_is_found_by_its_name() {
        let with = " ... ass               V->V       Render ASS subtitles\n .. subtitles         V->V       Render text subtitles\n";
        assert!(lists_subtitles_filter(with));
        let without = " ... overlay V->V  Overlay the subtitles\n";
        assert!(!lists_subtitles_filter(without));
    }

    #[test]
    fn without_ffmpeg_nothing_can_be_converted() {
        let tools = CastTools::default();
        assert!(!tools.cannot_burn_subtitles(), "not known yet");
        assert_eq!(tools.abilities(None), Abilities::default());
        assert!(tools.cannot_burn_subtitles());
        // An ffmpeg installed since then is asked again, and one that cannot run has no abilities.
        let missing = Path::new("/nonexistent/ffmpeg");
        assert_eq!(tools.abilities(Some(missing)), Abilities::default());
    }
}
