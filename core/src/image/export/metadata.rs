//! What a picture carries besides its pixels, which formats hold it, and what is said of the rest.

use crate::convert::{Format, Loss};
use crate::image::convert::png_out::Ancillary;
use crate::image::save::{Dropped, MAX_JPEG_EXIF, MAX_XMP};

use super::{Picture, PictureFacts, keeps};

/// The metadata there is to write. A block is told by its length, as a JPEG limits it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub exif: Option<usize>,
    pub xmp: Option<usize>,
    /// IPTC data of a JPEG.
    pub iptc: bool,
    /// Comments of a JPEG.
    pub comments: bool,
    /// Text chunks of a PNG.
    pub texts: bool,
    /// The print size of a picture, in pixels for each metre.
    pub density: bool,
}

impl Held {
    pub(super) fn of(picture: &Picture) -> Self {
        let extras = &picture.extras;
        Held {
            exif: picture.exif.as_ref().map(Vec::len),
            // The generated panorama packet has a loss of its own.
            xmp: if picture.unrolled {
                None
            } else {
                picture.xmp.as_ref().map(Vec::len)
            },
            iptc: extras.iptc.is_some(),
            comments: !extras.comments.is_empty(),
            texts: has_texts(&extras.png),
            density: pixels_per_metre(&extras.png).is_some(),
        }
    }

    /// Whether a file of `format` cannot hold something of this.
    fn exceeds(&self, format: Format) -> bool {
        use Format::*;
        let exif = self.exif.is_some_and(|len| match format {
            Jpg => len > MAX_JPEG_EXIF,
            Png | WebP | Avif | Tiff => false,
            _ => true,
        });
        let xmp = self
            .xmp
            .is_some_and(|len| !holds_xmp(format) || format == Jpg && len > MAX_XMP);
        exif || xmp
            || (format != Jpg && (self.iptc || self.comments))
            || (format != Png && self.texts)
            || (!matches!(format, Jpg | Png | Tiff | Bmp) && self.density)
    }
}

pub(super) fn holds_xmp(format: Format) -> bool {
    matches!(
        format,
        Format::Jpg | Format::Png | Format::WebP | Format::Tiff
    )
}

/// A full sphere with its horizon already level and its initial view straight ahead.
pub(super) fn panorama_xmp((width, height): (u32, u32)) -> String {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:GPano="http://ns.google.com/photos/1.0/panorama/"
 GPano:ProjectionType="equirectangular" GPano:UsePanoramaViewer="True"
 GPano:FullPanoWidthPixels="{width}" GPano:FullPanoHeightPixels="{height}"
 GPano:CroppedAreaImageWidthPixels="{width}" GPano:CroppedAreaImageHeightPixels="{height}"
 GPano:CroppedAreaLeftPixels="0" GPano:CroppedAreaTopPixels="0"/>
</rdf:RDF>
</x:xmpmeta>"#
    )
}

fn has_texts(chunks: &Ancillary) -> bool {
    !(chunks.latin1.is_empty() && chunks.compressed.is_empty() && chunks.international.is_empty())
}

/// The print size of `chunks`, when it has a unit.
pub(super) fn pixels_per_metre(chunks: &Ancillary) -> Option<(u32, u32)> {
    let dims = chunks.pixel_dims?;
    (dims.unit == png::Unit::Meter).then_some((dims.xppu, dims.yppu))
}

/// Whether the format keeps 16 bits for each sample.
pub(super) fn keeps_sixteen(format: Format) -> bool {
    matches!(format, Format::Png | Format::Tiff)
}

/// What of a source is not in a file of one format, apart from what only its pixels say.
pub(super) struct Source<'a> {
    pub dropped: &'a [Dropped],
    pub held: Held,
    pub animated: bool,
    /// Transparency the new file does not keep.
    pub flattened: bool,
    /// More than 8 bits for each sample that the new file does not keep.
    pub shallower: bool,
    /// The colour profile of the source was not followed.
    pub unmanaged: bool,
}

pub(super) fn losses(source: &Source, format: Format) -> Vec<Loss> {
    let mut lost = Vec::new();
    let mut note = |loss| {
        if !lost.contains(&loss) {
            lost.push(loss);
        }
    };
    if source.flattened {
        note(Loss::Transparency);
    }
    if source.animated {
        note(Loss::Animation);
    }
    if source.shallower {
        note(Loss::Depth);
    }
    for dropped in source.dropped {
        note(match dropped {
            Dropped::GainMap => Loss::Hdr,
            Dropped::MotionClip | Dropped::LivePhoto => Loss::Clip,
            _ => Loss::Metadata,
        });
    }
    if source.held.exceeds(format) || source.unmanaged {
        note(Loss::Metadata);
    }
    lost
}

/// The losses a conversion to `format` is sure to have, from the headers. What only the pixels say
/// (colours beyond those of a GIF, its partial transparency) is left out, and comes from the write.
pub(crate) fn will_lose(facts: &PictureFacts, format: Format) -> Vec<Loss> {
    let mut lost = losses(
        &Source {
            dropped: &facts.lost,
            held: facts.held,
            animated: facts.frames > 1 && !keeps(facts.format, format),
            flattened: matches!(format, Format::Jpg | Format::Bmp)
                && facts.transparent == Some(true),
            shallower: facts.sixteen && !keeps_sixteen(format),
            // Only reading the profile says it.
            unmanaged: false,
        },
        format,
    );
    if facts.unrolled && !holds_xmp(format) {
        lost.push(Loss::Spherical);
    }
    lost
}
