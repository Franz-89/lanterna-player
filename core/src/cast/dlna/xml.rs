//! Minimal XML handling: enough to read UPnP descriptions and SOAP messages (no DTD, no validation).
//! Element names are matched without their namespace prefix.

/// Escapes text for an element body or an attribute value.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Resolves the five predefined entities and numeric character references; unknown ones stay as is.
pub(crate) fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let replaced = rest.find(';').filter(|&j| j <= 10).and_then(|j| {
            let ch = match &rest[1..j] {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                num => num
                    .strip_prefix("#x")
                    .or_else(|| num.strip_prefix("#X"))
                    .map(|h| u32::from_str_radix(h, 16))
                    .or_else(|| num.strip_prefix('#').map(|d| d.parse::<u32>()))
                    .and_then(|r| r.ok())
                    .and_then(char::from_u32),
            };
            ch.map(|c| (c, j + 1))
        });
        match replaced {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Open,
    Close,
    SelfClose,
}

struct Tag<'a> {
    start: usize,
    end: usize,
    name: &'a str,
    kind: Kind,
}

fn next_tag(xml: &str, mut pos: usize) -> Option<Tag<'_>> {
    let bytes = xml.as_bytes();
    loop {
        let lt = pos + xml.get(pos..)?.find('<')?;
        let rest = &xml[lt..];
        if rest.starts_with("<!--") {
            pos = lt + rest.find("-->")? + 3;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            pos = lt + rest.find("]]>")? + 3;
            continue;
        }
        let mut quote = 0u8;
        let mut end = None;
        for (i, &b) in bytes[lt + 1..].iter().enumerate() {
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                end = Some(lt + 1 + i);
                break;
            }
        }
        let end = end?;
        let inner = &xml[lt + 1..end];
        if inner.starts_with('?') || inner.starts_with('!') {
            pos = end + 1;
            continue;
        }
        let (kind, body) = if let Some(b) = inner.strip_prefix('/') {
            (Kind::Close, b)
        } else if let Some(b) = inner.strip_suffix('/') {
            (Kind::SelfClose, b)
        } else {
            (Kind::Open, inner)
        };
        let full = body.split(char::is_whitespace).next().unwrap_or("");
        let name = full.rsplit(':').next().unwrap_or(full);
        return Some(Tag { start: lt, end: end + 1, name, kind });
    }
}

/// Content and end offset of the element opened by `open` (None when it is never closed).
fn element_body<'a>(xml: &'a str, open: &Tag<'_>) -> Option<(&'a str, usize)> {
    let mut depth = 1;
    let mut p = open.end;
    while let Some(n) = next_tag(xml, p) {
        p = n.end;
        if n.name != open.name {
            continue;
        }
        match n.kind {
            Kind::Open => depth += 1,
            Kind::Close => {
                depth -= 1;
                if depth == 0 {
                    return Some((&xml[open.end..n.start], n.end));
                }
            }
            Kind::SelfClose => {}
        }
    }
    None
}

/// Inner content of every outermost element called `name`.
pub(crate) fn elements<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(t) = next_tag(xml, pos) {
        pos = t.end;
        if t.name != name {
            continue;
        }
        match t.kind {
            Kind::SelfClose => out.push(""),
            Kind::Close => {}
            Kind::Open => {
                if let Some((inner, after)) = element_body(xml, &t) {
                    out.push(inner);
                    pos = after;
                }
            }
        }
    }
    out
}

/// Inner content of the first element called `name`.
pub(crate) fn first<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    elements(xml, name).into_iter().next()
}

/// Trimmed, unescaped text of the first element called `name`.
pub(crate) fn text(xml: &str, name: &str) -> Option<String> {
    first(xml, name).map(text_of)
}

/// Trimmed, unescaped text of an element body (a CDATA section is taken literally).
pub(crate) fn text_of(inner: &str) -> String {
    let t = inner.trim();
    match t.strip_prefix("<![CDATA[").and_then(|c| c.strip_suffix("]]>")) {
        Some(c) => c.to_string(),
        None => unescape(t),
    }
}

/// `(name, inner)` of every direct child element of a fragment.
pub(crate) fn children(xml: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(t) = next_tag(xml, pos) {
        pos = t.end;
        match t.kind {
            Kind::Close => {}
            Kind::SelfClose => out.push((t.name, "")),
            Kind::Open => {
                if let Some((inner, after)) = element_body(xml, &t) {
                    out.push((t.name, inner));
                    pos = after;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_roundtrip() {
        let s = "a & b < c > \"d\" 'e'";
        assert_eq!(escape(s), "a &amp; b &lt; c &gt; &quot;d&quot; &apos;e&apos;");
        assert_eq!(unescape(&escape(s)), s);
    }

    #[test]
    fn unescape_numeric_and_unknown() {
        assert_eq!(unescape("&#65;&#x42;&bogus; &amp"), "AB&bogus; &amp");
        assert_eq!(unescape("&amp;lt;"), "&lt;");
    }

    #[test]
    fn finds_elements_ignoring_prefixes_and_nesting() {
        let xml = r#"<?xml version="1.0"?><a:r xmlns:a="x"><!-- c --><a:s><s>1</s></a:s><s>2 &amp; 3</s><e/></a:r>"#;
        assert_eq!(elements(xml, "s"), vec!["<s>1</s>", "2 &amp; 3"]);
        assert_eq!(text(xml, "e").as_deref(), Some(""));
        let kids = children(first(xml, "r").unwrap());
        assert_eq!(kids.iter().map(|k| k.0).collect::<Vec<_>>(), vec!["s", "s", "e"]);
    }

    #[test]
    fn cdata_and_quoted_gt() {
        let xml = r#"<a x="1>2"><b><![CDATA[<x>&]]></b></a>"#;
        assert_eq!(text(xml, "b").as_deref(), Some("<x>&"));
        assert!(first(xml, "a").is_some());
    }
}
