//! Build-script helper for the Material Symbols Rounded SVG icons (`shared/icons/material/*.svg`):
//! parsing, normalization into absolute M/L/C/Q/Z commands in a 24x24 box, bounds validation, and
//! generation of the static `Icon` / `PathOp` Rust table. Included by `windows/kit/build.rs` (and
//! unit-tested via `windows/kit/src/draw/icons.rs`) with `#[path]`.

use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum RawOp {
    M(f64, f64),
    L(f64, f64),
    Q(f64, f64, f64, f64),
    C(f64, f64, f64, f64, f64, f64),
    Z,
}

impl RawOp {
    fn visit_coords(&self, mut f: impl FnMut(f64) -> Result<(), String>) -> Result<(), String> {
        match *self {
            RawOp::M(x, y) | RawOp::L(x, y) => {
                f(x)?;
                f(y)?;
            }
            RawOp::Q(x1, y1, x2, y2) => {
                f(x1)?;
                f(y1)?;
                f(x2)?;
                f(y2)?;
            }
            RawOp::C(x1, y1, x2, y2, x3, y3) => {
                f(x1)?;
                f(y1)?;
                f(x2)?;
                f(y2)?;
                f(x3)?;
                f(y3)?;
            }
            RawOp::Z => {}
        }
        Ok(())
    }
}

/// Reads all `.svg` icons in `icons_dir`, tells Cargo to watch the folder and each SVG, validates
/// every path inside the 24x24 box, and returns the generated Rust source.
pub fn generate(icons_dir: &Path) -> String {
    println!("cargo:rerun-if-changed={}", icons_dir.display());
    let mut svgs = collect_svg_paths(icons_dir).unwrap_or_else(|e| panic!("icons: {e}"));
    svgs.sort();
    for path in &svgs {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let icons =
        load_svg_icons_from_paths(icons_dir, &svgs).unwrap_or_else(|e| panic!("icons: {e}"));
    render_rust(&icons)
}

fn collect_svg_paths(icons_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries =
        fs::read_dir(icons_dir).map_err(|e| format!("cannot read {}: {e}", icons_dir.display()))?;
    let mut svgs = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot read entry in {}: {e}", icons_dir.display()))?
            .path();
        if path.extension().and_then(|e| e.to_str()) == Some("svg") {
            svgs.push(path);
        }
    }
    svgs.sort();
    Ok(svgs)
}

#[allow(dead_code)]
pub fn load_svg_icons(icons_dir: &Path) -> Result<Vec<(String, Vec<RawOp>)>, String> {
    let svgs = collect_svg_paths(icons_dir)?;
    load_svg_icons_from_paths(icons_dir, &svgs)
}

fn load_svg_icons_from_paths(
    icons_dir: &Path,
    svgs: &[PathBuf],
) -> Result<Vec<(String, Vec<RawOp>)>, String> {
    if svgs.is_empty() {
        return Err(format!("no .svg files found in {}", icons_dir.display()));
    }
    let mut icons = Vec::with_capacity(svgs.len());
    let mut seen = BTreeSet::new();
    for path in svgs {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("{}: non-UTF-8 file name", path.display()))?;
        if !is_snake_case(stem) {
            return Err(format!(
                "{}: icon file name must be snake_case",
                path.display()
            ));
        }
        let variant = pascal(stem);
        if !seen.insert(variant.clone()) {
            return Err(format!(
                "{}: duplicate icon variant {variant}",
                path.display()
            ));
        }
        let xml = fs::read_to_string(path)
            .map_err(|e| format!("{}: cannot read SVG: {e}", path.display()))?;
        let ops = parse_svg_str(&xml, &path.display().to_string())?;
        icons.push((stem.to_string(), ops));
    }
    Ok(icons)
}

struct XmlTag {
    name: String,
    attrs: Vec<(String, String)>,
}

