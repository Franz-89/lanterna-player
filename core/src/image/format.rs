//! Image format enum and extension classification.

use std::path::Path;

/// Container or codec family of an image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    Jpeg,
    Png,
    Gif,
    Webp,
    Avif,
    Heif,
    Bmp,
    Tiff,
    Ico,
    Tga,
    Qoi,
    Pnm,
    Exr,
    Hdr,
    Dds,
    Psd,
    Jpeg2000,
    Pcx,
    Sgi,
    SunRaster,
    Xbm,
    JpegLs,
    Dpx,
    Xwd,
    JpegXl,
    /// JPEG XR (`.jxr`, `.hdp`, `.wdp`), which only Windows reads (through WIC).
    JpegXr,
    Svg,
    Cur,
    /// A camera file (CR2, NEF, ARW, DNG...): shown through the picture it embeds or developed.
    Raw,
}

impl ImageFormat {
    /// Formats without a reliable magic header fall back on the file extension when no known
    /// signature matched.
    pub(crate) const fn allows_extension_fallback(self) -> bool {
        matches!(
            self,
            Self::Tga
                | Self::Pcx
                | Self::Pnm
                | Self::Xbm
                | Self::Sgi
                | Self::SunRaster
                | Self::Dpx
                | Self::Xwd
        )
    }

    /// Formats libmpv cannot open directly (or cannot turn on its screen) and that core converts to a
    /// cached PNG or JPEG before loading.
    pub const fn needs_conversion(self) -> bool {
        matches!(
            self,
            Self::JpegXl | Self::JpegXr | Self::Svg | Self::Ico | Self::Cur | Self::Raw
        )
    }

    /// The name of the format as a person says it: no word to translate.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::Gif => "GIF",
            Self::Webp => "WebP",
            Self::Avif => "AVIF",
            Self::Heif => "HEIF",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Ico => "ICO",
            Self::Tga => "TGA",
            Self::Qoi => "QOI",
            Self::Pnm => "PNM",
            Self::Exr => "OpenEXR",
            Self::Hdr => "Radiance HDR",
            Self::Dds => "DDS",
            Self::Psd => "PSD",
            Self::Jpeg2000 => "JPEG 2000",
            Self::Pcx => "PCX",
            Self::Sgi => "SGI",
            Self::SunRaster => "Sun Raster",
            Self::Xbm => "XBM",
            Self::JpegLs => "JPEG-LS",
            Self::Dpx => "DPX",
            Self::Xwd => "XWD",
            Self::JpegXl => "JPEG XL",
            Self::JpegXr => "JPEG XR",
            Self::Svg => "SVG",
            Self::Cur => "CUR",
            Self::Raw => "Camera RAW",
        }
    }
}

/// Classifies an image format by its file extension, ignoring ASCII case.
pub fn format_of_path(path: &Path) -> Option<ImageFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let format = match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" | "mpo" | "jps" | "insp" => ImageFormat::Jpeg,
        "png" | "apng" => ImageFormat::Png,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "avif" => ImageFormat::Avif,
        "heic" | "heif" | "hif" => ImageFormat::Heif,
        "bmp" | "dib" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "tga" => ImageFormat::Tga,
        "qoi" => ImageFormat::Qoi,
        "pbm" | "pgm" | "ppm" | "pnm" | "pam" | "pfm" => ImageFormat::Pnm,
        "exr" => ImageFormat::Exr,
        "hdr" => ImageFormat::Hdr,
        "dds" => ImageFormat::Dds,
        "psd" => ImageFormat::Psd,
        "jp2" | "j2k" => ImageFormat::Jpeg2000,
        "pcx" => ImageFormat::Pcx,
        "sgi" | "rgb" => ImageFormat::Sgi,
        "ras" => ImageFormat::SunRaster,
        "xbm" => ImageFormat::Xbm,
        "jls" => ImageFormat::JpegLs,
        "dpx" => ImageFormat::Dpx,
        "xwd" => ImageFormat::Xwd,
        "jxl" => ImageFormat::JpegXl,
        "jxr" | "hdp" | "wdp" => ImageFormat::JpegXr,
        "svg" | "svgz" => ImageFormat::Svg,
        "cur" => ImageFormat::Cur,
        "cr2" | "cr3" | "crw" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "raf" | "rw2" | "rwl"
        | "orf" | "dng" | "pef" | "srw" | "erf" | "kdc" | "dcr" | "dcs" | "mrw" | "mef" | "mos"
        | "iiq" | "3fr" | "fff" | "x3f" => ImageFormat::Raw,
        _ => return None,
    };
    Some(format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::formats::IMAGE_EXTENSIONS;

    #[test]
    fn every_image_extension_maps_to_a_format() {
        for ext in IMAGE_EXTENSIONS {
            let path = format!("sample.{ext}");
            assert!(
                format_of_path(Path::new(&path)).is_some(),
                "unmapped image extension: {ext}"
            );
        }
    }

    #[test]
    fn format_of_path_ignores_ascii_case() {
        assert_eq!(
            format_of_path(Path::new("IMG.JPEG")),
            Some(ImageFormat::Jpeg)
        );
        assert_eq!(format_of_path(Path::new("a.APNG")), Some(ImageFormat::Png));
        assert_eq!(format_of_path(Path::new("a.Hif")), Some(ImageFormat::Heif));
        assert_eq!(
            format_of_path(Path::new("a.JXL")),
            Some(ImageFormat::JpegXl)
        );
        assert_eq!(
            format_of_path(Path::new("a.WDP")),
            Some(ImageFormat::JpegXr)
        );
        assert_eq!(format_of_path(Path::new("a.SVGZ")), Some(ImageFormat::Svg));
        assert_eq!(format_of_path(Path::new("a.CUR")), Some(ImageFormat::Cur));
        assert_eq!(format_of_path(Path::new("a.NEF")), Some(ImageFormat::Raw));
        assert_eq!(format_of_path(Path::new("a.dng")), Some(ImageFormat::Raw));
        assert_eq!(format_of_path(Path::new("a.tif")), Some(ImageFormat::Tiff));
        assert_eq!(format_of_path(Path::new("a.ari")), None);
        assert_eq!(format_of_path(Path::new("a.raw")), None);
        assert_eq!(format_of_path(Path::new("a.mp4")), None);
        assert_eq!(format_of_path(Path::new("noext")), None);
    }

    #[test]
    fn converted_formats_do_not_fall_back_on_extension() {
        for fmt in [
            ImageFormat::JpegXl,
            ImageFormat::JpegXr,
            ImageFormat::Svg,
            ImageFormat::Ico,
            ImageFormat::Cur,
            ImageFormat::Raw,
        ] {
            assert!(fmt.needs_conversion());
            assert!(!fmt.allows_extension_fallback());
        }
        assert!(!ImageFormat::Png.needs_conversion());
    }
}
