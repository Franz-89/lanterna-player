//! The rows of an image information panel: what to say, with no word to translate. The app puts a
//! label of its own on each row and its own word on [`InfoValue::Present`].

use super::format::ImageFormat;
use super::meta::{Exif, Taken};

/// What a row tells; this is also the order of the rows of a picture. The rows of a 3D model
/// (`FileName`, `Format`, then the fields from `Triangles` on) come in the order of
/// `Player::image_info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoField {
    FileName,
    Format,
    Size,
    FileSize,
    Frames,
    Taken,
    Camera,
    Lens,
    Exposure,
    Focal,
    Location,
    /// A 3D model: triangles.
    Triangles,
    /// A 3D model: vertices.
    Vertices,
    /// A 3D model: the points of a cloud.
    Points,
    /// A 3D model: parts drawn with one material each.
    Parts,
    /// A 3D model: texture images.
    Textures,
    /// A 3D model: material libraries and textures the file names that are not on disk.
    MissingFiles,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoValue {
    Text(String),
    /// A yes the app writes in its own words (the picture has a location).
    Present,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoRow {
    pub field: InfoField,
    pub value: InfoValue,
}

/// What is known about the picture: from the file system, the player and its EXIF.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InfoFacts {
    pub file_name: Option<String>,
    pub format: Option<ImageFormat>,
    /// The size the picture is shown at, orientation applied.
    pub size: Option<(u32, u32)>,
    pub file_size: Option<u64>,
    /// Frames of an animation.
    pub frames: Option<u32>,
    pub exif: Exif,
}

