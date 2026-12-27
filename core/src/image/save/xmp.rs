//! The XMP packet of the saved picture: the packet of the original with what is no longer true
//! changed, so that titles, keywords, ratings and captions survive.
//!
//! - The orientation says 1 and the pixel sizes say the new size, in the attribute form and in the
//!   element form.
//! - Face and image regions and the panorama description (`GPano:`) say where things are in the old
//!   pixels: they are taken out when the new picture is not the old one with the same geometry.
//! - Camera Raw develop settings (`crs:`) are taken out: the pixels already carry them, and a second
//!   program would apply them again. So is the embedded thumbnail (`xmp:Thumbnails`).
//! - A picture that is only made smaller keeps the places: what is in pixels (the panorama, the size
//!   the regions were marked on, the subject) is brought to the new size. A region given in pixels is taken out.
//! - A packet that speaks of a gain map, a motion clip, a container directory or an extended part
//!   is not kept at all, nor one that uses a namespace under another prefix than the usual one
//!   (an edit by name would miss it), nor one that is not well formed.
//!
//! The packet comes from a file nobody vouches for. It is read by a small parser that accepts
//! only plain XML (no doctype, no CDATA, no entities of its own), and the result is read back by
//! the same parser: what is written is well formed or nothing is written.

/// What puts a packet out of the picture: it describes parts the new file does not have. Lower case.
const FALSE_IN_A_NEW_FILE: [&str; 11] = [
    "hdrgm",
    "gcamera",
    "gcontainer",
    "container:",
    "item:",
    "hasextendedxmp",
    "hdrgainmap",
    "motionphoto",
    "microvideo",
    "camera:",
    "xmpnote",
];
/// Namespaces whose usual prefix the edits rely on.
const NAMESPACES: [(&str, &str); 8] = [
    ("xmp", "http://ns.adobe.com/xap/1.0/"),
    ("tiff", "http://ns.adobe.com/tiff/1.0/"),
    ("exif", "http://ns.adobe.com/exif/1.0/"),
    ("crs", "http://ns.adobe.com/camera-raw-settings/1.0/"),
    (
        "mwg-rs",
        "http://www.metadataworkinggroup.com/schemas/regions/",
    ),
    ("MP", "http://ns.microsoft.com/photo/1.2/"),
    ("Iptc4xmpExt", "http://iptc.org/std/Iptc4xmpExt/2008-02-29/"),
    ("GPano", "http://ns.google.com/photos/1.0/panorama/"),
];
const MAX_PACKET: usize = 1 << 20;
const MAX_TOKENS: usize = 100_000;
const MAX_DEPTH: usize = 64;
/// Longest run of white space kept: the padding of a packet is not worth its bytes.
const MAX_BLANK: usize = 64;
/// Most attributes one tag may carry: a tag with more is not a description, and the check for a
/// repeated name would cost more than the packet is worth.
const MAX_ATTRIBUTES: usize = 256;

/// The packet cannot be carried over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unsafe;

type Result<T> = std::result::Result<T, Unsafe>;

struct Attr<'a> {
    name: &'a str,
    value: &'a str,
    quote: char,
}

enum Kind<'a> {
    Text,
    Other,
    Start {
        name: &'a str,
        attrs: Vec<Attr<'a>>,
        empty: bool,
    },
    End(&'a str),
}

struct Token<'a> {
    raw: &'a str,
    kind: Kind<'a>,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '.')
}

/// `text` has no bare `&`, only the five entities and character references.
fn entities_are_plain(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        rest = &rest[at + 1..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            return false;
        };
        let name = &rest[..end];
        let valid = matches!(name, "amp" | "lt" | "gt" | "quot" | "apos")
            || name
                .strip_prefix("#x")
                .is_some_and(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit()))
            || name
                .strip_prefix('#')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
        if !valid {
            return false;
        }
        rest = &rest[end + 1..];
    }
    true
}

