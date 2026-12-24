//! The turn of a TIFF: the Orientation tag of its first directory, the one that is shown. The tag is
//! overwritten where it is, for which only the header and that directory are read. A file without
//! one gets a copy with a new directory at its end, which the header then points at; the old one
//! stays, unused, so every offset of the file keeps its meaning.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use super::ifd::Ifd0;
use super::{Patch, Plan, Rewrite, SaveError, read_bytes, read_whole};
use crate::common::binary::bytes::Endian;
use crate::image::orientation::tiff_file_orientation;

const HEADER: usize = 8;

pub(super) fn orientation(file: &mut BufReader<File>) -> u8 {
    tiff_file_orientation(file)
}

pub(super) fn plan(real: &Path, len: u64, new: u8) -> Result<Plan, SaveError> {
    const BAD: SaveError = SaveError::Refused("the directory does not parse");
    let mut file = File::open(real)?;
    let mut block = [0u8; HEADER];
    file.by_ref().take(HEADER as u64).read_exact(&mut block)?;
    let order = Endian::of_tiff(&block).ok_or(BAD)?;
    match order.u16(&block, 2) {
        Some(42) => {}
        Some(43) => return Err(SaveError::Refused("a BigTIFF")),
        _ => return Err(BAD),
    }
    let at = u64::from(order.u32(&block, 4).ok_or(BAD)?);
    if at < HEADER as u64 || at.checked_add(2).is_none_or(|end| end > len) {
        return Err(BAD);
    }
    let count = read_bytes(&mut file, at, 2)?;
    let size = 2 + usize::from(order.u16(&count, 0).ok_or(BAD)?) * 12 + 4;
    if at + size as u64 > len {
        return Err(BAD);
    }
    // The header and the directory as one block, the directory right after the header: what the
    // reader of an EXIF block takes.
    let mut tiff = block.to_vec();
    tiff[4..].copy_from_slice(&order.u32_bytes(HEADER as u32));
    tiff.extend(read_bytes(&mut file, at, size)?);
    let ifd = Ifd0::read(&tiff)?;
    if ifd.shown(&tiff) == new {
        return Ok(Plan::Nothing);
    }
    match ifd.orientation {
        Some(entry) => {
            if !ifd.is_one_short(&tiff, entry) {
                return Err(SaveError::Refused("the Orientation tag is not a short"));
            }
            let value = entry + 8;
            Ok(Plan::InPlace(vec![Patch {
                at: at + (value - HEADER) as u64,
                old: tiff[value..value + 2].to_vec(),
                new: order.u16_bytes(u16::from(new)).to_vec(),
            }]))
        }
        None => add_tag(real, len, &tiff, &ifd, new),
    }
}

fn add_tag(real: &Path, len: u64, tiff: &[u8], ifd: &Ifd0, new: u8) -> Result<Plan, SaveError> {
    let before = ifd.first_after_orientation(tiff);
    if !ifd.is_split_at(tiff, before) {
        return Err(SaveError::Refused("the directory is not sorted"));
    }
    let directory = ifd.with_orientation(tiff, before, new)?;
    let data = read_whole(real, len)?;
    let end = data.len();
    let pad = end % 2;
    let at = u32::try_from(end + pad).map_err(|_| SaveError::Refused("the file is too big"))?;
    let mut prefix = data.clone();
    prefix[4..HEADER].copy_from_slice(&ifd.order.u32_bytes(at));
    prefix.resize(end + pad, 0);
    prefix.extend_from_slice(&directory);
    Ok(Plan::Rewrite(Rewrite {
        data,
        prefix,
        tail_from: end,
        patches: Vec::new(),
        check: Box::new(move |data, written| {
            // What was there is as it was, but for where the header says the directory is.
            let kept = written.get(..4) == data.get(..4)
                && written.get(HEADER..data.len()) == data.get(HEADER..);
            if !kept || written.get(at as usize..) != Some(&directory[..]) {
                return Err(SaveError::bad_copy("the copy changes more than planned"));
            }
            Ok(())
        }),
    }))
}

#[cfg(test)]
mod tests;
