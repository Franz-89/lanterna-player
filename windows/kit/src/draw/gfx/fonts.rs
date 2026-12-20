//! Fonts: families, text formats and the per-language font set.

use super::Result;
use crate::theme::{self};
use crate::util::{utf16, wide};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows_core::PCWSTR;

/// Alignment of single-line text inside its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Text formats of the interface. Sizes are in dip: the device context scales them.
pub struct Fonts {
    pub dwrite: IDWriteFactory,
    pub body: IDWriteTextFormat,
    pub body_right: IDWriteTextFormat,
    /// Small left-aligned text, one line.
    pub note: IDWriteTextFormat,
    /// Small left-aligned text that wraps, anchored at the top.
    pub note_wrap: IDWriteTextFormat,
    pub title: IDWriteTextFormat,
    pub osd: IDWriteTextFormat,
    /// The notice font, wrapping onto several lines instead of one trimmed line.
    pub osd_wrap: IDWriteTextFormat,
    pub button: IDWriteTextFormat,
    /// Cardinal letters of the 360 compass.
    pub compass: IDWriteTextFormat,
    pub empty_name: IDWriteTextFormat,
    pub empty_hint: IDWriteTextFormat,
    pub chevron: IDWriteTextFormat,
    pub icon_small: IDWriteTextFormat,
    pub icon_play: IDWriteTextFormat,
    pub icon_glyph: IDWriteTextFormat,
}

fn has_family(dwrite: &IDWriteFactory, name: &str) -> bool {
    // SAFETY: out-parameters point to live locals; the family name is NUL terminated and outlives the call.
    unsafe {
        let mut collection = None;
        if dwrite
            .GetSystemFontCollection(&mut collection, false)
            .is_err()
        {
            return false;
        }
        let Some(collection) = collection else {
            return false;
        };
        let (mut index, mut exists) = (0u32, false.into());
        let w = wide(name);
        collection
            .FindFamilyName(PCWSTR(w.as_ptr()), &mut index, &mut exists)
            .is_ok()
            && exists.as_bool()
    }
}

fn pick_family(dwrite: &IDWriteFactory, candidates: &[&str]) -> String {
    candidates
        .iter()
        .find(|n| has_family(dwrite, n))
        .or(candidates.last())
        .map_or_else(|| "Segoe UI".to_string(), |s| (*s).to_string())
}

