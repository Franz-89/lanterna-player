//! The formats a file can be converted to, and what is chosen for each kind of file.

use super::size::Size;

/// The kind of a file, which decides the formats it is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Audio,
    Picture,
    Video,
}

/// An output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Mp3,
    M4a,
    Flac,
    Alac,
    Opus,
    Ogg,
    Wav,
    Aiff,
    Jpg,
    Png,
    WebP,
    Avif,
    Tiff,
    Bmp,
    Gif,
    Tga,
    Qoi,
    Mp4,
    Mkv,
    Mov,
    WebM,
}

impl Format {
    /// The name saved in the settings.
    pub const fn id(self) -> &'static str {
        match self {
            Format::Mp3 => "mp3",
            Format::M4a => "m4a",
            Format::Flac => "flac",
            Format::Alac => "alac",
            Format::Opus => "opus",
            Format::Ogg => "ogg",
            Format::Wav => "wav",
            Format::Aiff => "aiff",
            Format::Jpg => "jpg",
            Format::Png => "png",
            Format::WebP => "webp",
            Format::Avif => "avif",
            Format::Tiff => "tiff",
            Format::Bmp => "bmp",
            Format::Gif => "gif",
            Format::Tga => "tga",
            Format::Qoi => "qoi",
            Format::Mp4 => "mp4",
            Format::Mkv => "mkv",
            Format::Mov => "mov",
            Format::WebM => "webm",
        }
    }

    /// The format saved as `id`.
    pub fn from_id(id: &str) -> Option<Format> {
        // Videos are offered the audio formats too, so these two lists hold every format.
        [Kind::Picture, Kind::Video]
            .into_iter()
            .flat_map(Format::all_for)
            .copied()
            .find(|format| format.id() == id)
    }

    /// The extension of a converted file, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Format::Alac => "m4a",
            _ => self.id(),
        }
    }

    /// The name on the button, the same in every language.
    pub const fn label(self) -> &'static str {
        match self {
            Format::Mp3 => "MP3",
            Format::M4a => "M4A (AAC)",
            Format::Flac => "FLAC",
            Format::Alac => "ALAC",
            Format::Opus => "Opus",
            Format::Ogg => "OGG (Vorbis)",
            Format::Wav => "WAV",
            Format::Aiff => "AIFF",
            Format::Jpg => "JPG",
            Format::Png => "PNG",
            Format::WebP => "WebP",
            Format::Avif => "AVIF",
            Format::Tiff => "TIFF",
            Format::Bmp => "BMP",
            Format::Gif => "GIF",
            Format::Tga => "TGA",
            Format::Qoi => "QOI",
            Format::Mp4 => "MP4",
            Format::Mkv => "MKV",
            Format::Mov => "MOV",
            Format::WebM => "WebM",
        }
    }

    /// Whether the format holds a picture that moves, with its sound.
    pub(crate) const fn is_video(self) -> bool {
        matches!(self, Format::Mp4 | Format::Mkv | Format::Mov | Format::WebM)
    }

    /// Whether the format loses nothing, so there is no quality to choose.
    pub const fn lossless(self) -> bool {
        matches!(
            self,
            Format::Flac
                | Format::Alac
                | Format::Wav
                | Format::Aiff
                | Format::Png
                | Format::Tiff
                | Format::Bmp
                | Format::Tga
                | Format::Qoi
        )
    }

    /// Whether there is a quality to choose when a file of `kind` becomes one of this format.
    pub const fn has_quality(self, kind: Kind) -> bool {
        // A GIF has 256 colours, whatever is asked.
        !(self.lossless() || matches!((kind, self), (Kind::Picture | Kind::Video, Format::Gif)))
    }

    /// Whether there is a size to choose when a file of `kind` becomes one of this format.
    pub const fn has_size(self, kind: Kind) -> bool {
        match kind {
            Kind::Audio => false,
            Kind::Picture => true,
            // The audio formats give only the sound of the video.
            Kind::Video => self.is_video() || matches!(self, Format::Gif),
        }
    }

    /// The formats a file of `kind` can be converted to, in the order they are listed.
    pub const fn all_for(kind: Kind) -> &'static [Format] {
        use Format::*;
        match kind {
            Kind::Audio => &[Mp3, M4a, Flac, Alac, Opus, Ogg, Wav, Aiff],
            Kind::Picture => &[Jpg, Png, WebP, Avif, Tiff, Bmp, Gif, Tga, Qoi],
            // The audio formats give only the sound of the video.
            Kind::Video => &[
                Mp4, Mkv, Mov, WebM, Gif, Mp3, M4a, Flac, Alac, Opus, Ogg, Wav, Aiff,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    High,
    Medium,
    Small,
}

impl Quality {
    /// The name saved in the settings.
    pub const fn id(self) -> &'static str {
        match self {
            Quality::High => "high",
            Quality::Medium => "medium",
            Quality::Small => "small",
        }
    }

    /// The quality saved as `id`.
    pub fn from_id(id: &str) -> Option<Quality> {
        [Quality::High, Quality::Medium, Quality::Small]
            .into_iter()
            .find(|quality| quality.id() == id)
    }
}

/// What the files of one kind become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub format: Format,
    pub quality: Quality,
    pub size: Size,
}

impl Choice {
    /// The size for files of `kind`: the original one where the format has none to choose.
    pub const fn size_for(self, kind: Kind) -> Size {
        match self.format.has_size(kind) {
            true => self.size,
            false => Size::Original,
        }
    }
}

/// One [`Choice`] for each kind of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    pub audio: Choice,
    pub picture: Choice,
    pub video: Choice,
}

impl Choices {
    /// The choice for the files of `kind`.
    pub const fn of(&self, kind: Kind) -> Choice {
        match kind {
            Kind::Audio => self.audio,
            Kind::Picture => self.picture,
            Kind::Video => self.video,
        }
    }

    pub(crate) fn of_mut(&mut self, kind: Kind) -> &mut Choice {
        match kind {
            Kind::Audio => &mut self.audio,
            Kind::Picture => &mut self.picture,
            Kind::Video => &mut self.video,
        }
    }
}

impl Default for Choices {
    fn default() -> Self {
        let choice = |format| Choice {
            format,
            quality: Quality::default(),
            size: Size::default(),
        };
        Choices {
            audio: choice(Format::Mp3),
            picture: choice(Format::Jpg),
            video: choice(Format::Mp4),
        }
    }
}