/// The tag that starts at the `<` that begins `s`: its token, and how many bytes it takes.
fn tag(s: &str) -> Result<(Token<'_>, usize)> {
    // `>` may hide in an attribute value: find the one that is outside the quotes.
    let mut quote = None;
    let mut close = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => {
                close = Some(i);
                break;
            }
            _ => {}
        }
    }
    let close = close.ok_or(Unsafe)?;
    let raw = &s[..=close];
    let inner = &raw[1..close];
    if let Some(name) = inner.strip_prefix('/') {
        let name = name.trim_end_matches([' ', '\t', '\r', '\n']);
        let valid =
            name.chars().next().is_some_and(is_name_start) && name.chars().all(is_name_char);
        return if valid {
            Ok((
                Token {
                    raw,
                    kind: Kind::End(name),
                },
                raw.len(),
            ))
        } else {
            Err(Unsafe)
        };
    }
    let (inner, empty) = match inner.strip_suffix('/') {
        Some(i) => (i, true),
        None => (inner, false),
    };
    let name_end = inner
        .find(|c: char| !is_name_char(c))
        .unwrap_or(inner.len());
    let name = &inner[..name_end];
    if !name.chars().next().is_some_and(is_name_start) {
        return Err(Unsafe);
    }
    let mut attrs: Vec<Attr> = Vec::new();
    let mut rest = &inner[name_end..];
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        // Attributes are told apart by white space.
        if trimmed.len() == rest.len() {
            return Err(Unsafe);
        }
        let n_end = trimmed
            .find(|c: char| !is_name_char(c))
            .unwrap_or(trimmed.len());
        let n = &trimmed[..n_end];
        if attrs.len() >= MAX_ATTRIBUTES
            || !n.chars().next().is_some_and(is_name_start)
            || attrs.iter().any(|a| a.name == n)
        {
            return Err(Unsafe);
        }
        let after = trimmed[n_end..].trim_start_matches([' ', '\t', '\r', '\n']);
        let after = after.strip_prefix('=').ok_or(Unsafe)?;
        let after = after.trim_start_matches([' ', '\t', '\r', '\n']);
        let q = after
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
            .ok_or(Unsafe)?;
        let body = &after[1..];
        let stop = body.find(q).ok_or(Unsafe)?;
        let value = &body[..stop];
        if value.contains('<') || !entities_are_plain(value) {
            return Err(Unsafe);
        }
        attrs.push(Attr {
            name: n,
            value,
            quote: q,
        });
        rest = &body[stop + 1..];
    }
    Ok((
        Token {
            raw,
            kind: Kind::Start { name, attrs, empty },
        },
        raw.len(),
    ))
}

/// The tokens of `text`, which must be one well formed element in plain XML with comments and
/// processing instructions around it.
fn parse(text: &str) -> Result<Vec<Token<'_>>> {
    if text.len() > MAX_PACKET
        || text.chars().any(|c| {
            (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || c == '\u{FFFE}' || c == '\u{FFFF}'
        })
    {
        return Err(Unsafe);
    }
    let mut out = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    let mut roots = 0;
    let mut pos = 0;
    while pos < text.len() {
        if out.len() >= MAX_TOKENS {
            return Err(Unsafe);
        }
        let rest = &text[pos..];
        let token = if let Some(body) = rest.strip_prefix("<!--") {
            let end = body.find("-->").ok_or(Unsafe)? + 7;
            Token {
                raw: &rest[..end],
                kind: Kind::Other,
            }
        } else if rest.starts_with("<?") {
            let end = rest.find("?>").ok_or(Unsafe)? + 2;
            Token {
                raw: &rest[..end],
                kind: Kind::Other,
            }
        } else if rest.starts_with("<!") {
            return Err(Unsafe);
        } else if rest.starts_with('<') {
            tag(rest)?.0
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let raw = &rest[..end];
            let blank = raw.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
            if (open.is_empty() && !blank) || raw.contains("]]>") || !entities_are_plain(raw) {
                return Err(Unsafe);
            }
            Token {
                raw,
                kind: Kind::Text,
            }
        };
        match &token.kind {
            Kind::Start { name, empty, .. } => {
                if open.is_empty() {
                    roots += 1;
                }
                if !empty {
                    open.push(name);
                    if open.len() > MAX_DEPTH {
                        return Err(Unsafe);
                    }
                }
            }
            Kind::End(name) => open.pop().filter(|o| o == name).map(|_| ()).ok_or(Unsafe)?,
            _ => {}
        }
        pos += token.raw.len();
        out.push(token);
    }
    if !open.is_empty() || roots != 1 {
        return Err(Unsafe);
    }
    Ok(out)
}

