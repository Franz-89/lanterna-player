//! The PNG pictures of the decoder: gray, not compressed and not filtered. A parser of its own
//! copies them once and checks no sums, as they come from a pipe.

use std::io::{self, BufRead, Read};

const SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

fn wrong(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

fn bytes<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn skip(input: &mut impl Read, length: u64) -> io::Result<()> {
    match io::copy(&mut input.take(length), &mut io::sink())? == length {
        true => Ok(()),
        false => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

/// The length and the name of the chunk that starts here.
fn chunk(input: &mut impl Read) -> io::Result<(u32, [u8; 4])> {
    let length = u32::from_be_bytes(bytes(input)?);
    Ok((length, bytes(input)?))
}

/// The data of the `IDAT` chunks that follow each other, as one stream.
struct Data<'a, R> {
    input: &'a mut R,
    /// Of the chunk being read.
    left: u32,
    /// The chunk that follows the last one of them has been started.
    after: Option<(u32, [u8; 4])>,
}

impl<R: Read> Read for Data<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            if self.after.is_some() {
                return Ok(0);
            }
            // The sum of the chunk before.
            skip(self.input, 4)?;
            match chunk(self.input)? {
                (length, name) if name == *b"IDAT" => self.left = length,
                other => self.after = Some(other),
            }
        }
        let most = into.len().min(self.left as usize);
        let read = self.input.read(&mut into[..most])?;
        if read == 0 && most > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= read as u32;
        Ok(read)
    }
}

/// The bytes that the stored blocks of a deflate stream hold.
struct Stored<R> {
    input: R,
    left: u16,
    last: bool,
}

impl<R: Read> Read for Stored<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            if self.last {
                return Ok(0);
            }
            let [head, low, high, not_low, not_high] = bytes(&mut self.input)?;
            // A stored block starts and ends on a byte.
            self.left = u16::from_le_bytes([low, high]);
            if head & 0b110 != 0 || self.left != !u16::from_le_bytes([not_low, not_high]) {
                return Err(wrong("the picture is compressed"));
            }
            self.last = head & 1 != 0;
        }
        let most = into.len().min(self.left.into());
        let read = self.input.read(&mut into[..most])?;
        if read == 0 && most > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= read as u16;
        Ok(read)
    }
}

/// Reads the next picture, which is gray, of `size` and of `depth` bits, and gives each of its rows
/// to `into`; `row` is as long as one. `false` when the input has ended before it.
pub(super) fn read(
    input: &mut impl BufRead,
    size: (u32, u32),
    depth: u8,
    row: &mut [u8],
    mut into: impl FnMut(usize, &[u8]),
) -> io::Result<bool> {
    if input.fill_buf()?.is_empty() {
        return Ok(false);
    }
    if bytes(input)? != SIGNATURE {
        return Err(wrong("not a PNG"));
    }
    let (length, name) = chunk(input)?;
    if name != *b"IHDR" || length != 13 {
        return Err(wrong("no header"));
    }
    let header: [u8; 13] = bytes(input)?;
    let side = |at: usize| u32::from_be_bytes([0, 1, 2, 3].map(|i| header[at + i]));
    // Gray, deflated, filtered by rows, not interlaced.
    if (side(0), side(4)) != size || header[8..] != [depth, 0, 0, 0, 0] {
        return Err(wrong("not the picture asked for"));
    }
    skip(input, 4)?;
    let first = loop {
        let (length, name) = chunk(input)?;
        if name == *b"IDAT" {
            break length;
        }
        skip(input, u64::from(length) + 4)?;
    };
    let mut data = Data {
        input,
        left: first,
        after: None,
    };
    // The two bytes of zlib.
    bytes::<2>(&mut data)?;
    let mut stored = Stored {
        input: data,
        left: 0,
        last: false,
    };
    for y in 0..size.1 as usize {
        if bytes(&mut stored)? != [0] {
            return Err(wrong("the picture is filtered"));
        }
        stored.read_exact(row)?;
        into(y, row);
    }
    let mut data = stored.input;
    io::copy(&mut data, &mut io::sink())?;
    let (length, name) = data.after.ok_or_else(|| wrong("no end"))?;
    let mut length = u64::from(length);
    let mut name = name;
    loop {
        skip(data.input, length + 4)?;
        if name == *b"IEND" {
            return Ok(true);
        }
        let next = chunk(data.input)?;
        (length, name) = (u64::from(next.0), next.1);
    }
}
