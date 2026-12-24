//! A byte scanner for the XML of 3MF parts: tags and their attributes, nothing else. There is no
//! tree and no text: a 3MF file is attributes only, and a mesh is millions of `<vertex .../>`.
//! Comments, CDATA, processing instructions and a `<!DOCTYPE>` are skipped; entities are only
//! decoded in the attribute values the loader asks for (the five named ones and numeric
//! references), so nothing can expand.

use std::borrow::Cow;

use super::super::error::ModelError;

/// A start, empty-element or end tag.
pub(super) enum Event<'a> {
    Start(Tag<'a>),
    Empty(Tag<'a>),
    End,
}

/// A tag's qualified name and the raw text of its attributes.
#[derive(Clone, Copy)]
pub(super) struct Tag<'a> {
    pub name: &'a [u8],
    attrs: &'a [u8],
}

pub(super) struct Xml<'a> {
    b: &'a [u8],
    i: usize,
}

fn bad(message: &str) -> ModelError {
    ModelError::malformed(format!("the XML is damaged: {message}"))
}

fn find(b: &[u8], from: usize, pattern: &[u8]) -> Option<usize> {
    let first = *pattern.first()?;
    let mut at = from;
    while at + pattern.len() <= b.len() {
        let hit = b[at..].iter().position(|&c| c == first)?;
        at += hit;
        if b[at..].starts_with(pattern) {
            return Some(at);
        }
        at += 1;
    }
    None
}

impl<'a> Xml<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        Self { b: bytes, i: 0 }
    }

    /// The next tag, `None` at the end of the text.
    pub fn next(&mut self) -> Result<Option<Event<'a>>, ModelError> {
        loop {
            let Some(rel) = self.b[self.i..].iter().position(|&c| c == b'<') else {
                return Ok(None);
            };
            let open = self.i + rel;
            let rest = &self.b[open + 1..];
            match rest.first() {
                None => return Err(bad("the text ends inside a tag")),
                Some(b'?') => self.i = self.skip(open, b"?>")?,
                Some(b'!') if rest.starts_with(b"!--") => self.i = self.skip(open + 3, b"-->")?,
                Some(b'!') if rest.starts_with(b"![CDATA[") => self.i = self.skip(open, b"]]>")?,
                Some(b'!') => self.i = self.skip_declaration(open)?,
                Some(b'/') => {
                    let close = self.close_of(open)?;
                    self.i = close + 1;
                    return Ok(Some(Event::End));
                }
                Some(_) => {
                    let close = self.close_of(open)?;
                    self.i = close + 1;
                    let mut body = &self.b[open + 1..close];
                    let empty = body.last() == Some(&b'/');
                    if empty {
                        body = &body[..body.len() - 1];
                    }
                    let name_end = body
                        .iter()
                        .position(|c| c.is_ascii_whitespace())
                        .unwrap_or(body.len());
                    let tag = Tag {
                        name: &body[..name_end],
                        attrs: &body[name_end..],
                    };
                    return Ok(Some(if empty {
                        Event::Empty(tag)
                    } else {
                        Event::Start(tag)
                    }));
                }
            }
        }
    }

    /// What follows the start tag just read, up to the end tag that closes it: the text between
    /// and the offset just past that end tag. `None` when a comment, CDATA section or instruction
    /// comes first, or nothing closes it: the caller then reads tag by tag. The reader does not
    /// move.
    pub fn block(&self) -> Option<(&'a [u8], usize)> {
        let rest = &self.b[self.i..];
        let mut at = 0;
        while let Some(p) = rest[at..].iter().position(|&c| c == b'<') {
            let open = at + p;
            match rest.get(open + 1) {
                Some(b'/') => {
                    let close = rest[open..].iter().position(|&c| c == b'>')?;
                    return Some((&rest[..open], self.i + open + close + 1));
                }
                Some(b'!' | b'?') | None => return None,
                Some(_) => at = open + 1,
            }
        }
        None
    }

    /// Continues after `to`, an offset [`block`](Self::block) gave.
    pub fn advance(&mut self, to: usize) {
        self.i = to;
    }

    fn skip(&self, from: usize, end: &[u8]) -> Result<usize, ModelError> {
        find(self.b, from, end)
            .map(|at| at + end.len())
            .ok_or_else(|| bad("a comment, CDATA section or instruction does not end"))
    }

    /// `<!DOCTYPE ...>`, with an internal subset in brackets; its content is never read.
    fn skip_declaration(&self, open: usize) -> Result<usize, ModelError> {
        let mut depth = 0usize;
        for (k, &c) in self.b[open..].iter().enumerate() {
            match c {
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                b'>' if depth == 0 => return Ok(open + k + 1),
                _ => {}
            }
        }
        Err(bad("a declaration does not end"))
    }

    /// The `>` that ends the tag opened at `open`; quotes may hold a `>`.
    fn close_of(&self, open: usize) -> Result<usize, ModelError> {
        let mut quote = 0u8;
        for (k, &c) in self.b[open + 1..].iter().enumerate() {
            match (quote, c) {
                (0, b'"' | b'\'') => quote = c,
                (q, c) if q != 0 && q == c => quote = 0,
                (0, b'>') => return Ok(open + 1 + k),
                _ => {}
            }
        }
        Err(bad("a tag does not end"))
    }
}

