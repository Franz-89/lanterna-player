//! TIFF with LZW and the horizontal predictor. The EXIF block of a picture is a TIFF itself: it
//! opens the file as it is, so that every offset in it stays true, and the directory written after
//! the pixels takes its tags over.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use weezl::BitOrder;
use weezl::encode::Encoder;

use crate::common::binary::bytes::Endian;
use crate::convert::Failure;
use crate::image::edit::Samples;
use crate::image::save::icc_of;

use super::super::Picture;
use super::super::metadata::pixels_per_metre;
use super::{Raster, Want, running};

const ROWS_PER_STRIP: usize = 64;

const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;
const BYTE: u16 = 1;
const UNDEFINED: u16 = 7;

/// The tags that say how the pixels of a file lie, which are never taken from an EXIF block, and
/// those of the profile and the XMP packet.
const OWN: [u16; 27] = [
    254, 255, 256, 257, 258, 259, 262, 266, 273, 277, 278, 279, 284, 317, 320, 322, 323, 324, 325,
    338, 339, 347, 513, 514, 529, 700, 34675,
];

/// One entry of a directory; its value is in the byte order of the file.
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    value: Value,
}

enum Value {
    /// Written after the directory when longer than the entry holds.
    Bytes(Vec<u8>),
    /// The four bytes of an entry of the EXIF block, which say where the value is already.
    Kept([u8; 4]),
}

/// The entries of the first directory of `block` that the new one takes over, and its byte order.
fn taken(block: &[u8]) -> Option<(Endian, Vec<Entry>)> {
    let order = Endian::of_tiff(block)?;
    let at = order.u32(block, 4)? as usize;
    let count = usize::from(order.u16(block, at)?);
    let entries = (0..count)
        .filter_map(|i| {
            let entry = at + 2 + i * 12;
            Some(Entry {
                tag: order.u16(block, entry)?,
                kind: order.u16(block, entry + 2)?,
                count: order.u32(block, entry + 4)?,
                value: Value::Kept(block.get(entry + 8..entry + 12)?.try_into().ok()?),
            })
        })
        .filter(|e| !OWN.contains(&e.tag))
        .collect();
    Some((order, entries))
}