fn make_format(
    dwrite: &IDWriteFactory,
    family: &str,
    locale: PCWSTR,
    weight: DWRITE_FONT_WEIGHT,
    size: f32,
    align: Align,
    ellipsis: bool,
) -> Result<IDWriteTextFormat> {
    // SAFETY: arguments are valid; `w` outlives the call.
    unsafe {
        let w = wide(family);
        let f = dwrite.CreateTextFormat(
            PCWSTR(w.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            locale,
        )?;
        f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        f.SetTextAlignment(match align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        if ellipsis {
            let sign = dwrite.CreateEllipsisTrimmingSign(&f)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            f.SetTrimming(&trimming, &sign)?;
        }
        Ok(f)
    }
}

impl Fonts {
    pub fn new() -> Result<Fonts> {
        Self::for_language(crate::strings::language())
    }

    pub fn for_language(lang: crate::strings::Lang) -> Result<Fonts> {
        // SAFETY: creating the shared DirectWrite factory has no preconditions.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let ui = pick_family(&dwrite, theme::UI_FONTS);
        let icons = pick_family(&dwrite, theme::ICON_FONTS);
        let locale = wide(lang.code());
        let format = |family: &str, weight, size, align, ellipsis| {
            make_format(
                &dwrite,
                family,
                PCWSTR(locale.as_ptr()),
                weight,
                size,
                align,
                ellipsis,
            )
        };
        let n = DWRITE_FONT_WEIGHT_NORMAL;
        Ok(Fonts {
            body: format(&ui, n, theme::FONT_BODY, Align::Left, false)?,
            body_right: format(&ui, n, theme::FONT_BODY, Align::Right, false)?,
            note: format(&ui, n, theme::FONT_SMALL, Align::Left, true)?,
            note_wrap: {
                let f = format(&ui, n, theme::FONT_SMALL, Align::Left, false)?;
                // SAFETY: plain property setters on a format we own.
                unsafe {
                    f.SetParagraphAlignment(
                        windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                    )?;
                    f.SetWordWrapping(
                        windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_WRAP,
                    )?;
                }
                f
            },
            title: format(
                &ui,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                theme::FONT_TITLE,
                Align::Left,
                true,
            )?,
            osd: format(
                &ui,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                theme::FONT_OSD,
                Align::Center,
                true,
            )?,
            osd_wrap: {
                let f = format(
                    &ui,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    theme::FONT_OSD,
                    Align::Center,
                    true,
                )?;
                // SAFETY: plain property setters on a format we own. The paragraph stays centred;
                // the ellipsis trimming of the format cuts what does not fit the last line.
                unsafe {
                    f.SetWordWrapping(
                        windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
                    )?;
                }
                f
            },
            button: format(
                &ui,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                theme::FONT_BODY,
                Align::Center,
                true,
            )?,
            compass: format(
                &ui,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                theme::FONT_COMPASS,
                Align::Center,
                false,
            )?,
            empty_name: format(
                &ui,
                DWRITE_FONT_WEIGHT_LIGHT,
                theme::FONT_EMPTY_NAME,
                Align::Center,
                false,
            )?,
            empty_hint: format(&ui, n, theme::FONT_BODY + 1.0, Align::Center, true)?,
            chevron: format(&icons, n, theme::CHEVRON_SIZE, Align::Center, false)?,
            icon_small: format(&icons, n, theme::ICON_SIZE, Align::Center, false)?,
            icon_play: format(&icons, n, theme::PLAY_ICON_SIZE, Align::Center, false)?,
            icon_glyph: format(&icons, n, theme::GLYPH_ICON_SIZE, Align::Center, false)?,
            dwrite,
        })
    }

    /// Cached icon formats in dip.
    pub fn icon(&self, size: f32) -> &IDWriteTextFormat {
        if (size - theme::CHEVRON_SIZE).abs() < 0.5 {
            &self.chevron
        } else if (size - theme::GLYPH_ICON_SIZE).abs() < 0.5 {
            &self.icon_glyph
        } else if (size - theme::PLAY_ICON_SIZE).abs() < 0.5 {
            &self.icon_play
        } else {
            &self.icon_small
        }
    }

    /// Width in dip of `text` laid out on one line with `format`.
    pub fn measure(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let t = utf16(text);
        // SAFETY: the layout is created from a valid slice and used only inside this block.
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&t, format, 4096.0, 64.0) else {
                return 0.0;
            };
            let mut m = Default::default();
            if layout.GetMetrics(&mut m).is_ok() {
                m.widthIncludingTrailingWhitespace
            } else {
                0.0
            }
        }
    }

    /// A wrapped, top-aligned format for text whose measured height drives layout.
    pub fn wrapped(
        &self,
        size: f32,
        align: Align,
        lang: crate::strings::Lang,
    ) -> Result<IDWriteTextFormat> {
        let family = pick_family(&self.dwrite, theme::UI_FONTS);
        let locale = wide(lang.code());
        let format = make_format(
            &self.dwrite,
            &family,
            PCWSTR(locale.as_ptr()),
            DWRITE_FONT_WEIGHT_NORMAL,
            size,
            align,
            false,
        )?;
        // A long path can contain a segment with no natural breaking points.
        unsafe {
            use windows::Win32::Graphics::DirectWrite::{
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
            };
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
        }
        Ok(format)
    }

    /// Number of lines `text` takes in `width` dip with `format`.
    pub fn line_count(&self, text: &str, format: &IDWriteTextFormat, width: f32) -> Result<usize> {
        // SAFETY: the layout is created from a valid slice and used only inside this block.
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&utf16(text), format, width, f32::MAX)?;
            let mut metrics = Default::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(metrics.lineCount.max(1) as usize)
        }
    }

    pub fn wrapped_height(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        width: f32,
    ) -> Result<f32> {
        // DirectWrite measures the same text and format that Canvas will draw.
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&utf16(text), format, width, f32::MAX)?;
            let mut metrics = Default::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(metrics.height.ceil() + 1.0)
        }
    }
}
