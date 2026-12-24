//! Reading and checking a user's `.cube` colour table (Adobe/Iridas format), 1D or 3D.
//!
//! Everything in the file is checked before mpv sees it: size limits, a size line before the data, the
//! right number of finite values, a sensible domain. Anything wrong is a [`CubeError`] with a readable
//! reason and the line number, and the player carries on without the table.

use std::fmt;
use std::io::Read;
use std::path::Path;

/// The largest file read, in bytes. A 65-point 3D table is about 6 MB of text.
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// 3D tables: points per side.
pub const MIN_SIZE_3D: usize = 2;
pub const MAX_SIZE_3D: usize = 65;
/// 1D tables: points.
pub const MIN_SIZE_1D: usize = 2;
pub const MAX_SIZE_1D: usize = 16384;
/// The range of inputs the table covers: narrower or wider than this cannot be normalised reliably.
pub const MIN_DOMAIN_SPAN: f64 = 1e-6;
pub const MAX_DOMAIN_SPAN: f64 = 1e6;

/// Why a file cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CubeError(pub String);

/// The text of a [`CubeError`] for a file that is not there: empty, so that the apps show their own
/// translated words for it instead of the system's error.
pub const MISSING: &str = "";

impl fmt::Display for CubeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CubeError {}

fn open_error(e: std::io::Error) -> CubeError {
    if e.kind() == std::io::ErrorKind::NotFound {
        CubeError(MISSING.to_owned())
    } else {
        CubeError(format!("cannot open the file: {e}"))
    }
}

fn fail<T>(message: impl Into<String>) -> Result<T, CubeError> {
    Err(CubeError(message.into()))
}

/// What the table holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    /// One curve per channel, `size` points.
    One,
    /// A cube of `size` points per side, red varying fastest.
    Three,
}

/// A checked colour table.
#[derive(Debug, Clone, PartialEq)]
pub struct Cube {
    pub dimension: Dimension,
    /// Points (1D) or points per side (3D).
    pub size: usize,
    /// `size` entries (1D) or `size`³ entries (3D, red fastest), in file order.
    pub data: Vec<[f32; 3]>,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
}

/// Reads and checks the file at `path`.
///
/// Only a regular file is opened for reading: a named pipe or a device would block the open or never
/// end. The path is checked first (that cannot block), the file is opened without waiting, and the
/// opened handle is checked again.
pub fn read_file(path: &Path) -> Result<Cube, CubeError> {
    let before = std::fs::metadata(path).map_err(open_error)?;
    if !before.is_file() {
        return fail("not a file");
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = options.open(path).map_err(open_error)?;
    let meta = file
        .metadata()
        .map_err(|e| CubeError(format!("cannot read the file: {e}")))?;
    if !meta.is_file() {
        return fail("not a file");
    }
    if meta.len() > MAX_FILE_BYTES {
        return fail(format!(
            "the file is larger than {} MB",
            MAX_FILE_BYTES >> 20
        ));
    }
    // The length can change after the check: the read is bounded too.
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| CubeError(format!("cannot read the file: {e}")))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return fail(format!(
            "the file is larger than {} MB",
            MAX_FILE_BYTES >> 20
        ));
    }
    parse(&bytes)
}