/// The prefixes the edits rely on are bound to their namespaces, and to nothing else.
fn namespaces_are_usual(tokens: &[Token]) -> bool {
    tokens.iter().all(|t| match &t.kind {
        Kind::Start { attrs, .. } => attrs.iter().all(|a| {
            NAMESPACES.iter().all(|(prefix, uri)| {
                // A namespace is bound to its usual prefix, and the prefix to nothing else.
                (a.value == *uri) == (a.name.strip_prefix("xmlns:") == Some(prefix))
            })
        }),
        _ => true,
    })
}

/// What `name` is to become in the new picture, when it is a field that describes the old one.
fn new_value(name: &str, size: (u32, u32)) -> Option<String> {
    match name {
        "tiff:Orientation" => Some("1".into()),
        "tiff:ImageWidth" | "exif:PixelXDimension" => Some(size.0.to_string()),
        "tiff:ImageLength" | "exif:PixelYDimension" => Some(size.1.to_string()),
        _ => None,
    }
}

/// Whether `name` describes places in the old pixels: regions of faces and of the image, and the
/// panorama the picture is a part of.
fn is_tied_to_pixels(name: &str) -> bool {
    name.starts_with("mwg-rs:")
        || name == "MP:RegionInfo"
        || name == "Iptc4xmpExt:ImageRegion"
        || name.starts_with("GPano:")
}

/// What an edit takes out of a packet.
#[derive(Clone, Copy)]
struct Edit {
    size: (u32, u32),
    /// The new picture has the geometry of the old one, so places in it are still true.
    same_geometry: bool,
}

impl Edit {
    /// Whether the element or attribute `name` is left out: develop settings, the thumbnail and,
    /// unless the geometry stays, what is tied to the old pixels.
    fn leaves_out(self, name: &str) -> bool {
        name.starts_with("crs:")
            || name == "xmp:Thumbnails"
            || (!self.same_geometry && is_tied_to_pixels(name))
    }
}

/// The index just after the end tag of the element that starts at `tokens[i]`.
fn after_element(tokens: &[Token], i: usize) -> Result<usize> {
    let Kind::Start { empty, .. } = tokens[i].kind else {
        return Err(Unsafe);
    };
    if empty {
        return Ok(i + 1);
    }
    let mut depth = 0usize;
    for (j, t) in tokens.iter().enumerate().skip(i) {
        match t.kind {
            Kind::Start { empty: false, .. } => depth += 1,
            Kind::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(j + 1);
                }
            }
            _ => {}
        }
    }
    Err(Unsafe)
}

/// `tag` rebuilt with the attributes that are left out gone and the sizes and orientation new.
fn rebuilt(name: &str, attrs: &[Attr], empty: bool, edit: Edit) -> String {
    let mut out = format!("<{name}");
    for a in attrs.iter().filter(|a| !edit.leaves_out(a.name)) {
        let value = new_value(a.name, edit.size);
        out.push_str(&format!(
            " {}={q}{}{q}",
            a.name,
            value.as_deref().unwrap_or(a.value),
            q = a.quote
        ));
    }
    out.push_str(if empty { "/>" } else { ">" });
    out
}

/// The packet for a picture of `size` whose geometry is not the old one's, or [`Unsafe`] when it
/// cannot be carried over.
pub(super) fn for_new_picture(packet: &str, size: (u32, u32)) -> Result<String> {
    rewrite(
        packet,
        Edit {
            size,
            same_geometry: false,
        },
    )
}

/// The packet for a picture of `size` that has the geometry of the old one.
pub(super) fn for_same_geometry(packet: &str, size: (u32, u32)) -> Result<String> {
    rewrite(
        packet,
        Edit {
            size,
            same_geometry: true,
        },
    )
}

/// Whether `packet` has regions or a panorama description, which [`for_new_picture`] takes out.
pub(super) fn has_places(packet: &str) -> bool {
    parse(packet).is_ok_and(|tokens| {
        tokens.iter().any(|t| match &t.kind {
            Kind::Start { name, attrs, .. } => {
                is_tied_to_pixels(name) || attrs.iter().any(|a| is_tied_to_pixels(a.name))
            }
            _ => false,
        })
    })
}

