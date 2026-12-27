//! The size a picture or a video is converted to: the longest side of the picture as it is seen.

/// The longest side asked for the new file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Size {
    /// The size of the source.
    #[default]
    Original,
    Uhd,
    FullHd,
    Hd,
    /// One of [`Size::STEPS`].
    Custom(u32),
}

/// The longest side Custom starts from when the size was the original one.
const CUSTOM_START: u32 = 1600;

impl Size {
    /// The sizes Custom moves over, smallest first.
    pub const STEPS: [u32; 15] = [
        320, 480, 640, 800, 1024, 1200, 1280, 1600, 1920, 2048, 2560, 3000, 3840, 5120, 7680,
    ];

    /// The longest side in pixels, `None` for the original size.
    pub const fn longest(self) -> Option<u32> {
        match self {
            Size::Original => None,
            Size::Uhd => Some(3840),
            Size::FullHd => Some(1920),
            Size::Hd => Some(1280),
            Size::Custom(longest) => Some(longest),
        }
    }

    /// The width and height a picture of `size` gets, `None` when nothing changes: a picture is
    /// never made larger. Proportions are kept, and no side becomes 0.
    pub fn fit(self, size: (u32, u32)) -> Option<(u32, u32)> {
        let limit = self.longest()?;
        let (width, height) = size;
        let longest = width.max(height);
        if longest <= limit {
            return None;
        }
        let side = |side: u32| {
            let scaled =
                (u64::from(side) * u64::from(limit) + u64::from(longest) / 2) / u64::from(longest);
            // No side is longer than the longest, so it is at most `limit`.
            (scaled as u32).max(1)
        };
        Some((side(width), side(height)))
    }

    /// The step before this size, `None` for the original size and for the first step.
    pub fn smaller(self) -> Option<Size> {
        let now = self.longest()?;
        let step = Size::STEPS.into_iter().rev().find(|&step| step < now)?;
        Some(Size::Custom(step))
    }

    /// The step after this size, `None` for the original size and for the last step.
    pub fn larger(self) -> Option<Size> {
        let now = self.longest()?;
        let step = Size::STEPS.into_iter().find(|&step| step > now)?;
        Some(Size::Custom(step))
    }

    /// Custom at the longest side of this size, at 1600 from the original one.
    pub fn custom(self) -> Size {
        Size::Custom(self.longest().unwrap_or(CUSTOM_START))
    }

    /// The name saved in the settings.
    pub fn id(self) -> String {
        match self {
            Size::Original => "original".to_owned(),
            Size::Uhd => "4k".to_owned(),
            Size::FullHd => "1080p".to_owned(),
            Size::Hd => "720p".to_owned(),
            Size::Custom(longest) => format!("custom:{longest}"),
        }
    }

    /// The size saved as `id`. Custom only takes one of [`Size::STEPS`].
    pub fn from_id(id: &str) -> Option<Size> {
        let fixed = [Size::Original, Size::Uhd, Size::FullHd, Size::Hd];
        if let Some(size) = fixed.into_iter().find(|size| size.id() == id) {
            return Some(size);
        }
        let longest = id.strip_prefix("custom:")?.parse().ok()?;
        Size::STEPS
            .contains(&longest)
            .then_some(Size::Custom(longest))
    }
}

#[cfg(test)]
mod tests;