impl<'a> Tag<'a> {
    /// The attributes in order as (name, raw value).
    pub fn attributes(&self) -> Attributes<'a> {
        Attributes {
            b: self.attrs,
            i: 0,
        }
    }

    /// The raw value of the attribute with this exact name.
    pub fn get(&self, name: &[u8]) -> Option<&'a [u8]> {
        self.attributes().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// True when the attributes declare a namespace (`xmlns`).
    pub fn declares_namespaces(&self) -> bool {
        find(self.attrs, 0, b"xmlns").is_some()
    }
}

pub(super) struct Attributes<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Iterator for Attributes<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let b = self.b;
        while self.i < b.len() && b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
        let start = self.i;
        while self.i < b.len() && b[self.i] != b'=' && !b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
        let name = &b[start..self.i];
        while self.i < b.len() && b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
        if name.is_empty() || b.get(self.i) != Some(&b'=') {
            self.i = b.len();
            return None;
        }
        self.i += 1;
        while self.i < b.len() && b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
        let quote = *b.get(self.i)?;
        if quote != b'"' && quote != b'\'' {
            self.i = b.len();
            return None;
        }
        let from = self.i + 1;
        let len = b[from..].iter().position(|&c| c == quote)?;
        self.i = from + len + 1;
        Some((name, &b[from..from + len]))
    }
}

/// An attribute value as text, with the five named entities and numeric references decoded.
pub(super) fn text(raw: &[u8]) -> Cow<'_, str> {
    let s = String::from_utf8_lossy(raw);
    if !s.contains('&') {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = &*s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(xml: &str) -> Vec<String> {
        let mut x = Xml::new(xml.as_bytes());
        let mut out = Vec::new();
        while let Some(e) = x.next().unwrap() {
            out.push(match e {
                Event::Start(t) => format!("<{}", String::from_utf8_lossy(t.name)),
                Event::Empty(t) => format!("<{}/", String::from_utf8_lossy(t.name)),
                Event::End => ">".into(),
            });
        }
        out
    }

    #[test]
    fn tags_comments_cdata_and_doctypes_are_told_apart() {
        let xml = "\u{feff}<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY x \"<b>\">]><a k='1 > 0'>\
                   <!-- <hidden/> --><![CDATA[<also hidden/>]]><b x=\"1\"/>text<c></c></a>";
        assert_eq!(names(xml), ["<a", "<b/", "<c", ">", ">"]);
    }

    #[test]
    fn attributes_keep_quotes_and_decode_entities_on_request() {
        let mut x = Xml::new(br#"<m a = "1" b='x &amp; &#65;&#x42; &bogus; &lt;'  c="&amp"/>"#);
        let Some(Event::Empty(tag)) = x.next().unwrap() else {
            panic!()
        };
        let all: Vec<_> = tag
            .attributes()
            .map(|(n, v)| (n.to_vec(), text(v).into_owned()))
            .collect();
        assert_eq!(all[0], (b"a".to_vec(), "1".to_string()));
        assert_eq!(all[1].1, "x & AB &bogus; <");
        assert_eq!(all[2].1, "&amp");
        assert_eq!(tag.get(b"a"), Some(&b"1"[..]));
        assert!(!tag.declares_namespaces());
    }

    #[test]
    fn broken_text_is_an_error_not_a_hang() {
        for xml in [
            "<a",
            "<a b=\"1",
            "<!-- no end",
            "<![CDATA[ x",
            "<!DOCTYPE [",
            "<?x",
        ] {
            let mut x = Xml::new(xml.as_bytes());
            assert!(x.next().is_err(), "{xml}");
        }
    }
}
