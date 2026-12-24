//! What the subtitles of a loaded file are made from, told by the tracks of the player: the audio
//! stream to recognize, the subtitle track to translate and whether it can be, and how the generated
//! subtitles follow the audio.

use crate::cast::media::{SubCodec, SubtitleStream};
use crate::speech::lang;
use crate::speech::source::{TrackSource, external_file_tag, is_image_codec};
use crate::{Player, Track, TrackKind};

/// The source of `track`; an error says why there is none (pictures cannot be translated).
pub fn track_source(track: &SubtitleStream) -> Result<TrackSource, String> {
    if track.is_image() {
        return Err("the subtitles are pictures".into());
    }
    if track.external {
        let path = track
            .external_path
            .clone()
            .ok_or("the external subtitle has no file name")?;
        return Ok(if track.codec == SubCodec::Srt {
            TrackSource::Srt(path)
        } else {
            TrackSource::Convert(path)
        });
    }
    Ok(TrackSource::Embedded {
        ff_index: track
            .ff_index
            .ok_or("the subtitle track has no stream index")?,
    })
}

/// Index among the file's own audio streams (what ffmpeg's `0:a:N` counts) of the mpv audio track
/// `aid`. External audio files do not count. `None` when the track is not one of them.
pub fn audio_stream_index(tracks: &[Track], aid: Option<i64>) -> Option<u32> {
    selected_audio_stream(tracks, aid).map(|(index, _)| index)
}

/// Resolves the selected internal audio track together with its index among audio streams.
pub fn selected_audio_stream(tracks: &[Track], aid: Option<i64>) -> Option<(u32, &Track)> {
    let aid = aid?;
    let own = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !t.external);
    own.enumerate()
        .find(|(_, t)| t.id == aid)
        .map(|(i, track)| (i as u32, track))
}

/// The file has an audio stream of its own to recognize.
pub fn has_audio(tracks: &[Track]) -> bool {
    tracks
        .iter()
        .any(|t| t.kind == TrackKind::Audio && !t.external)
}

/// The viewer left the audio stream `left` for another: whether the generated subtitles move to
/// the new audio. They do when they are the subtitles shown and say what that audio said: they were
/// made from it, or they are in its language. Any other subtitles (a translation, English text
/// under Italian audio) stay what they are, and the generation that feeds them goes on.
pub fn follows_audio(
    shown_is_generated: bool,
    generated_stream: Option<u32>,
    generated_language: Option<&str>,
    left: u32,
    left_language: Option<&str>,
) -> bool {
    let Some(stream) = generated_stream.filter(|_| shown_is_generated) else {
        return false;
    };
    let same_language = generated_language
        .zip(left_language)
        .is_some_and(|(g, l)| lang::is_same_language(g, l));
    stream == left || same_language
}

/// What the generated subtitles say, for [`follows_audio`]: the stream and language of the entry
/// shown, or, when a run on another stream feeds the track (it moved there on a quick earlier
/// switch and has not shown its text yet), that stream, whose language is not known yet.
pub fn generated_source(
    run_stream: Option<u32>,
    shown_stream: Option<u32>,
    shown_language: Option<&str>,
) -> (Option<u32>, Option<String>) {
    match run_stream {
        Some(run) if shown_stream != Some(run) => (Some(run), None),
        _ => (shown_stream, shown_language.map(str::to_string)),
    }
}

/// A cache entry found for `audio_index` is shown: when nothing generates, or when the run that
/// moved to that audio has not shown its own text yet (it shows the same entry once its engine
/// is ready, which may take a download).
pub fn shows_cached(run_stream: Option<u32>, shown_stream: Option<u32>, audio_index: u32) -> bool {
    run_stream.is_none_or(|run| run == audio_index && shown_stream != Some(audio_index))
}

/// Whether the selected subtitle can be translated into the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateAvail {
    Ready,
    /// The text is already in the target language.
    SameLanguage,
    /// Picture subtitles (PGS, VobSub) have no text.
    Pictures,
    /// No subtitle is selected.
    NoSubtitle,
}

pub fn translate_avail(
    selected: Option<&Track>,
    spoken: Option<&str>,
    target: &str,
) -> TranslateAvail {
    let Some(track) = selected else {
        return TranslateAvail::NoSubtitle;
    };
    if is_image_codec(track.codec.as_deref()) {
        return TranslateAvail::Pictures;
    }
    match spoken.filter(|l| !l.trim().is_empty()) {
        Some(lang) if lang::is_same_language(lang, target) => TranslateAvail::SameLanguage,
        _ => TranslateAvail::Ready,
    }
}

/// The stream and the cache tag of the subtitle track `id` of the loaded file: an embedded stream is
/// told by its index in the file, an external file by its path, size and modification time.
pub fn resolve_track_source(player: &Player, id: i64) -> Result<(TrackSource, String), String> {
    let media = player.cast_media().map_err(|e| e.to_string())?;
    let stream = media
        .subtitles
        .iter()
        .find(|s| s.id == id)
        .ok_or("the subtitle track is gone")?;
    let source = track_source(stream)?;
    let tag = match &source {
        TrackSource::Embedded { ff_index } => format!("e{ff_index}"),
        TrackSource::Srt(path) | TrackSource::Convert(path) => external_file_tag(path),
    };
    Ok((source, tag))
}

#[cfg(test)]
mod tests;