/// The packet that [`for_same_geometry`] made, for the same picture brought from `from` to `to`,
/// and whether regions that cannot be brought there were taken out.
pub(super) fn scaled(packet: &str, from: (u32, u32), to: (u32, u32)) -> Result<(String, bool)> {
    let tokens = parse(packet)?;
    // Regions are told as parts of the picture, but for the ones that say they are in pixels.
    let in_pixels = |wanted: &str| {
        tokens.iter().enumerate().any(|(i, t)| match &t.kind {
            Kind::Start { name, attrs, .. } => {
                attrs.iter().any(|a| a.name == wanted && a.value == "pixel")
                    || *name == wanted && tokens.get(i + 1).is_some_and(|t| t.raw.trim() == "pixel")
            }
            _ => false,
        })
    };
    let mut gone = Vec::new();
    if in_pixels("stArea:unit") {
        gone.push("mwg-rs:Regions");
    }
    if in_pixels("Iptc4xmpExt:rbUnit") {
        gone.push("Iptc4xmpExt:ImageRegion");
    }
    let mut out = String::with_capacity(packet.len());
    let mut left_out = false;
    // Where the size the regions were marked on ends.
    let mut dimensions_end = 0;
    // Where the list that places the subject ends, and how many of its numbers have passed.
    let (mut subject_end, mut numbers) = (0, 0);
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let Kind::Start { name, attrs, empty } = &token.kind else {
            out.push_str(token.raw);
            i += 1;
            continue;
        };
        if gone.contains(name) {
            left_out = true;
            i = after_element(&tokens, i)?;
            continue;
        }
        if *name == "mwg-rs:AppliedToDimensions" {
            dimensions_end = after_element(&tokens, i)?;
        }
        if is_subject(name) {
            (subject_end, numbers) = (after_element(&tokens, i)?, 0);
        }
        let marked = i < dimensions_end;
        let value = |name: &str, old: &str| scaled_value(name, old, marked, from, to);
        if attrs.iter().any(|a| value(a.name, a.value).is_some()) {
            out.push('<');
            out.push_str(name);
            for a in attrs {
                let new = value(a.name, a.value);
                out.push_str(&format!(
                    " {}={q}{}{q}",
                    a.name,
                    new.as_deref().unwrap_or(a.value),
                    q = a.quote
                ));
            }
            out.push_str(if *empty { "/>" } else { ">" });
        } else {
            out.push_str(token.raw);
        }
        // The element form: one text between the tags.
        if !empty
            && let Some(text) = tokens.get(i + 1)
            && matches!(text.kind, Kind::Text)
        {
            let new = if i < subject_end && *name == "rdf:li" {
                numbers += 1;
                scaled_point(text.raw, numbers - 1, from, to)
            } else {
                value(name, text.raw)
            };
            if let Some(new) = new {
                out.push_str(&new);
                i += 1;
            }
        }
        i += 1;
    }
    parse(&out)?;
    Ok((out, left_out))
}

/// The number `old` of the field `name` in the smaller picture, `None` when the field is not one
/// that counts pixels. `marked` is set inside the size the regions were marked on.
fn scaled_value(
    name: &str,
    old: &str,
    marked: bool,
    from: (u32, u32),
    to: (u32, u32),
) -> Option<String> {
    // The numbers of the subject written as one text.
    if is_subject(name) {
        return scaled_point(old, 0, from, to);
    }
    let across = match name.split_once(':')? {
        ("GPano", field) => match field {
            "CroppedAreaImageWidthPixels"
            | "FullPanoWidthPixels"
            | "CroppedAreaLeftPixels"
            | "LargestValidInteriorRectLeft"
            | "LargestValidInteriorRectWidth" => true,
            "CroppedAreaImageHeightPixels"
            | "FullPanoHeightPixels"
            | "CroppedAreaTopPixels"
            | "LargestValidInteriorRectTop"
            | "LargestValidInteriorRectHeight" => false,
            _ => return None,
        },
        ("xmlns", _) => return None,
        (_, "w") if marked => true,
        (_, "h") if marked => false,
        _ => return None,
    };
    let (old_side, new_side) = if across {
        (from.0, to.0)
    } else {
        (from.1, to.1)
    };
    scaled_number(old, old_side, new_side)
}