/// The rows to show, in order; a row only when there is something to say.
pub fn info_rows(facts: &InfoFacts) -> Vec<InfoRow> {
    let exif = &facts.exif;
    let text = |field, value: Option<String>| {
        value.map(|value| InfoRow {
            field,
            value: InfoValue::Text(value),
        })
    };
    [
        text(
            InfoField::FileName,
            facts.file_name.clone().filter(|n| !n.is_empty()),
        ),
        text(
            InfoField::Format,
            facts.format.map(|f| f.display_name().to_owned()),
        ),
        text(InfoField::Size, facts.size.and_then(size_text)),
        text(InfoField::FileSize, facts.file_size.map(file_size_text)),
        text(
            InfoField::Frames,
            facts.frames.filter(|n| *n > 1).map(|n| n.to_string()),
        ),
        text(InfoField::Taken, exif.taken.map(taken_text)),
        text(InfoField::Camera, camera_text(exif)),
        text(InfoField::Lens, exif.lens.clone()),
        text(InfoField::Exposure, exposure_text(exif)),
        text(InfoField::Focal, focal_text(exif)),
        exif.has_gps.then_some(InfoRow {
            field: InfoField::Location,
            value: InfoValue::Present,
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// `6000 × 4000 (24 MP)`: megapixels with a decimal under 10, whole from 10, left out under 0.1.
fn size_text((width, height): (u32, u32)) -> Option<String> {
    if width == 0 || height == 0 {
        return None;
    }
    let megapixels = f64::from(width) * f64::from(height) / 1e6;
    let rounded = (megapixels * 10.0).round() / 10.0;
    let mp = if megapixels < 0.1 {
        String::new()
    } else if rounded < 10.0 {
        format!(" ({rounded:.1} MP)")
    } else {
        format!(" ({} MP)", megapixels.round())
    };
    Some(format!("{width} \u{d7} {height}{mp}"))
}

/// `3.2 MB`: units of 1024, one decimal; a size under a kilobyte in bytes.
pub(crate) fn file_size_text(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    // 1023.96 KB would print as 1024.0: it is 1.0 MB.
    while (value * 10.0).round() >= 10_240.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn taken_text(t: Taken) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute
    )
}

/// Maker and model without saying the maker twice: `Canon` + `Canon EOS R5` is `Canon EOS R5`,
/// `NIKON CORPORATION` + `NIKON D40` is `NIKON D40`, `SONY` + `ILCE-7M3` is `SONY ILCE-7M3`.
fn camera_text(exif: &Exif) -> Option<String> {
    match (exif.make.as_deref(), exif.model.as_deref()) {
        (Some(make), Some(model)) => {
            let model_lower = model.to_lowercase();
            let first_word = make.split_whitespace().next().unwrap_or(make);
            let repeated = [make, first_word]
                .iter()
                .any(|m| model_lower.starts_with(&m.to_lowercase()));
            Some(if repeated {
                model.to_owned()
            } else {
                format!("{make} {model}")
            })
        }
        (Some(only), None) | (None, Some(only)) => Some(only.to_owned()),
        (None, None) => None,
    }
}

/// A number with at most one decimal and no `.0`.
fn short_number(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
}

/// `1/250 s · f/2.8 · ISO 200`, the parts that are known. A time from 0.3 s up is in decimals.
fn exposure_text(exif: &Exif) -> Option<String> {
    let time = exif
        .exposure_secs
        .filter(|(n, d)| *n > 0 && *d > 0)
        .map(|(n, d)| {
            let secs = f64::from(n) / f64::from(d);
            if secs >= 0.3 {
                format!("{} s", short_number(secs))
            } else {
                format!("1/{} s", (f64::from(d) / f64::from(n)).round())
            }
        });
    let parts: Vec<String> = [
        time,
        exif.f_number.map(|f| format!("f/{}", short_number(f))),
        exif.iso.map(|iso| format!("ISO {iso}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

/// `35 mm`, with ` (52 mm)` after it when the 35 mm equivalent is known and not the same.
fn focal_text(exif: &Exif) -> Option<String> {
    let real = exif.focal_mm.map(|f| format!("{} mm", short_number(f)));
    let equivalent = exif.focal_35mm.filter(|eq| {
        exif.focal_mm
            .is_none_or(|f| (f - f64::from(*eq)).abs() >= 0.5)
    });
    match (real, equivalent) {
        (Some(real), Some(eq)) => Some(format!("{real} ({eq} mm)")),
        (Some(real), None) => Some(real),
        (None, Some(eq)) => Some(format!("{eq} mm")),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(rows: &[InfoRow], field: InfoField) -> Option<&str> {
        rows.iter()
            .find(|r| r.field == field)
            .and_then(|r| match &r.value {
                InfoValue::Text(t) => Some(t.as_str()),
                InfoValue::Present => None,
            })
    }

    #[test]
    fn nothing_known_gives_no_row() {
        assert!(info_rows(&InfoFacts::default()).is_empty());
    }

    #[test]
    fn rows_come_in_the_order_of_the_fields() {
        let facts = InfoFacts {
            file_name: Some("IMG_1.jpg".into()),
            format: Some(ImageFormat::Jpeg),
            size: Some((6000, 4000)),
            file_size: Some(3_355_443),
            frames: Some(12),
            exif: Exif {
                make: Some("Canon".into()),
                model: Some("Canon EOS R5".into()),
                lens: Some("RF24-70mm".into()),
                taken: Some(Taken {
                    year: 2026,
                    month: 12,
                    day: 21,
                    hour: 14,
                    minute: 5,
                    second: 9,
                    offset_minutes: None,
                }),
                exposure_secs: Some((1, 250)),
                f_number: Some(2.8),
                iso: Some(200),
                focal_mm: Some(35.0),
                focal_35mm: Some(52),
                has_gps: true,
            },
        };
        let rows = info_rows(&facts);
        let fields: Vec<_> = rows.iter().map(|r| r.field).collect();
        assert_eq!(
            fields,
            [
                InfoField::FileName,
                InfoField::Format,
                InfoField::Size,
                InfoField::FileSize,
                InfoField::Frames,
                InfoField::Taken,
                InfoField::Camera,
                InfoField::Lens,
                InfoField::Exposure,
                InfoField::Focal,
                InfoField::Location,
            ]
        );
        assert_eq!(
            value(&rows, InfoField::Size),
            Some("6000 \u{d7} 4000 (24 MP)")
        );
        assert_eq!(value(&rows, InfoField::FileSize), Some("3.2 MB"));
        assert_eq!(value(&rows, InfoField::Taken), Some("2026-12-21 14:05"));
        assert_eq!(value(&rows, InfoField::Camera), Some("Canon EOS R5"));
        assert_eq!(
            value(&rows, InfoField::Exposure),
            Some("1/250 s \u{b7} f/2.8 \u{b7} ISO 200")
        );
        assert_eq!(value(&rows, InfoField::Focal), Some("35 mm (52 mm)"));
        assert_eq!(rows.last().unwrap().value, InfoValue::Present);
    }

    #[test]
    fn megapixels_follow_their_rules() {
        assert_eq!(
            size_text((1920, 1080)).unwrap(),
            "1920 \u{d7} 1080 (2.1 MP)"
        );
        assert_eq!(size_text((3000, 3320)).unwrap(), "3000 \u{d7} 3320 (10 MP)");
        assert_eq!(size_text((3160, 3160)).unwrap(), "3160 \u{d7} 3160 (10 MP)");
        assert_eq!(size_text((100, 100)).unwrap(), "100 \u{d7} 100");
        assert_eq!(size_text((317, 317)).unwrap(), "317 \u{d7} 317 (0.1 MP)");
        assert_eq!(size_text((0, 5)), None);
    }

    #[test]
    fn file_sizes_use_units_of_1024() {
        assert_eq!(file_size_text(0), "0 B");
        assert_eq!(file_size_text(1023), "1023 B");
        assert_eq!(file_size_text(1024), "1.0 KB");
        assert_eq!(file_size_text(1024 * 1024 - 1), "1.0 MB");
        assert_eq!(file_size_text(3_355_443), "3.2 MB");
        assert_eq!(file_size_text(5 * 1024 * 1024 * 1024), "5.0 GB");
        assert_eq!(file_size_text(5000 * 1024 * 1024 * 1024), "5000.0 GB");
    }

    #[test]
    fn the_maker_is_not_said_twice() {
        let camera = |make: &str, model: &str| {
            camera_text(&Exif {
                make: Some(make.into()),
                model: Some(model.into()),
                ..Exif::default()
            })
        };
        assert_eq!(
            camera("Canon", "Canon EOS R5").as_deref(),
            Some("Canon EOS R5")
        );
        assert_eq!(
            camera("NIKON CORPORATION", "NIKON D40").as_deref(),
            Some("NIKON D40")
        );
        assert_eq!(camera("SONY", "ILCE-7M3").as_deref(), Some("SONY ILCE-7M3"));
        assert_eq!(
            camera("Apple", "iPhone 15").as_deref(),
            Some("Apple iPhone 15")
        );
    }

    #[test]
    fn exposure_keeps_the_known_parts() {
        let exposure = |secs: Option<(u32, u32)>, f: Option<f64>, iso: Option<u32>| {
            exposure_text(&Exif {
                exposure_secs: secs,
                f_number: f,
                iso,
                ..Exif::default()
            })
        };
        assert_eq!(exposure(Some((1, 2)), None, None).as_deref(), Some("0.5 s"));
        assert_eq!(exposure(Some((30, 1)), None, None).as_deref(), Some("30 s"));
        assert_eq!(
            exposure(Some((13, 10)), Some(4.0), None).as_deref(),
            Some("1.3 s \u{b7} f/4")
        );
        assert_eq!(
            exposure(Some((10, 2500)), None, Some(100)).as_deref(),
            Some("1/250 s \u{b7} ISO 100")
        );
        assert_eq!(
            exposure(Some((3, 10)), None, None).as_deref(),
            Some("0.3 s")
        );
        assert_eq!(exposure(None, None, None), None);
    }

    #[test]
    fn focal_shows_the_equivalent_only_when_it_differs() {
        let focal = |mm: Option<f64>, eq: Option<u32>| {
            focal_text(&Exif {
                focal_mm: mm,
                focal_35mm: eq,
                ..Exif::default()
            })
        };
        assert_eq!(focal(Some(50.0), Some(50)).as_deref(), Some("50 mm"));
        assert_eq!(
            focal(Some(8.8), Some(24)).as_deref(),
            Some("8.8 mm (24 mm)")
        );
        assert_eq!(focal(None, Some(24)).as_deref(), Some("24 mm"));
        assert_eq!(focal(None, None), None);
    }
}
