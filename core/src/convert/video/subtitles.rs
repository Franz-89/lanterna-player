//! The subtitles of a video: which a format keeps and what they become.

use super::super::Format;
use super::super::plan::Loss;
use crate::cast::media::{CastMedia, SubCodec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SubtitleAction {
    pub stream: i64,
    pub to: SubtitleTo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubtitleTo {
    Copy,
    Srt,
    MovText,
    WebVtt,
}

impl SubtitleTo {
    /// What `-c:s` is given.
    pub(super) fn codec(self) -> &'static str {
        match self {
            SubtitleTo::Copy => "copy",
            SubtitleTo::Srt => "srt",
            SubtitleTo::MovText => "mov_text",
            SubtitleTo::WebVtt => "webvtt",
        }
    }
}

/// The subtitles `format` keeps, naming in `lost` what it cannot.
pub(super) fn subtitles(
    media: &CastMedia,
    format: Format,
    lost: &mut Vec<Loss>,
) -> Vec<SubtitleAction> {
    let mut kept = Vec::new();
    for subtitle in &media.subtitles {
        let Some(stream) = subtitle.ff_index.filter(|_| !subtitle.external) else {
            continue;
        };
        // mpv has a name of its own for the WebVTT that WebM defines, in either container.
        let codec = match &subtitle.codec {
            SubCodec::Other(name) if name == "webvtt-webm" => &SubCodec::WebVtt,
            codec => codec,
        };
        let other = match codec {
            SubCodec::Other(name) => name.as_str(),
            _ => "",
        };
        let pictures = subtitle.is_image() || other == "xsub";
        // What Matroska takes beside the kinds known here, and what of it is plain text.
        let matroska_only = matches!(other, "hdmv_text_subtitle" | "arib_caption");
        let text = subtitle.is_text() || *codec == SubCodec::WebVtt || other == "text";
        let held = match format {
            Format::Mkv => text || subtitle.is_image() || matroska_only,
            _ => text,
        };
        if !held {
            lost.push(if pictures {
                Loss::PictureSubtitles
            } else {
                Loss::Subtitles
            });
            continue;
        }
        let to = match format {
            // Matroska has no place for the text of MP4.
            Format::Mkv if *codec == SubCodec::MovText => SubtitleTo::Srt,
            Format::Mkv => SubtitleTo::Copy,
            Format::WebM if *codec == SubCodec::WebVtt => SubtitleTo::Copy,
            Format::WebM => SubtitleTo::WebVtt,
            _ if *codec == SubCodec::MovText => SubtitleTo::Copy,
            _ => SubtitleTo::MovText,
        };
        // Where its lines stand, which the header does not say of WebVTT, has no place in MP4.
        let styled =
            *codec == SubCodec::Ass || *codec == SubCodec::WebVtt && to == SubtitleTo::MovText;
        if format != Format::Mkv && styled {
            lost.push(Loss::SubtitleStyle);
        }
        kept.push(SubtitleAction { stream, to });
    }
    kept
}