/// Checks the contents of a `.cube` file.
pub fn parse(bytes: &[u8]) -> Result<Cube, CubeError> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return fail(format!(
            "the file is larger than {} MB",
            MAX_FILE_BYTES >> 20
        ));
    }
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
        .map_err(|_| CubeError("the file is not text".into()))?;
    let mut size: Option<(Dimension, usize)> = None;
    let mut domain_min = [0.0f32; 3];
    let mut domain_max = [1.0f32; 3];
    let mut data: Vec<[f32; 3]> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        if first.as_bytes()[0].is_ascii_alphabetic() {
            // At most one more word than any keyword takes: a line of millions of words costs nothing.
            let rest: Vec<&str> = words.take(4).collect();
            match first {
                "TITLE" => {}
                "LUT_1D_SIZE" | "LUT_3D_SIZE" => {
                    let dimension = if first == "LUT_1D_SIZE" {
                        Dimension::One
                    } else {
                        Dimension::Three
                    };
                    if size.is_some() {
                        return fail(format!("line {line_no}: more than one table size"));
                    }
                    if !data.is_empty() {
                        return fail(format!("line {line_no}: the size comes after the data"));
                    }
                    let n = match rest.as_slice() {
                        [n] => n.parse::<usize>().ok(),
                        _ => None,
                    };
                    let Some(n) = n else {
                        return fail(format!("line {line_no}: {first} needs one whole number"));
                    };
                    let (lo, hi) = match dimension {
                        Dimension::One => (MIN_SIZE_1D, MAX_SIZE_1D),
                        Dimension::Three => (MIN_SIZE_3D, MAX_SIZE_3D),
                    };
                    if !(lo..=hi).contains(&n) {
                        return fail(format!(
                            "line {line_no}: the table size {n} is outside {lo} to {hi}"
                        ));
                    }
                    size = Some((dimension, n));
                }
                "DOMAIN_MIN" | "DOMAIN_MAX" => {
                    let Some(v) = three_numbers(&rest) else {
                        return fail(format!("line {line_no}: {first} needs three numbers"));
                    };
                    if first == "DOMAIN_MIN" {
                        domain_min = v;
                    } else {
                        domain_max = v;
                    }
                }
                // Resolve writes the domain of a table as one range for the three channels.
                "LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE" => {
                    let range = match rest.as_slice() {
                        [a, b] => a.parse::<f32>().ok().zip(b.parse::<f32>().ok()),
                        _ => None,
                    };
                    let Some((lo, hi)) = range.filter(|(a, b)| a.is_finite() && b.is_finite())
                    else {
                        return fail(format!("line {line_no}: {first} needs two numbers"));
                    };
                    domain_min = [lo; 3];
                    domain_max = [hi; 3];
                }
                _ => return fail(format!("line {line_no}: unknown keyword {first}")),
            }
            continue;
        }
        let Some((dimension, n)) = size else {
            return fail(format!("line {line_no}: data before the table size"));
        };
        let expected = match dimension {
            Dimension::One => n,
            Dimension::Three => n * n * n,
        };
        if data.len() >= expected {
            return fail(format!("line {line_no}: more data than the size says"));
        }
        let all: Vec<&str> = line.split_whitespace().take(4).collect();
        let Some(v) = three_numbers(&all) else {
            return fail(format!("line {line_no}: expected three finite numbers"));
        };
        data.push(v);
    }
    let Some((dimension, n)) = size else {
        return fail("no LUT_1D_SIZE or LUT_3D_SIZE line");
    };
    let expected = match dimension {
        Dimension::One => n,
        Dimension::Three => n * n * n,
    };
    if data.len() != expected {
        return fail(format!(
            "the table has {} entries, its size says {expected}",
            data.len()
        ));
    }
    for c in 0..3 {
        if domain_min[c] >= domain_max[c] {
            return fail("DOMAIN_MIN must be below DOMAIN_MAX");
        }
        // The shader divides by the span in single precision: it must survive that.
        let span = f64::from(domain_max[c]) - f64::from(domain_min[c]);
        if !(MIN_DOMAIN_SPAN..=MAX_DOMAIN_SPAN).contains(&span) {
            return fail("the domain of the table is too narrow or too wide");
        }
    }
    Ok(Cube {
        dimension,
        size: n,
        data,
        domain_min,
        domain_max,
    })
}

fn three_numbers(words: &[&str]) -> Option<[f32; 3]> {
    let [a, b, c] = words else {
        return None;
    };
    let mut out = [0.0f32; 3];
    for (slot, word) in out.iter_mut().zip([a, b, c]) {
        *slot = word.parse::<f32>().ok().filter(|v| v.is_finite())?;
    }
    Some(out)
}
