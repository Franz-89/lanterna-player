//! The Photoshop segment (APP13) of a JPEG: of its resources only the IPTC-IIM one (captions,
//! keywords, credits) is kept. The others describe the old file: thumbnails, the digest of the
//! IPTC data, the profile (carried on its own), print settings.

const NAME: &[u8] = b"Photoshop 3.0\0";
const SIGNATURE: &[u8] = b"8BIM";
const IPTC: u16 = 0x0404;
/// Resources that are left out without being missed: two thumbnails, the IPTC digest (stale as
/// soon as the pixels change) and the profile.
const REGENERATED: [u16; 4] = [0x0409, 0x040C, 0x0425, 0x040F];
/// The most an APP13 payload can hold.
const MAX_PAYLOAD: usize = 65_535 - 2;
const MAX_RESOURCES: usize = 4096;

/// What the Photoshop segments of a file hold that is carried over.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Found {
    /// The IPTC-IIM data.
    pub(super) iptc: Option<Vec<u8>>,
    /// Some resource other than the IPTC data and the regenerated ones was left out.
    pub(super) left_out: bool,
}

fn be32(b: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize)
}

/// The IPTC data of the payloads of the APP13 segments (each starts with the name).
pub(super) fn find<'a>(payloads: impl IntoIterator<Item = &'a [u8]>) -> Found {
    let mut found = Found::default();
    let mut count = 0;
    for payload in payloads {
        let Some(mut rest) = payload.strip_prefix(NAME) else {
            continue;
        };
        while let Some(after) = rest.strip_prefix(SIGNATURE) {
            count += 1;
            if count > MAX_RESOURCES || after.len() < 2 {
                found.left_out = true;
                break;
            }
            let id = u16::from_be_bytes([after[0], after[1]]);
            // A name as a length byte and text, padded to an even size.
            let name = 1 + usize::from(after.get(2).copied().unwrap_or(0));
            let name = name + name % 2;
            let Some(size) = after.get(2 + name..).and_then(be32) else {
                found.left_out = true;
                break;
            };
            let start = 2 + name + 4;
            let Some(data) = after.get(start..start.saturating_add(size)) else {
                found.left_out = true;
                break;
            };
            if id == IPTC {
                found.iptc.get_or_insert_with(|| data.to_vec());
            } else if !REGENERATED.contains(&id) {
                found.left_out = true;
            }
            rest = after.get(start + size + size % 2..).unwrap_or(&[]);
        }
        if !rest.is_empty() {
            found.left_out = true;
        }
    }
    found
}

/// The payload of one APP13 segment that holds `iptc` alone; `None` when it does not fit.
pub(super) fn payload(iptc: &[u8]) -> Option<Vec<u8>> {
    let mut out = NAME.to_vec();
    out.extend_from_slice(SIGNATURE);
    out.extend_from_slice(&IPTC.to_be_bytes());
    // An empty name, padded to two bytes.
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&u32::try_from(iptc.len()).ok()?.to_be_bytes());
    out.extend_from_slice(iptc);
    if iptc.len() % 2 == 1 {
        out.push(0);
    }
    (out.len() <= MAX_PAYLOAD).then_some(out)
}
