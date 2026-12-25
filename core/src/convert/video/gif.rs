//! A GIF of a video: one command reads the picture, finds 256 colours for the whole of it and
//! draws it with them.

use super::args::{Args, deinterlacing, set_colours, turning, unturned};
use super::{CAMERA_360, colour_of};
use crate::cast::media::Hdr;
use crate::convert::plan::{Lane, Loss, Plan, Task, Work};
use crate::convert::read::{Colour, MediaFacts};
use crate::convert::{Capabilities, Format, Refusal};

#[cfg(test)]
mod tests;

/// The longest video made into a GIF, in seconds: a minute, and what a file of a minute says beyond
/// it.
pub(in crate::convert) const LONGEST: f64 = 60.1;
/// The slowest the colours of the pictures of a GIF are chosen, in pixels a second: an eighth of
/// what was measured.
const SLOWEST_DRAWN: u64 = 5_000_000;
/// How much of a file is read, in seconds: past [`LONGEST`], so that one that holds more than it
/// says shows it.
const READ: f64 = 65.0;
/// Writes the time of each picture on the standard output, which tells how far the reading has come.
const TOLD: &str = "metadata=mode=add:key=n:value=1,metadata=mode=print:file='pipe\\:1':direct=1";
/// The most pictures a second of a GIF.
const RATE: f64 = 12.0;
/// The widest a GIF is made.
const WIDEST: u32 = 480;
/// What `ffmpeg` holds beside the pictures of the GIF, as measured: itself, and for each pixel of
/// the source what the decoder keeps, which is twice as much above 8 bits.
const PROGRAM: u64 = 96_000_000;
const DECODER: u64 = 50;

/// The GIF to make of the picture of a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gif {
    pub stream: i64,
    pub rotation: u16,
    pub deinterlace: bool,
    /// What the source is to say of its colours.
    pub colour: Colour,
    /// The source has at least [`RATE`] pictures a second.
    pub fast: bool,
    /// As the file holds the picture, before it is turned.
    pub width: u32,
    pub height: u32,
    /// Bytes of working memory the conversion takes.
    pub memory: u64,
    /// How long the picture plays, in milliseconds.
    pub length_ms: u32,
    /// How long the choice of the colours of the pictures may take, which shows nothing.
    pub choosing_secs: u32,
}

