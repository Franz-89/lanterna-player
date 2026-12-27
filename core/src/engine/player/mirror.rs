//! What mpv does not do, or not well, to show a picture as its file says it is turned and mirrored.
//!
//! The mirror (EXIF orientations 2, 4, 5 and 7).
//! mpv's `gpu-next` output turns the pixels as the orientation says but makes the mirror last, on the
//! part of the window the picture covers: a zoomed or moved picture shows the wrong part, a capture has
//! no mirror and the hooks of the photo editor get one too many. A filter flips the rows of the picture
//! before any output sees it, which leaves mpv only the turn.
//!
//! The filter is in mpv's global list like the one of the log colours: a list of the file alone would
//! bring the old one of the log colours back when the file ends.
//!
//! The turn and the colours of a picture in tiles (HEIC, AVIF). mpv turns the tiles, not the picture it
//! joins from them, so both the turn the file asks for and `video-rotate` are lost. A filter behind the
//! join says the whole turn, the user's included; all that turns a picture or asks how it is turned goes
//! through here. The join drops the colour tags and the profile too: the same filter says the colours,
//! and is there for a turn of 0 as well, because a picture without any tag is drawn with another curve
//! than one with the defaults the filter fills in.

use super::*;
use crate::image::TileColours;

const FILTER_LABEL: &str = "@lanterna-mirror";
const FILTER: &str = "@lanterna-mirror:vflip";
const TURN_LABEL: &str = "@lanterna-turn";
const ROTATE: &str = "file-local-options/video-rotate";

/// How the picture or the video on screen is turned.
#[derive(Debug, Default)]
pub(super) struct Turn {
    /// What the file says of a picture in tiles; `None` for all that mpv turns by itself.
    tiles: Option<Tiles>,
    /// The turn the file asks for when its picture is in tiles, also while a rendering made of them
    /// is shown in their place.
    file: Option<u32>,
    /// The turn added to the file's. `video-rotate` holds it too for all that is not in tiles.
    added: u32,
    /// What the filter in mpv says; `None` without one.
    filter: Option<String>,
}

/// What mpv loses of a picture in tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Tiles {
    /// The turn the file asks for, in degrees.
    turn: u32,
    colours: TileColours,
}

impl FileCtx {
    /// The picture of the file is stored as a mirror image.
    pub(super) fn is_mirrored(&self) -> bool {
        self.image
            .is_some_and(|s| crate::image::orientation::is_mirrored(s.orientation))
    }

    /// What the file says of its picture when that is in tiles.
    pub(super) fn tiles(&self) -> Option<Tiles> {
        let image = self.image?;
        Some(Tiles {
            turn: crate::image::orientation::rotation(image.orientation),
            colours: image.tiles?,
        })
    }
}

impl Shared {
    /// Puts the filter in or takes it out, for the picture (or the clip of one) that comes on screen.
    pub(super) fn flip_rows(&self, on: bool) {
        let mut flipped = lock(&self.rows_flipped);
        if *flipped == on {
            return;
        }
        let command = if on {
            ["vf", "add", FILTER]
        } else {
            ["vf", "remove", FILTER_LABEL]
        };
        match self.mpv.command(&command) {
            Ok(_) => *flipped = on,
            Err(e) => log::warn!("cannot change the filter of a mirrored picture: {e}"),
        }
    }

    /// A file is about to be decoded, with nothing added to its turn yet.
    pub(super) fn begin_turn(&self, tiles: Option<Tiles>) {
        let mut turn = lock(&self.turn);
        turn.tiles = tiles;
        turn.file = tiles.map(|t| t.turn);
        turn.added = 0;
        self.sync_turn_filter(&mut turn);
    }

    /// The clip of a picture takes its place (`None`, mpv turns a clip) or the picture comes back: what
    /// was added to the turn stays.
    pub(super) fn swap_turn(&self, tiles: Option<Tiles>) {
        if lock(&self.turn).tiles == tiles {
            return;
        }
        let added = self.added_turn();
        if tiles.is_some()
            && let Err(e) = self.mpv.set_property_string(ROTATE, "0")
        {
            log::warn!("cannot take the turn of a clip back: {e}");
        }
        lock(&self.turn).tiles = tiles;
        if let Err(e) = self.set_turn(added) {
            log::warn!("cannot turn a picture and its clip alike: {e}");
        }
    }

