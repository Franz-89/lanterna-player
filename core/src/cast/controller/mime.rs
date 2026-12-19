//! The MIME type the TV is told for a file.

use super::*;

/// MIME type sent to the TV for a file that goes out as it is.
pub(crate) fn mime_for(media: &CastMedia, path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if media.video.is_some() {
        return match &media.container {
            Container::Mp4 => "video/mp4",
            Container::Matroska => "video/x-matroska",
            Container::WebM => "video/webm",
            Container::Avi => "video/x-msvideo",
            Container::MpegTs => "video/mp2t",
            Container::Asf => "video/x-ms-wmv",
            Container::Mpeg => "video/mpeg",
            Container::Ogg => "video/ogg",
            Container::Flv => "video/x-flv",
            Container::Mp3 | Container::Flac | Container::Wav | Container::Aac => "video/mp4",
            Container::Other(_) => match ext.as_str() {
                "mkv" => "video/x-matroska",
                "webm" => "video/webm",
                "avi" => "video/x-msvideo",
                "ts" | "m2ts" | "mts" => "video/mp2t",
                "wmv" | "asf" => "video/x-ms-wmv",
                "mpg" | "mpeg" | "vob" => "video/mpeg",
                _ => "video/mp4",
            },
        };
    }
    match &media.container {
        Container::Mp3 => "audio/mpeg",
        Container::Flac => "audio/x-flac",
        Container::Wav => "audio/wav",
        Container::Aac => "audio/vnd.dlna.adts",
        Container::Mp4 => "audio/mp4",
        Container::Ogg => "audio/x-ogg",
        Container::Asf => "audio/x-ms-wma",
        _ => match media.audio.first().map(|a| &a.codec) {
            Some(AudioCodec::Mp3) => "audio/mpeg",
            Some(AudioCodec::Flac) => "audio/x-flac",
            Some(AudioCodec::Aac) => "audio/mp4",
            Some(AudioCodec::Pcm) => "audio/wav",
            Some(AudioCodec::Vorbis | AudioCodec::Opus) => "audio/x-ogg",
            Some(AudioCodec::Wma) => "audio/x-ms-wma",
            _ => match ext.as_str() {
                "mp3" => "audio/mpeg",
                "flac" => "audio/x-flac",
                "m4a" | "m4b" | "mp4" => "audio/mp4",
                "aac" => "audio/vnd.dlna.adts",
                "wav" => "audio/wav",
                "ogg" | "oga" | "opus" => "audio/x-ogg",
                "wma" => "audio/x-ms-wma",
                _ => "audio/mpeg",
            },
        },
    }
}