/// The plan of the GIF of the video in `facts`.
pub(super) fn plan(facts: &MediaFacts, caps: &Capabilities) -> Plan {
    if CAMERA_360.contains(&facts.video_facts.extension.as_str()) {
        return Plan::Refuse(Refusal::Camera360);
    }
    let not_offered = Plan::Refuse(Refusal::NotOffered(Format::Gif));
    if !caps.muxers.contains("gif") || !caps.encoders.contains("gif") {
        return not_offered;
    }
    let Some(picture) = &facts.media.video else {
        return not_offered;
    };
    let unreadable = |why: &str| Plan::Refuse(Refusal::Unreadable(why.into()));
    let Some(stream) = picture.ff_index else {
        return unreadable("no stream number");
    };
    let dolby = facts.video_facts.dolby_vision;
    if dolby.is_some_and(|d| !d.has_base) {
        return Plan::Refuse(Refusal::DolbyVisionOnly);
    }
    // Under Dolby Vision over normal colours there is no HDR. `ffmpeg` cannot map HDR to normal
    // colours without burning out its lights or dimming the whole picture.
    let sdr_base = dolby.is_some_and(|d| d.sdr_base);
    if !sdr_base && picture.hdr != Hdr::Sdr {
        return Plan::Refuse(Refusal::Hdr);
    }
    let said = facts.video_facts.picture_duration;
    let length = said.map(|d| d.as_secs_f64()).or(facts.media.duration);
    let Some(seconds) = length.filter(|&s| s <= LONGEST) else {
        return Plan::Refuse(Refusal::TooLongForGif);
    };
    if picture.width == 0 || picture.height == 0 {
        return unreadable("no picture size");
    }
    // A GIF is of red, green and blue, which the scaler makes.
    if facts.video_facts.colour.unscaled && !sdr_base {
        return Plan::Refuse(Refusal::Colours);
    }
    let rotation = facts.video_facts.rotation;
    let (width, height) = match rotation {
        90 | 270 => (picture.height, picture.width),
        _ => (picture.width, picture.height),
    };
    // The size of the GIF, taking the pixels for square: the file does not always say.
    let wide = u64::from(width.min(WIDEST));
    let tall = (wide * u64::from(height)).div_ceil(u64::from(width));
    let rate = picture.fps.map_or(RATE, |fps| fps.min(RATE));
    let pictures = (seconds * rate).ceil() as u64;
    let drawn = pictures.saturating_mul(wide.saturating_mul(tall));
    let pixels = u64::from(picture.width) * u64::from(picture.height);
    let deep = if picture.bit_depth > 8 { 2 } else { 1 };
    // Every picture of the GIF is held, at four bytes a pixel, until the colours are chosen.
    let memory = drawn
        .saturating_mul(4)
        .saturating_add(pixels.saturating_mul(DECODER * deep))
        .saturating_add(PROGRAM);
    let lost = match facts.video_facts.other_videos {
        0 => Vec::new(),
        _ => vec![Loss::OtherVideos],
    };
    Plan::Work(Work {
        lane: Lane::Processor,
        lost,
        seconds: Some(seconds),
        // A low guess: how well a picture packs is not known.
        bytes: Some(drawn / 16),
        task: Task::Gif(Gif {
            stream,
            rotation,
            deinterlace: facts.video_facts.interlaced,
            colour: colour_of(facts, Hdr::Sdr),
            fast: picture.fps.is_some_and(|fps| fps >= RATE),
            width: picture.width,
            height: picture.height,
            memory,
            length_ms: (seconds * 1000.0).round() as u32,
            choosing_secs: u32::try_from(drawn / SLOWEST_DRAWN).unwrap_or(u32::MAX),
        }),
    })
}

impl Gif {
    pub(in crate::convert) fn above_1080p(&self) -> bool {
        u64::from(self.width) * u64::from(self.height) > 1920 * 1088
    }

    /// What `ffmpeg` is given before the input and after it; the output follows.
    pub(in crate::convert) fn args(&self) -> Args {
        let mut input = vec!["-t".to_string(), READ.to_string()];
        input.extend(unturned(self.stream, self.deinterlace, self.rotation));
        let mut filters: Vec<String> = Vec::new();
        filters.extend(deinterlacing(self.deinterlace).map(String::from));
        // A slower source keeps each of its pictures for as long as it shows it, where the filter
        // for the rate would repeat it. Of a faster one that says no rate, one is taken for each
        // twelfth of a second.
        filters.push(match self.fast {
            true => format!("fps={RATE}"),
            false => format!(
                "select='isnan(prev_selected_t)+gt(floor(t*{RATE}),floor(prev_selected_t*{RATE}))'"
            ),
        });
        filters.push(TOLD.into());
        filters.extend(turning(self.deinterlace, self.rotation).map(String::from));
        filters.extend(set_colours(self.colour));
        // Pixels that are not square are made so by the width, then both by the limit.
        let aspect = "if(gt(sar,0),sar,1)";
        // Wider primaries than those of a GIF would else come out pale.
        let narrowed = match self.colour.primaries {
            Some("bt2020" | "smpte432" | "smpte431") => ":out_primaries=bt709",
            _ => "",
        };
        filters.push(format!(
            "scale=w='min({WIDEST},round(iw*{aspect}))':h='max(1,round(ow*ih/(iw*{aspect})))'\
             :flags=lanczos{narrowed}"
        ));
        filters.push("setsar=1".into());
        filters.push(
            "split[a][b];[a]palettegen=stats_mode=diff[p];\
             [b][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle"
                .into(),
        );
        let output = [
            "-map".to_string(),
            format!("0:{}", self.stream),
            "-filter:v:0".to_string(),
            filters.join(","),
        ];
        let ending = ["-loop", "0", "-f", "gif"].map(String::from);
        Args {
            input: input.into_iter().map(Into::into).collect(),
            output: output.into_iter().chain(ending).map(Into::into).collect(),
        }
    }
}
