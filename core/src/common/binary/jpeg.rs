//! The marker structure of a JPEG file, read by every walker of core (metadata blocks, the
//! orientation, the embedded picture of a RAW file): which markers stand alone, which end the
//! headers and how long a segment is. What a walker does with a segment stays its own.

use super::bytes::be16;

/// What the bytes at a position that holds `0xFF` are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Marker {
    /// A fill byte: another `0xFF` follows, so the marker starts one byte later.
    Fill,
    /// A marker without a length: `TEM` (`0x01`) and `RSTn`, `SOI` (`0xD0..=0xD8`).
    Standalone(u8),
    /// A byte that ends the headers: a stuffed byte (`0x00`), `EOI` (`0xD9`) or `SOS` (`0xDA`).
    Terminal(u8),
    /// A segment: its marker and the length of its payload (the 2 bytes of the length excluded).
    Segment { code: u8, payload: u64 },
    /// A segment whose length field is smaller than itself, or that is cut: nothing more is read.
    Invalid,
}

/// Classifies the marker at the start of `head`, which holds at least the two bytes of the marker and,
/// for a segment, the two bytes of its length. A `head` that does not start with `0xFF` is
/// [`Marker::Invalid`].
pub(crate) fn marker(head: &[u8]) -> Marker {
    if head.first() != Some(&0xFF) {
        return Marker::Invalid;
    }
    let Some(&code) = head.get(1) else {
        return Marker::Invalid;
    };
    match code {
        0xFF => Marker::Fill,
        0x01 | 0xD0..=0xD8 => Marker::Standalone(code),
        0x00 | 0xD9 | 0xDA => Marker::Terminal(code),
        _ => match be16(head, 2) {
            Some(n) if n >= 2 => Marker::Segment {
                code,
                payload: u64::from(n) - 2,
            },
            _ => Marker::Invalid,
        },
    }
}

/// Whether the marker `code` is followed by a length field, so that a reader that takes the bytes one
/// by one knows how many to take for [`marker`].
pub(crate) fn has_length(code: u8) -> bool {
    !matches!(code, 0xFF | 0x00 | 0x01 | 0xD0..=0xDA)
}

/// Whether a start-of-frame marker (not the table and arithmetic-conditioning markers `DHT`, `JPG`
/// and `DAC` that sit among the `0xC0..=0xCF`) carries the size of the picture.
pub(crate) fn is_frame(code: u8) -> bool {
    matches!(code, 0xC0..=0xCF) && !matches!(code, 0xC4 | 0xC8 | 0xCC)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_told_apart() {
        assert_eq!(marker(&[0xFF, 0xFF, 0xE1, 0]), Marker::Fill);
        assert_eq!(marker(&[0xFF, 0xD8]), Marker::Standalone(0xD8));
        assert_eq!(marker(&[0xFF, 0x01]), Marker::Standalone(0x01));
        assert_eq!(marker(&[0xFF, 0xDA, 0, 8]), Marker::Terminal(0xDA));
        assert_eq!(marker(&[0xFF, 0xD9]), Marker::Terminal(0xD9));
        assert_eq!(marker(&[0xFF, 0x00]), Marker::Terminal(0x00));
        assert_eq!(
            marker(&[0xFF, 0xE1, 0x01, 0x02]),
            Marker::Segment {
                code: 0xE1,
                payload: 0x100
            }
        );
        // A length below 2 and a cut length are not segments; neither is a byte that is no marker.
        assert_eq!(marker(&[0xFF, 0xE1, 0, 1]), Marker::Invalid);
        assert_eq!(marker(&[0xFF, 0xE1, 0]), Marker::Invalid);
        assert_eq!(marker(&[0xFF]), Marker::Invalid);
        assert_eq!(marker(&[0x12, 0xE1, 0, 9]), Marker::Invalid);
        assert!(is_frame(0xC0) && is_frame(0xC2) && !is_frame(0xC4) && !is_frame(0xE1));
    }
}
