//! `EXT_meshopt_compression` and `KHR_meshopt_compression`: a buffer view whose bytes are the
//! output of the meshoptimizer codecs (vertex data, triangle lists or index sequences, with an
//! optional filter) is decoded once into memory of its own and read from there.
//!
//! The decoders are C++ written for untrusted input. Every size they depend on is checked here
//! before anything is allocated or called: the compressed range lies inside its buffer, the decoded
//! size is `count * byteStride` and equals the view's `byteLength`, the stride fits the mode and the
//! filter, and the total stays under [`MAX_DECODED`]. The buffer that holds the uncompressed
//! fallback of such a file is never read (see `load_buffers`).

use std::collections::{HashMap, HashSet};

use ::gltf::json;
use rayon::prelude::*;
use serde::Deserialize;

use super::super::error::ModelError;
use super::accessor::{DecodedView, bad};

const EXTENSIONS: [&str; 2] = ["EXT_meshopt_compression", "KHR_meshopt_compression"];
/// Bytes all decoded views may take together.
const MAX_DECODED: usize = 1 << 30;

/// The extension object of a buffer view.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compressed {
    buffer: usize,
    #[serde(default)]
    byte_offset: usize,
    byte_length: usize,
    byte_stride: usize,
    count: usize,
    mode: String,
    #[serde(default)]
    filter: Option<String>,
}

#[derive(Clone, Copy)]
enum Mode {
    Attributes(Filter),
    Triangles,
    Indices,
}

#[derive(Clone, Copy)]
enum Filter {
    None,
    Octahedral,
    Quaternion,
    Exponential,
    Color,
}

/// Whether the file has a buffer that is the uncompressed fallback of compressed views (its data
/// may be absent).
pub(super) fn is_fallback(buffer: &json::Buffer) -> bool {
    buffer.extensions.as_ref().is_some_and(|e| {
        EXTENSIONS
            .iter()
            .any(|name| e.others.get(*name).and_then(|v| v.get("fallback")) == Some(&true.into()))
    })
}

fn parse(view: &json::buffer::View) -> Result<Option<Compressed>, ModelError> {
    let Some(ext) = view.extensions.as_ref() else {
        return Ok(None);
    };
    let Some(value) = EXTENSIONS.iter().find_map(|name| ext.others.get(*name)) else {
        return Ok(None);
    };
    serde_json::from_value(value.clone())
        .map(Some)
        .map_err(|e| bad(format!("a meshopt buffer view is invalid: {e}")))
}

/// Every view of `root` that an accessor or an image reads.
fn referenced(root: &json::Root) -> HashSet<usize> {
    let mut views: HashSet<usize> = root
        .images
        .iter()
        .filter_map(|i| i.buffer_view)
        .map(|v| v.value())
        .collect();
    for a in &root.accessors {
        views.extend(a.buffer_view.map(|v| v.value()));
        if let Some(s) = &a.sparse {
            views.insert(s.indices.buffer_view.value());
            views.insert(s.values.buffer_view.value());
        }
    }
    views
}

/// What one view decodes to, after the checks.
struct Task<'a> {
    index: usize,
    data: &'a [u8],
    count: usize,
    stride: usize,
    mode: Mode,
}

fn task<'a>(
    root: &json::Root,
    buffers: &'a [std::sync::Arc<std::borrow::Cow<'a, [u8]>>],
    index: usize,
) -> Result<Option<Task<'a>>, ModelError> {
    let view = &root.buffer_views[index];
    let Some(c) = parse(view)? else {
        return Ok(None);
    };
    let size = c
        .count
        .checked_mul(c.byte_stride)
        .filter(|&n| n > 0 && n <= MAX_DECODED)
        .ok_or_else(|| bad("a meshopt buffer view has no size or too large a one"))?;
    if usize::try_from(view.byte_length.0).ok() != Some(size) {
        return Err(bad(
            "a meshopt buffer view does not hold count x byteStride bytes",
        ));
    }
    let (stride, count) = (c.byte_stride, c.count);
    let filter = match c.filter.as_deref() {
        None | Some("NONE") => Filter::None,
        Some("OCTAHEDRAL") if stride == 4 || stride == 8 => Filter::Octahedral,
        Some("QUATERNION") if stride == 8 => Filter::Quaternion,
        Some("EXPONENTIAL") if stride % 4 == 0 => Filter::Exponential,
        Some("COLOR") if stride == 4 || stride == 8 => Filter::Color,
        Some(_) => return Err(bad("a meshopt filter does not fit the stride")),
    };
    let mode = match c.mode.as_str() {
        "ATTRIBUTES" if stride % 4 == 0 && stride <= 256 => Mode::Attributes(filter),
        "TRIANGLES" if count % 3 == 0 && matches!(stride, 2 | 4) => Mode::Triangles,
        "INDICES" if matches!(stride, 2 | 4) => Mode::Indices,
        _ => {
            return Err(bad(
                "a meshopt buffer view has an unknown mode or a stride that does not fit it",
            ));
        }
    };
    if !matches!(mode, Mode::Attributes(_)) && !matches!(filter, Filter::None) {
        return Err(bad("a meshopt filter is only for attributes"));
    }
    let buffer = buffers
        .get(c.buffer)
        .ok_or_else(|| bad("a meshopt buffer index is out of range"))?;
    let data = c
        .byte_offset
        .checked_add(c.byte_length)
        .and_then(|end| buffer.get(c.byte_offset..end))
        .ok_or_else(|| bad("a meshopt buffer view reaches past the end of its buffer"))?;
    Ok(Some(Task {
        index,
        data,
        count,
        stride,
        mode,
    }))
}