fn scaled_number(old: &str, from: u32, to: u32) -> Option<String> {
    let number: f64 = old.trim().parse().ok().filter(|n: &f64| n.is_finite())?;
    let scaled = (number * f64::from(to) / f64::from(from)).round();
    Some(format!("{}", scaled as i64))
}

/// Whether `name` places the subject, in pixels.
fn is_subject(name: &str) -> bool {
    matches!(name, "exif:SubjectArea" | "exif:SubjectLocation")
}

/// The numbers of a place, apart by commas or spaces, the first one being number `first` of it:
/// those across and those down take turns. `None` when there is none.
fn scaled_point(text: &str, first: usize, from: (u32, u32), to: (u32, u32)) -> Option<String> {
    let mut out = String::new();
    let mut at = first;
    for piece in text.split_inclusive([',', ' ']) {
        let number = piece.trim_end_matches([',', ' ']);
        let (old, new) = if at.is_multiple_of(2) {
            (from.0, to.0)
        } else {
            (from.1, to.1)
        };
        match scaled_number(number, old, new) {
            Some(scaled) => {
                out.push_str(&scaled);
                out.push_str(&piece[number.len()..]);
                at += 1;
            }
            None => out.push_str(piece),
        }
    }
    (at > first).then_some(out)
}

/// The packet without the place of the subject: for a picture that was turned, where the old
/// numbers say nothing and the EXIF block has lost them too.
pub(super) fn without_subject(packet: &str) -> Result<String> {
    let tokens = parse(packet)?;
    let mut out = String::with_capacity(packet.len());
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i].kind {
            Kind::Start { name, .. } if is_subject(name) => {
                i = after_element(&tokens, i)?;
                continue;
            }
            Kind::Start { name, attrs, empty } if attrs.iter().any(|a| is_subject(a.name)) => {
                out.push('<');
                out.push_str(name);
                for a in attrs.iter().filter(|a| !is_subject(a.name)) {
                    out.push_str(&format!(" {}={q}{}{q}", a.name, a.value, q = a.quote));
                }
                out.push_str(if *empty { "/>" } else { ">" });
            }
            _ => out.push_str(tokens[i].raw),
        }
        i += 1;
    }
    parse(&out)?;
    Ok(out)
}

fn rewrite(packet: &str, edit: Edit) -> Result<String> {
    let size = edit.size;
    let lower = packet.to_ascii_lowercase();
    if FALSE_IN_A_NEW_FILE.iter().any(|word| lower.contains(word)) {
        return Err(Unsafe);
    }
    let tokens = parse(packet)?;
    if !namespaces_are_usual(&tokens) {
        return Err(Unsafe);
    }
    let mut out = String::with_capacity(packet.len());
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        match &token.kind {
            Kind::Start { name, .. } if edit.leaves_out(name) => {
                i = after_element(&tokens, i)?;
                continue;
            }
            Kind::Start { name, attrs, empty } => {
                if let Some(value) = new_value(name, size) {
                    // The element form: one text between the tags.
                    let (Kind::Text, Some(Kind::End(end))) = (
                        &tokens.get(i + 1).ok_or(Unsafe)?.kind,
                        tokens.get(i + 2).map(|t| &t.kind),
                    ) else {
                        return Err(Unsafe);
                    };
                    if *empty || end != name {
                        return Err(Unsafe);
                    }
                    out.push_str(&rebuilt(name, attrs, false, edit));
                    out.push_str(&value);
                    out.push_str(tokens[i + 2].raw);
                    i += 3;
                    continue;
                }
                let changed = attrs
                    .iter()
                    .any(|a| edit.leaves_out(a.name) || new_value(a.name, size).is_some());
                if changed {
                    out.push_str(&rebuilt(name, attrs, *empty, edit));
                } else {
                    out.push_str(token.raw);
                }
            }
            Kind::Text if token.raw.len() > MAX_BLANK && token.raw.trim().is_empty() => {
                out.push('\n');
            }
            _ => out.push_str(token.raw),
        }
        i += 1;
    }
    // What is written is read back: a packet that does not parse is not written.
    parse(&out)?;
    Ok(out)
}
