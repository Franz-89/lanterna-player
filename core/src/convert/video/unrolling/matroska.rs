//! A live Matroska stream of uncompressed 4:2:0 frames of a sphere.

use std::io::{self, Write};

/// An element: its id and its data.
fn element(id: u32, data: &[u8]) -> Vec<u8> {
    let mut element = start(id, data.len());
    element.extend_from_slice(data);
    element
}

/// The id of an element and the size of its data, in eight bytes.
fn start(id: u32, size: usize) -> Vec<u8> {
    let id = id.to_be_bytes();
    let mut start: Vec<u8> = id.into_iter().skip_while(|&byte| byte == 0).collect();
    start.extend((size as u64 | 1 << 56).to_be_bytes());
    start
}

fn number(id: u32, value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

/// Everything before the first frame. Times are in microseconds, and `picture` is the nanoseconds
/// of one frame.
pub(super) fn header((width, height): (u32, u32), ten_bit: bool, picture: u64) -> Vec<u8> {
    let zero = 0f64.to_be_bytes();
    let ebml = [
        number(0x4286, 1),
        number(0x42F7, 1),
        number(0x42F2, 4),
        number(0x42F3, 8),
        element(0x4282, b"matroska"),
        number(0x4287, 4),
        number(0x4285, 2),
    ]
    .concat();
    let info = [
        number(0x2A_D7B1, 1000),
        element(0x4D80, b"lanterna"),
        element(0x5741, b"lanterna"),
    ]
    .concat();
    // An equirectangular projection of the whole sphere, looking ahead.
    let projection = [
        number(0x7671, 1),
        element(0x7672, &[0; 20]),
        element(0x7673, &zero),
        element(0x7674, &zero),
        element(0x7675, &zero),
    ]
    .concat();
    let layout: &[u8] = if ten_bit { b"Y3\x0b\x0a" } else { b"I420" };
    let video = [
        number(0xB0, width.into()),
        number(0xBA, height.into()),
        element(0x2E_B524, layout),
        element(0x7670, &projection),
    ]
    .concat();
    let track = [
        number(0xD7, 1),
        number(0x73C5, 1),
        number(0x83, 1),
        number(0x9C, 0),
        element(0x86, b"V_UNCOMPRESSED"),
        number(0x23_E383, picture),
        element(0xE0, &video),
    ]
    .concat();
    let mut header = element(0x1A45_DFA3, &ebml);
    // A segment of a size that is not known.
    header.extend([0x18, 0x53, 0x80, 0x67, 0x01]);
    header.extend([0xFF; 7]);
    header.extend(element(0x1549_A966, &info));
    header.extend(element(0x1654_AE6B, &element(0xAE, &track)));
    header
}

/// A cluster of one frame, shown `time` microseconds after the start.
pub(super) fn frame(out: &mut impl Write, time: u64, picture: &[u8]) -> io::Result<()> {
    let time = number(0xE7, time);
    // Of the track 1, at the time of the cluster, a key frame.
    let block = [0x81, 0, 0, 0x80];
    let simple = start(0xA3, block.len() + picture.len());
    let length = time.len() + simple.len() + block.len() + picture.len();
    out.write_all(&start(0x1F43_B675, length))?;
    out.write_all(&time)?;
    out.write_all(&simple)?;
    out.write_all(&block)?;
    out.write_all(picture)
}
