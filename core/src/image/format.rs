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

/// The image extensions and the format each one names, the one list both [`format_of_path`] and
/// [`IMAGE_EXTENSIONS`] come from. `windows_only` ones name a format every system knows, but only
/// Windows has a decoder for it, so the file pickers list them there alone.
macro_rules! image_extensions {
    (
        $($ext:literal => $format:ident,)*
        windows_only { $($win_ext:literal => $win_format:ident,)* }
    ) => {
        /// Extensions treated as images (still and animated), lowercase without the dot.
        pub const IMAGE_EXTENSIONS: &[&str] = &[
            $($ext,)*
            $(#[cfg(windows)] $win_ext,)*
        ];

        fn format_of_extension(ext: &str) -> Option<ImageFormat> {
            Some(match ext {
                $($ext => ImageFormat::$format,)*
                $($win_ext => ImageFormat::$win_format,)*
                _ => return None,
            })
        }
    };
}

#[rustfmt::skip]
image_extensions! {
    "jpg" => Jpeg, "jpeg" => Jpeg, "jpe" => Jpeg, "jfif" => Jpeg, "mpo" => Jpeg, "jps" => Jpeg,
    "insp" => Jpeg,
    "png" => Png, "apng" => Png,
    "gif" => Gif,
    "webp" => Webp,
    "avif" => Avif,
    "heic" => Heif, "heif" => Heif, "hif" => Heif,
    "bmp" => Bmp, "dib" => Bmp,
    "tif" => Tiff, "tiff" => Tiff,
    "ico" => Ico,
    "tga" => Tga,
    "qoi" => Qoi,
    "pbm" => Pnm, "pgm" => Pnm, "ppm" => Pnm, "pnm" => Pnm, "pam" => Pnm, "pfm" => Pnm,
    "exr" => Exr,
    "hdr" => Hdr,
    "dds" => Dds,
    "psd" => Psd,
    "jp2" => Jpeg2000, "j2k" => Jpeg2000,
    "pcx" => Pcx,
    "sgi" => Sgi, "rgb" => Sgi,
    "ras" => SunRaster,
    "xbm" => Xbm,
    "jls" => JpegLs,
    "dpx" => Dpx,
    "xwd" => Xwd,
    "jxl" => JpegXl,
    "svg" => Svg, "svgz" => Svg,
    "cur" => Cur,
    "cr2" => Raw, "cr3" => Raw, "crw" => Raw, "nef" => Raw, "nrw" => Raw, "arw" => Raw,
    "srf" => Raw, "sr2" => Raw, "raf" => Raw, "rw2" => Raw, "rwl" => Raw, "orf" => Raw,
    "dng" => Raw, "pef" => Raw, "srw" => Raw, "erf" => Raw, "kdc" => Raw, "dcr" => Raw,
    "dcs" => Raw, "mrw" => Raw, "mef" => Raw, "mos" => Raw, "iiq" => Raw, "3fr" => Raw,
    "fff" => Raw, "x3f" => Raw,
    windows_only { "jxr" => JpegXr, "hdp" => JpegXr, "wdp" => JpegXr, }
}

/// Classifies an image format by its file extension, ignoring ASCII case.
pub fn format_of_path(path: &Path) -> Option<ImageFormat> {
    format_of_extension(&path.extension()?.to_str()?.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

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