/// Decodes every compressed view that is read, in parallel.
pub(super) fn expand(
    root: &json::Root,
    buffers: &[std::sync::Arc<std::borrow::Cow<'_, [u8]>>],
) -> Result<HashMap<usize, DecodedView>, ModelError> {
    // Most files have no compressed view: no set to build, nothing to start.
    if root.buffer_views.iter().all(|v| v.extensions.is_none()) {
        return Ok(HashMap::new());
    }
    let mut tasks = Vec::new();
    let mut total = 0usize;
    for index in referenced(root) {
        let Some(view) = root.buffer_views.get(index) else {
            continue;
        };
        if view.extensions.is_none() {
            continue;
        }
        if let Some(t) = task(root, buffers, index)? {
            total = total.saturating_add(t.count * t.stride);
            if total > MAX_DECODED {
                return Err(bad("the meshopt buffer views decode to more than 1 GiB"));
            }
            tasks.push(t);
        }
    }
    if tasks.is_empty() {
        return Ok(HashMap::new());
    }
    tasks
        .par_iter()
        .map(|t| decode(t).map(|view| (t.index, view)))
        .collect()
}

fn decode(t: &Task) -> Result<DecodedView, ModelError> {
    let size = t.count * t.stride;
    let mut data = vec![0u8; size + 3];
    let offset = data.as_ptr().align_offset(4).min(3);
    let out = &mut data[offset..offset + size];
    codec::decode(out, t)?;
    Ok(DecodedView {
        data,
        offset,
        len: size,
        stride: Some(t.stride),
    })
}

/// The calls into meshoptimizer.
#[allow(unsafe_code)]
mod codec {
    use meshopt::ffi;

    use super::{Filter, Mode, Task, bad};
    use crate::model3d::error::ModelError;

    /// Decodes `t.data` into `out`, which is `count * stride` bytes long and starts on a 4-byte
    /// boundary (both checked by the caller).
    pub(super) fn decode(out: &mut [u8], t: &Task) -> Result<(), ModelError> {
        debug_assert_eq!(out.len(), t.count * t.stride);
        let (data, ptr) = (t.data, out.as_mut_ptr().cast());
        // SAFETY: `out` holds exactly `count * stride` writable bytes, `data` is a live slice, and
        // the strides and counts were checked against each mode before this call, which is all the
        // decoders ask for (they never write past `count * stride` and reject bad streams).
        let status = unsafe {
            match t.mode {
                Mode::Attributes(_) => ffi::meshopt_decodeVertexBuffer(
                    ptr,
                    t.count,
                    t.stride,
                    data.as_ptr(),
                    data.len(),
                ),
                Mode::Triangles => ffi::meshopt_decodeIndexBuffer(
                    ptr,
                    t.count,
                    t.stride,
                    data.as_ptr(),
                    data.len(),
                ),
                Mode::Indices => ffi::meshopt_decodeIndexSequence(
                    ptr,
                    t.count,
                    t.stride,
                    data.as_ptr(),
                    data.len(),
                ),
            }
        };
        if status != 0 {
            return Err(bad("meshopt data is damaged"));
        }
        if let Mode::Attributes(filter) = t.mode {
            // SAFETY: the same buffer, now filled; the stride was checked against the filter.
            unsafe {
                match filter {
                    Filter::None => {}
                    Filter::Octahedral => ffi::meshopt_decodeFilterOct(ptr, t.count, t.stride),
                    Filter::Quaternion => ffi::meshopt_decodeFilterQuat(ptr, t.count, t.stride),
                    Filter::Exponential => ffi::meshopt_decodeFilterExp(ptr, t.count, t.stride),
                    Filter::Color => ffi::meshopt_decodeFilterColor(ptr, t.count, t.stride),
                }
            }
        }
        Ok(())
    }
}