pub(super) fn write(picture: &Picture, to: &Path, cancel: &AtomicBool) -> Result<(), Failure> {
    let raster = Raster::of(
        picture,
        Want {
            sixteen: true,
            grey: true,
            ..Want::default()
        },
        cancel,
    )?;
    // A grey picture with alpha is left in colour: not every reader takes two channels.
    let raster = if raster.channels == 2 {
        Raster::of(
            picture,
            Want {
                sixteen: true,
                ..Want::default()
            },
            cancel,
        )?
    } else {
        raster
    };
    let block = picture
        .exif
        .as_deref()
        .and_then(|block| Some((block, taken(block)?)));
    let mut file = BufWriter::new(File::create(to)?);
    let (order, mut entries, mut at) = match block {
        Some((block, (order, entries))) => {
            // The header points to the directory, whose place is patched in at the end.
            file.write_all(block)?;
            (order, entries, block.len())
        }
        None => {
            file.write_all(b"II\x2a\0\0\0\0\0")?;
            (Endian::Little, Vec::new(), 8)
        }
    };
    let (width, height) = (raster.width as usize, raster.height as usize);
    let channels = raster.channels;
    let row = width * channels;
    let (mut offsets, mut lengths) = (Vec::new(), Vec::new());
    let mut bytes = Vec::new();
    for first in (0..height).step_by(ROWS_PER_STRIP) {
        running(cancel)?;
        let rows = ROWS_PER_STRIP.min(height - first);
        let span = first * row..(first + rows) * row;
        bytes.clear();
        match raster.data.as_ref() {
            Samples::Eight(v) => {
                for line in v[span].chunks_exact(row) {
                    bytes.extend_from_slice(&line[..channels]);
                    let differences = line[channels..].iter().zip(line);
                    bytes.extend(differences.map(|(v, left)| v.wrapping_sub(*left)));
                }
            }
            Samples::Sixteen(v) => {
                for line in v[span].chunks_exact(row) {
                    let first = line[..channels].iter().copied();
                    let differences = line[channels..].iter().zip(line);
                    let differences = differences.map(|(v, left)| v.wrapping_sub(*left));
                    bytes.extend(first.chain(differences).flat_map(|v| order.u16_bytes(v)));
                }
            }
        }
        // A new one for each strip, with the early change of code size TIFF has.
        let strip = Encoder::with_tiff_size_switch(BitOrder::Msb, 8)
            .encode(&bytes)
            .map_err(|e| Failure::Tool(format!("LZW: {e}")))?;
        file.write_all(&strip)?;
        offsets.push(at as u32);
        lengths.push(strip.len() as u32);
        at += strip.len();
    }

    let shorts = |values: &[u16]| values.iter().flat_map(|v| order.u16_bytes(*v)).collect();
    let longs = |values: &[u32]| values.iter().flat_map(|v| order.u32_bytes(*v)).collect();
    let mut add = |tag: u16, kind: u16, count: usize, value: Vec<u8>| {
        entries.retain(|e| e.tag != tag);
        entries.push(Entry {
            tag,
            kind,
            count: count as u32,
            value: Value::Bytes(value),
        });
    };
    let depth = match raster.data.as_ref() {
        Samples::Eight(_) => 8,
        Samples::Sixteen(_) => 16,
    };
    add(256, LONG, 1, longs(&[raster.width]));
    add(257, LONG, 1, longs(&[raster.height]));
    add(258, SHORT, channels, shorts(&vec![depth; channels]));
    // LZW, grey or RGB, the channels of a pixel together.
    add(259, SHORT, 1, shorts(&[5]));
    add(262, SHORT, 1, shorts(&[if channels == 1 { 1 } else { 2 }]));
    add(273, LONG, offsets.len(), longs(&offsets));
    add(277, SHORT, 1, shorts(&[channels as u16]));
    add(278, LONG, 1, longs(&[ROWS_PER_STRIP as u32]));
    add(279, LONG, lengths.len(), longs(&lengths));
    add(284, SHORT, 1, shorts(&[1]));
    add(317, SHORT, 1, shorts(&[2]));
    if channels == 4 {
        // Alpha that the colours are not multiplied by.
        add(338, SHORT, 1, shorts(&[2]));
    }
    if let Some((x, y)) = pixels_per_metre(&picture.extras.png) {
        // Pixels for each centimetre.
        add(282, RATIONAL, 1, longs(&[x, 100]));
        add(283, RATIONAL, 1, longs(&[y, 100]));
        add(296, SHORT, 1, shorts(&[3]));
    }
    if let Some(xmp) = &picture.xmp {
        add(700, BYTE, xmp.len(), xmp.clone());
    }
    if let Some(icc) = icc_of(&picture.profile) {
        add(34675, UNDEFINED, icc.len(), icc);
    }
    entries.sort_by_key(|e| e.tag);

    // Everything longer than an entry holds, then the directory, each on an even place.
    let pad = |file: &mut BufWriter<File>, at: &mut usize| -> std::io::Result<()> {
        if *at % 2 == 1 {
            file.write_all(&[0])?;
            *at += 1;
        }
        Ok(())
    };
    let mut directory = order.u16_bytes(entries.len() as u16).to_vec();
    for entry in entries {
        directory.extend_from_slice(&order.u16_bytes(entry.tag));
        directory.extend_from_slice(&order.u16_bytes(entry.kind));
        directory.extend_from_slice(&order.u32_bytes(entry.count));
        match entry.value {
            Value::Kept(value) => directory.extend_from_slice(&value),
            Value::Bytes(value) if value.len() <= 4 => {
                let mut held = [0; 4];
                held[..value.len()].copy_from_slice(&value);
                directory.extend_from_slice(&held);
            }
            Value::Bytes(value) => {
                pad(&mut file, &mut at)?;
                directory.extend_from_slice(&order.u32_bytes(at as u32));
                file.write_all(&value)?;
                at += value.len();
            }
        }
    }
    // No further page.
    directory.extend_from_slice(&[0; 4]);
    pad(&mut file, &mut at)?;
    file.write_all(&directory)?;
    let mut file = file.into_inner().map_err(|e| e.into_error())?;
    let at = u32::try_from(at).map_err(|_| Failure::Tool("the TIFF is over 4 GB".into()))?;
    std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(4))?;
    file.write_all(&order.u32_bytes(at))?;
    Ok(())
}