pub fn parse_svg_str(xml: &str, source: &str) -> Result<Vec<RawOp>, String> {
    let tags = extract_tags(xml, source)?;
    let svg_attrs = tags
        .iter()
        .find(|t| local_name(&t.name) == "svg")
        .map(|t| &t.attrs)
        .ok_or_else(|| format!("{source}: missing <svg> element"))?;
    let vb_text =
        attr_value(svg_attrs, "viewBox").ok_or_else(|| format!("{source}: missing viewBox"))?;
    let view_box = parse_view_box(&vb_text, source)?;

    let mut ops = Vec::new();
    for tag in &tags {
        if local_name(&tag.name) == "path"
            && let Some(d) = attr_value(&tag.attrs, "d")
        {
            let mut parsed = parse_path_data(&d, view_box).map_err(|e| format!("{source}: {e}"))?;
            ops.append(&mut parsed);
        }
    }
    if ops.is_empty() {
        return Err(format!("{source}: icon produced no path commands"));
    }
    for op in &ops {
        op.visit_coords(|c| {
            if !(0.0..=24.0).contains(&c) {
                Err(format!(
                    "{source}: coordinate {c} is outside the 24x24 viewBox"
                ))
            } else {
                Ok(())
            }
        })?;
    }
    Ok(ops)
}

fn is_snake_case(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn pascal(stem: &str) -> String {
    let mut out = String::new();
    for part in stem.split('_').filter(|p| !p.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

fn local_name(tag: &str) -> &str {
    tag.rsplit(':').next().unwrap_or(tag)
}

fn extract_tags(xml: &str, source: &str) -> Result<Vec<XmlTag>, String> {
    let bytes = xml.as_bytes();
    let mut i = 0;
    let mut tags = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut has_root = false;
    while i < bytes.len() {
        let Some(rel) = xml[i..].find('<') else {
            break;
        };
        i += rel + 1;
        if xml[i..].starts_with("!--") {
            let Some(end) = xml[i + 3..].find("-->") else {
                return Err(format!("{source}: unclosed XML comment"));
            };
            i += 3 + end + 3;
            continue;
        }
        if xml[i..].starts_with('?') || xml[i..].starts_with('!') {
            let Some(end) = xml[i..].find('>') else {
                return Err(format!("{source}: unclosed XML declaration"));
            };
            i += end + 1;
            continue;
        }
        if xml[i..].starts_with('/') {
            let Some(end) = xml[i + 1..].find('>') else {
                return Err(format!("{source}: unclosed XML end tag"));
            };
            let end_name = xml[i + 1..i + 1 + end].trim();
            if stack.pop().as_deref() != Some(end_name) {
                return Err(format!("{source}: mismatched XML end tag </{end_name}>"));
            }
            i += 1 + end + 1;
            continue;
        }
        let (tag_body, next_i) = read_tag_body(xml, i, source)?;
        i = next_i;
        let body = tag_body.trim();
        let (trimmed, self_closing) = match body.strip_suffix('/') {
            Some(before) => (before.trim(), true),
            None => (body, false),
        };
        let (name, rest) = split_tag_name(trimmed)
            .ok_or_else(|| format!("{source}: invalid XML tag <{trimmed}>"))?;
        if stack.is_empty() {
            if has_root {
                return Err(format!("{source}: multiple XML root elements"));
            }
            has_root = true;
            if local_name(name) != "svg" {
                return Err(format!("{source}: root element must be <svg>"));
            }
        }
        let attrs = parse_attributes(rest, source)?;
        if !self_closing {
            stack.push(name.to_string());
        }
        tags.push(XmlTag {
            name: name.to_string(),
            attrs,
        });
    }
    if let Some(open) = stack.last() {
        return Err(format!("{source}: unclosed XML element <{open}>"));
    }
    if !has_root {
        return Err(format!("{source}: missing <svg> element"));
    }
    Ok(tags)
}

fn read_tag_body<'a>(xml: &'a str, start: usize, source: &str) -> Result<(&'a str, usize), String> {
    let mut quote: Option<u8> = None;
    let bytes = xml.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Ok((&xml[start..i], i + 1)),
            None => {}
        }
        i += 1;
    }
    Err(format!("{source}: unclosed XML tag"))
}

fn split_tag_name(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let end = s.find(|c: char| c.is_ascii_whitespace()).unwrap_or(s.len());
    Some((&s[..end], &s[end..]))
}

fn parse_attributes(mut s: &str, source: &str) -> Result<Vec<(String, String)>, String> {
    let mut attrs = Vec::new();
    loop {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let eq = s
            .find('=')
            .ok_or_else(|| format!("{source}: malformed XML attribute near {s:?}"))?;
        let name = s[..eq].trim();
        s = s[eq + 1..].trim_start();
        let mut chars = s.chars();
        let q = chars
            .next()
            .filter(|&c| c == '"' || c == '\'')
            .ok_or_else(|| format!("{source}: expected quoted value for attribute {name}"))?;
        let rest = &s[1..];
        let end = rest
            .find(q)
            .ok_or_else(|| format!("{source}: unclosed attribute value for {name}"))?;
        let val = &rest[..end];
        attrs.push((name.to_string(), val.to_string()));
        s = &rest[end + 1..];
    }
    Ok(attrs)
}