    /// The turn filter is for the picture's own track: a rendering shown in place of a picture in
    /// tiles is one picture, which mpv turns by itself. Called after the track on screen changed.
    pub(super) fn sync_swapped_turn(&self, f: &FileCtx) {
        let rendering = lock(&self.sharper).of(f.generation).track;
        let shown = rendering.is_some_and(|track| {
            self.mpv
                .get_property_string("vid")
                .is_ok_and(|vid| vid == track.to_string())
        });
        self.swap_turn(f.tiles().filter(|_| !shown));
    }

    /// Turns what is on screen `degrees` clockwise from how its file shows it.
    pub(super) fn set_turn(&self, degrees: u32) -> Result<()> {
        let mut turn = lock(&self.turn);
        turn.added = degrees;
        if turn.tiles.is_some() {
            self.sync_turn_filter(&mut turn);
            return Ok(());
        }
        self.sync_turn_filter(&mut turn);
        // mpv adds the number to the turn it makes by itself: zero leaves that one alone.
        self.mpv.set_property_string(ROTATE, &degrees.to_string())
    }

    fn sync_turn_filter(&self, turn: &mut Turn) {
        let wanted = turn.tiles.map(|tiles| {
            let degrees = combined_rotation(tiles.turn, turn.added);
            format!("{TURN_LABEL}:{}", tiles.colours.filter(degrees))
        });
        if turn.filter == wanted {
            return;
        }
        let result = match &wanted {
            Some(filter) => self.mpv.command(&["vf", "add", filter]),
            None => self.mpv.command(&["vf", "remove", TURN_LABEL]),
        };
        match result {
            Ok(()) => turn.filter = wanted,
            Err(e) => log::warn!("cannot turn a picture in tiles: {e}"),
        }
    }

    /// What is on screen is a picture in tiles.
    pub(super) fn is_in_tiles(&self) -> bool {
        lock(&self.turn).tiles.is_some()
    }

    /// mpv's name of the primaries of the picture on screen, when it knows them. The properties of the
    /// decoder do not say those of a picture in tiles.
    pub(super) fn shown_primaries(&self) -> Option<String> {
        if let Some(tiles) = lock(&self.turn).tiles {
            return tiles.colours.primaries_name().map(str::to_owned);
        }
        self.mpv.get_property_string("video-params/primaries").ok()
    }

    /// The turn in degrees and the primaries the filter of a picture in tiles gives it; `None` while
    /// there is no such filter.
    pub(super) fn turn_filter_says(&self) -> Option<(u32, Option<String>)> {
        let turn = lock(&self.turn);
        turn.tiles.map(|tiles| {
            let primaries = tiles.colours.primaries_name().map(str::to_owned);
            (combined_rotation(tiles.turn, turn.added), primaries)
        })
    }

    /// What was added to the turn of the file on screen, in degrees.
    pub(super) fn added_turn(&self) -> u32 {
        {
            let turn = lock(&self.turn);
            if turn.tiles.is_some() {
                return turn.added;
            }
        }
        let added = self.mpv.get_property_i64("video-rotate").unwrap_or(0);
        added.rem_euclid(360) as u32
    }

    /// The turn of the file on screen before anything was added; an error while mpv does not know it.
    pub(super) fn file_turn(&self) -> Result<u32> {
        if let Some(tiles) = lock(&self.turn).tiles {
            return Ok(tiles.turn);
        }
        let made = self.mpv.get_property_i64("video-dec-params/rotate")?;
        Ok(made.rem_euclid(360) as u32)
    }

    /// How the picture is turned on screen when `reported` is what mpv says of it. Of a picture in
    /// tiles mpv never says it, and of the rendering that takes its place it says for a few frames
    /// the turn without what was added.
    pub(super) fn shown_turn(&self, reported: u32) -> u32 {
        let turn = lock(&self.turn);
        turn.file
            .map_or(reported, |file| combined_rotation(file, turn.added))
    }
}