fn attr_value(attrs: &[(String, String)], key: &str) -> Option<String> {
    attrs
        .iter()
        .find(|(k, _)| local_name(k) == key)
        .map(|(_, v)| v.clone())
}

fn parse_view_box(text: &str, source: &str) -> Result<(f64, f64, f64, f64), String> {
    let parts: Vec<f64> = text
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.parse::<f64>()
                .map_err(|_| format!("{source}: invalid viewBox {text:?}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.len() != 4 {
        return Err(format!("{source}: invalid viewBox {text:?}"));
    }
    Ok((parts[0], parts[1], parts[2], parts[3]))
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Cmd(char),
    Num(String),
}

fn tokenize_path(d: &str) -> Result<Vec<Token>, String> {
    let bytes = d.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if matches!(
            b,
            b'M' | b'm'
                | b'L'
                | b'l'
                | b'H'
                | b'h'
                | b'V'
                | b'v'
                | b'C'
                | b'c'
                | b'S'
                | b's'
                | b'Q'
                | b'q'
                | b'T'
                | b't'
                | b'A'
                | b'a'
                | b'Z'
                | b'z'
        ) {
            tokens.push(Token::Cmd(b as char));
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            return Err(format!("unsupported path command {:?} in {d:?}", b as char));
        }
        if let Some((num, next)) = read_number(d, i) {
            tokens.push(Token::Num(num.to_string()));
            i = next;
        } else {
            let ch = d[i..].chars().next().unwrap_or('\0');
            return Err(format!("unexpected character {ch:?} in path data: {d:?}"));
        }
    }
    Ok(tokens)
}

fn read_number(d: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = d.as_bytes();
    let mut i = start;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut digits_before = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        digits_before = true;
        i += 1;
    }
    let mut digits_after = false;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            digits_after = true;
            i += 1;
        }
    }
    if !digits_before && !digits_after {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let exp_start = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    Some((&d[start..i], i))
}

fn arc_to_cubics(
    (x0, y0): (f64, f64),
    (rx_in, ry_in): (f64, f64),
    phi_deg: f64,
    large_arc: bool,
    sweep: bool,
    (x1, y1): (f64, f64),
) -> Vec<[f64; 6]> {
    if x0 == x1 && y0 == y1 {
        return Vec::new();
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx == 0.0 || ry == 0.0 {
        return vec![[x0, y0, x1, y1, x1, y1]];
    }
    let phi = phi_deg.rem_euclid(360.0).to_radians();
    let (sin_p, cos_p) = phi.sin_cos();
    let dx2 = (x0 - x1) / 2.0;
    let dy2 = (y0 - y1) / 2.0;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let scale = lam.sqrt();
        rx *= scale;
        ry *= scale;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = rx2 * y1p2 + ry2 * x1p2;
    let mut factor = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large_arc == sweep {
        factor = -factor;
    }
    let cxp = factor * rx * y1p / ry;
    let cyp = -factor * ry * x1p / rx;
    let cx = cos_p * cxp - sin_p * cyp + (x0 + x1) / 2.0;
    let cy = sin_p * cxp + cos_p * cyp + (y0 + y1) / 2.0;

    let vec_angle = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        let dot = ux * vx + uy * vy;
        let mag = ux.hypot(uy) * vx.hypot(vy);
        let cos_a = if mag > 0.0 {
            (dot / mag).clamp(-1.0, 1.0)
        } else {
            1.0
        };
        let ang = cos_a.acos();
        if (ux * vy - uy * vx) < 0.0 { -ang } else { ang }
    };

    let theta1 = vec_angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dtheta = vec_angle(
        (x1p - cxp) / rx,
        (y1p - cyp) / ry,
        (-x1p - cxp) / rx,
        (-y1p - cyp) / ry,
    );
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }

    let segs = ((dtheta.abs() / (PI / 2.0)).ceil() as usize).max(1);
    let delta = dtheta / segs as f64;
    let t = (4.0 / 3.0) * (delta / 4.0).tan();
    let map_pt = |px: f64, py: f64| -> (f64, f64) {
        let sx = px * rx;
        let sy = py * ry;
        (cos_p * sx - sin_p * sy + cx, sin_p * sx + cos_p * sy + cy)
    };
    let mut out = Vec::with_capacity(segs);
    for i in 0..segs {
        let a0 = theta1 + i as f64 * delta;
        let a1 = a0 + delta;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let q1 = map_pt(c0 - t * s0, s0 + t * c0);
        let q2 = map_pt(c1 + t * s1, s1 - t * c1);
        let q3 = map_pt(c1, s1);
        out.push([q1.0, q1.1, q2.0, q2.1, q3.0, q3.1]);
    }
    out
}

fn round4(v: f64) -> f64 {
    let r = (v * 10_000.0).round() / 10_000.0;
    if r == 0.0 { 0.0 } else { r }
}

pub fn parse_path_data(d: &str, view_box: (f64, f64, f64, f64)) -> Result<Vec<RawOp>, String> {
    let (vx, vy, vw, vh) = view_box;
    if vw <= 0.0 || vh <= 0.0 {
        return Err(format!("invalid viewBox {view_box:?}"));
    }
    let norm = |v: f64| -> Result<f64, String> {
        if !v.is_finite() || !(0.0..=24.0).contains(&v) {
            return Err(format!("coordinate {v} is outside the 24x24 viewBox"));
        }
        Ok(round4(v))
    };
    let norm_x = |x: f64| norm(((x - vx) * 24.0) / vw);
    let norm_y = |y: f64| norm(((y - vy) * 24.0) / vh);

    let mut tokens = tokenize_path(d)?;
    let mut idx = 0;
    let mut cmd: Option<char> = None;
    let mut has_initial_move = false;
    let (mut cx, mut cy) = (0.0, 0.0);
    let (mut sub_x, mut sub_y) = (0.0, 0.0);
    let mut last_q: Option<(f64, f64)> = None;
    let mut last_c: Option<(f64, f64)> = None;
    let mut subpath: Vec<RawOp> = Vec::new();
    let mut subpath_has_draw = false;
    let mut ops: Vec<RawOp> = Vec::new();

    let next_float = |tokens: &[Token], idx: &mut usize, cur_cmd: char| -> Result<f64, String> {
        let Some(Token::Num(s)) = tokens.get(*idx) else {
            return Err(format!("missing numeric argument for {cur_cmd:?} in {d:?}"));
        };
        *idx += 1;
        s.parse::<f64>()
            .map_err(|_| format!("invalid numeric argument {s:?} for {cur_cmd:?} in {d:?}"))
    };

    let next_flag =
        |tokens: &mut Vec<Token>, idx: &mut usize, cur_cmd: char| -> Result<bool, String> {
            let Some(Token::Num(s)) = tokens.get(*idx).cloned() else {
                return Err(format!("missing arc flag for {cur_cmd:?} in {d:?}"));
            };
            if s == "0" || s == "1" {
                *idx += 1;
                return Ok(s == "1");
            }
            let mut chars = s.chars();
            if let Some(first @ ('0' | '1')) = chars.next() {
                tokens[*idx] = Token::Num(chars.as_str().to_string());
                return Ok(first == '1');
            }
            Err(format!("invalid arc flag {s:?} in {d:?}"))
        };

    let flush_subpath = |ops: &mut Vec<RawOp>,
                         subpath: &mut Vec<RawOp>,
                         subpath_has_draw: &mut bool,
                         close: bool| {
        if !subpath.is_empty() && *subpath_has_draw {
            ops.append(subpath);
            if close {
                ops.push(RawOp::Z);
            }
        } else {
            subpath.clear();
        }
        *subpath_has_draw = false;
    };

    while idx < tokens.len() {
        if let Token::Cmd(c) = tokens[idx] {
            cmd = Some(c);
            idx += 1;
        } else if cmd.is_none() {
            return Err(format!("path must start with M/m: {d:?}"));
        }

        let cur = cmd.expect("command set");
        if !has_initial_move && !matches!(cur, 'M' | 'm') {
            return Err(format!("path must start with M/m: {d:?}"));
        }
        if cur == 'Z' || cur == 'z' {
            flush_subpath(&mut ops, &mut subpath, &mut subpath_has_draw, true);
            cx = sub_x;
            cy = sub_y;
            last_q = None;
            last_c = None;
            cmd = None;
            continue;
        }
        if !matches!(cur, 'M' | 'm') && subpath.is_empty() {
            // SVG 2: a drawing command after Z begins a new subpath at the closed figure's initial point.
            subpath.push(RawOp::M(norm_x(sub_x)?, norm_y(sub_y)?));
        }

        match cur {
            'M' | 'm' => {
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 'm' {
                    x += cx;
                    y += cy;
                }
                flush_subpath(&mut ops, &mut subpath, &mut subpath_has_draw, false);
                has_initial_move = true;
                cx = x;
                cy = y;
                sub_x = x;
                sub_y = y;
                subpath.push(RawOp::M(norm_x(cx)?, norm_y(cy)?));
                last_q = None;
                last_c = None;
                cmd = Some(if cur == 'M' { 'L' } else { 'l' });
            }
            'L' | 'l' => {
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 'l' {
                    x += cx;
                    y += cy;
                }
                cx = x;
                cy = y;
                subpath.push(RawOp::L(norm_x(cx)?, norm_y(cy)?));
                subpath_has_draw = true;
                last_q = None;
                last_c = None;
            }
            'H' | 'h' => {
                let mut x = next_float(&tokens, &mut idx, cur)?;
                if cur == 'h' {
                    x += cx;
                }
                cx = x;
                subpath.push(RawOp::L(norm_x(cx)?, norm_y(cy)?));
                subpath_has_draw = true;
                last_q = None;
                last_c = None;
            }
            'V' | 'v' => {
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 'v' {
                    y += cy;
                }
                cy = y;
                subpath.push(RawOp::L(norm_x(cx)?, norm_y(cy)?));
                subpath_has_draw = true;
                last_q = None;
                last_c = None;
            }
            'Q' | 'q' => {
                let mut qx = next_float(&tokens, &mut idx, cur)?;
                let mut qy = next_float(&tokens, &mut idx, cur)?;
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 'q' {
                    qx += cx;
                    qy += cy;
                    x += cx;
                    y += cy;
                }
                last_q = Some((qx, qy));
                last_c = None;
                cx = x;
                cy = y;
                subpath.push(RawOp::Q(norm_x(qx)?, norm_y(qy)?, norm_x(cx)?, norm_y(cy)?));
                subpath_has_draw = true;
            }
            'T' | 't' => {
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 't' {
                    x += cx;
                    y += cy;
                }
                let (qx, qy) = match last_q {
                    Some((lq_x, lq_y)) => (2.0 * cx - lq_x, 2.0 * cy - lq_y),
                    None => (cx, cy),
                };
                last_q = Some((qx, qy));
                last_c = None;
                cx = x;
                cy = y;
                subpath.push(RawOp::Q(norm_x(qx)?, norm_y(qy)?, norm_x(cx)?, norm_y(cy)?));
                subpath_has_draw = true;
            }
            'C' | 'c' => {
                let mut x1 = next_float(&tokens, &mut idx, cur)?;
                let mut y1 = next_float(&tokens, &mut idx, cur)?;
                let mut x2 = next_float(&tokens, &mut idx, cur)?;
                let mut y2 = next_float(&tokens, &mut idx, cur)?;
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 'c' {
                    x1 += cx;
                    y1 += cy;
                    x2 += cx;
                    y2 += cy;
                    x += cx;
                    y += cy;
                }
                last_c = Some((x2, y2));
                last_q = None;
                cx = x;
                cy = y;
                subpath.push(RawOp::C(
                    norm_x(x1)?,
                    norm_y(y1)?,
                    norm_x(x2)?,
                    norm_y(y2)?,
                    norm_x(cx)?,
                    norm_y(cy)?,
                ));
                subpath_has_draw = true;
            }
            'S' | 's' => {
                let mut x2 = next_float(&tokens, &mut idx, cur)?;
                let mut y2 = next_float(&tokens, &mut idx, cur)?;
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 's' {
                    x2 += cx;
                    y2 += cy;
                    x += cx;
                    y += cy;
                }
                let (x1, y1) = match last_c {
                    Some((lc_x, lc_y)) => (2.0 * cx - lc_x, 2.0 * cy - lc_y),
                    None => (cx, cy),
                };
                last_c = Some((x2, y2));
                last_q = None;
                cx = x;
                cy = y;
                subpath.push(RawOp::C(
                    norm_x(x1)?,
                    norm_y(y1)?,
                    norm_x(x2)?,
                    norm_y(y2)?,
                    norm_x(cx)?,
                    norm_y(cy)?,
                ));
                subpath_has_draw = true;
            }
            'A' | 'a' => {
                let rx = next_float(&tokens, &mut idx, cur)?;
                let ry = next_float(&tokens, &mut idx, cur)?;
                let rot = next_float(&tokens, &mut idx, cur)?;
                let large = next_flag(&mut tokens, &mut idx, cur)?;
                let sweep = next_flag(&mut tokens, &mut idx, cur)?;
                let mut x = next_float(&tokens, &mut idx, cur)?;
                let mut y = next_float(&tokens, &mut idx, cur)?;
                if cur == 'a' {
                    x += cx;
                    y += cy;
                }
                for [x1, y1, x2, y2, x3, y3] in
                    arc_to_cubics((cx, cy), (rx, ry), rot, large, sweep, (x, y))
                {
                    subpath.push(RawOp::C(
                        norm_x(x1)?,
                        norm_y(y1)?,
                        norm_x(x2)?,
                        norm_y(y2)?,
                        norm_x(x3)?,
                        norm_y(y3)?,
                    ));
                    subpath_has_draw = true;
                }
                cx = x;
                cy = y;
                last_q = None;
                last_c = None;
            }
            other => return Err(format!("unsupported path command {other:?}")),
        }
    }

    flush_subpath(&mut ops, &mut subpath, &mut subpath_has_draw, false);
    Ok(ops)
}

fn format_f32(v: f64) -> String {
    let v = round4(v);
    if v == 0.0 {
        return "0.0".to_string();
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.contains('.') {
        s.to_string()
    } else {
        format!("{s}.0")
    }
}

pub fn render_rust(icons: &[(String, Vec<RawOp>)]) -> String {
    let mut out = String::from(
        "// Generated by shared/build/icons.rs from shared/icons/material/*.svg. Do not edit.\n\n\
         #[derive(Debug, Clone, Copy, PartialEq)]\n\
         pub enum PathOp {\n\
             MoveTo(f32, f32),\n\
             LineTo(f32, f32),\n\
             QuadTo(f32, f32, f32, f32),\n\
             CubicTo(f32, f32, f32, f32, f32, f32),\n\
             Close,\n\
         }\n\n\
         #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\n\
         #[repr(usize)]\n\
         pub enum Icon {\n",
    );
    let variants: Vec<(String, &[RawOp])> = icons
        .iter()
        .map(|(stem, ops)| (pascal(stem), ops.as_slice()))
        .collect();
    for (idx, (variant, _)) in variants.iter().enumerate() {
        writeln!(out, "    {variant} = {idx},").unwrap();
    }
    writeln!(out, "}}\n").unwrap();
    writeln!(out, "impl Icon {{").unwrap();
    writeln!(out, "    pub const COUNT: usize = {};", variants.len()).unwrap();
    writeln!(out, "    pub const ALL: [Icon; Self::COUNT] = [").unwrap();
    for (variant, _) in &variants {
        writeln!(out, "        Self::{variant},").unwrap();
    }
    out.push_str(
        "    ];\n\n\
             pub fn ops(self) -> &'static [PathOp] {\n\
                 ICON_OPS[self as usize]\n\
             }\n\
         }\n\n\
         static ICON_OPS: [&[PathOp]; Icon::COUNT] = [\n",
    );
    for (_, ops) in &variants {
        out.push_str("    &[\n");
        for op in *ops {
            match *op {
                RawOp::M(x, y) => {
                    writeln!(
                        out,
                        "        PathOp::MoveTo({}, {}),",
                        format_f32(x),
                        format_f32(y)
                    )
                    .unwrap();
                }
                RawOp::L(x, y) => {
                    writeln!(
                        out,
                        "        PathOp::LineTo({}, {}),",
                        format_f32(x),
                        format_f32(y)
                    )
                    .unwrap();
                }
                RawOp::Q(x1, y1, x2, y2) => {
                    writeln!(
                        out,
                        "        PathOp::QuadTo({}, {}, {}, {}),",
                        format_f32(x1),
                        format_f32(y1),
                        format_f32(x2),
                        format_f32(y2)
                    )
                    .unwrap();
                }
                RawOp::C(x1, y1, x2, y2, x3, y3) => {
                    writeln!(
                        out,
                        "        PathOp::CubicTo({}, {}, {}, {}, {}, {}),",
                        format_f32(x1),
                        format_f32(y1),
                        format_f32(x2),
                        format_f32(y2),
                        format_f32(x3),
                        format_f32(y3)
                    )
                    .unwrap();
                }
                RawOp::Z => {
                    out.push_str("        PathOp::Close,\n");
                }
            }
        }
        out.push_str("    ],\n");
    }
    out.push_str("];\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_material_viewbox_and_relative_commands() {
        let ops = parse_path_data(
            "M200-200v-560h560v560H200Zm80-80q40 0 40-40t-40-40Z",
            (0.0, -960.0, 960.0, 960.0),
        )
        .unwrap();
        assert_eq!(
            ops,
            vec![
                RawOp::M(5.0, 19.0),
                RawOp::L(5.0, 5.0),
                RawOp::L(19.0, 5.0),
                RawOp::L(19.0, 19.0),
                RawOp::L(5.0, 19.0),
                RawOp::Z,
                RawOp::M(7.0, 17.0),
                RawOp::Q(8.0, 17.0, 8.0, 16.0),
                RawOp::Q(8.0, 15.0, 7.0, 15.0),
                RawOp::Z,
            ]
        );
    }

    #[test]
    fn skips_degenerate_anchor_subpaths() {
        let ops = parse_path_data("M480-480Zm120 0v240Z", (0.0, -960.0, 960.0, 960.0)).unwrap();
        assert_eq!(
            ops,
            vec![RawOp::M(15.0, 12.0), RawOp::L(15.0, 18.0), RawOp::Z,]
        );
    }

    #[test]
    fn all_bundled_icons_fit_inside_24x24_box() {
        let icons_dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shared/icons/material");
        let icons = load_svg_icons(&icons_dir).unwrap();
        assert_eq!(icons.len(), 20);
        for (stem, ops) in &icons {
            assert!(!ops.is_empty(), "{stem} has no ops");
            for op in ops {
                op.visit_coords(|c| {
                    assert!((0.0..=24.0).contains(&c), "{stem}: {c} outside 0..=24");
                    Ok(())
                })
                .unwrap();
            }
        }
    }

    #[test]
    fn rejects_invalid_svgs_with_clear_errors() {
        let no_move = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="L10 10"/></svg>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(no_move.contains("must start with M/m"), "{no_move}");

        let unknown = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0 W 10 10"/></svg>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(unknown.contains("unsupported path command"), "{unknown}");

        let outside = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0 L25 10 Z"/></svg>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(outside.contains("outside the 24x24 viewBox"), "{outside}");

        let tiny_outside = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0 L24.00001 10 Z"/></svg>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(
            tiny_outside.contains("outside the 24x24 viewBox"),
            "{tiny_outside}"
        );

        let no_vb = parse_svg_str(r#"<svg><path d="M0 0 L10 10"/></svg>"#, "bad.svg").unwrap_err();
        assert!(no_vb.contains("missing viewBox"), "{no_vb}");

        let unclosed_svg = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0 L10 10 Z"/>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(
            unclosed_svg.contains("unclosed XML element"),
            "{unclosed_svg}"
        );

        let mismatched = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0 L10 10 Z"></svg>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(
            mismatched.contains("mismatched XML end tag"),
            "{mismatched}"
        );

        let non_svg_root = parse_svg_str(
            r#"<g><svg viewBox="0 0 24 24"><path d="M0 0 L10 10 Z"/></svg></g>"#,
            "bad.svg",
        )
        .unwrap_err();
        assert!(
            non_svg_root.contains("root element must be <svg>"),
            "{non_svg_root}"
        );
    }

    #[test]
    fn drawing_command_after_z_starts_new_figure_at_closed_initial_point() {
        let ops = parse_svg_str(
            r#"<svg viewBox="0 0 24 24"><path d="M2 2 L10 2 L10 10 Z L2 10 Z"/></svg>"#,
            "ok.svg",
        )
        .unwrap();
        assert_eq!(
            ops,
            vec![
                RawOp::M(2.0, 2.0),
                RawOp::L(10.0, 2.0),
                RawOp::L(10.0, 10.0),
                RawOp::Z,
                RawOp::M(2.0, 2.0),
                RawOp::L(2.0, 10.0),
                RawOp::Z,
            ]
        );
    }

    #[test]
    fn empty_directory_fails() {
        let tmp = std::env::temp_dir().join(format!("lanterna-empty-icons-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let err = load_svg_icons(&tmp).unwrap_err();
        let _ = fs::remove_dir_all(&tmp);
        assert!(err.contains("no .svg files found"), "{err}");
    }
}
