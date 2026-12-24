//! XMP packets: the value lookup every format that carries one shares.

/// Value of an XMP property written either as `<name>value</name>` or `name="value"` (single
/// quotes and spaces around the `=` are fine).
pub(crate) fn value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    if let Some(i) = xml.find(&open) {
        let rest = &xml[i + open.len()..];
        return Some(rest[..rest.find('<')?].trim());
    }
    xml.match_indices(name).find_map(|(i, _)| {
        let rest = xml[i + name.len()..].trim_start().strip_prefix('=')?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|q| matches!(q, '"' | '\''))?;
        let rest = &rest[1..];
        Some(rest[..rest.find(quote)?].trim())
    })
}

/// The numbers of an XMP property that is one value (`name="1.5"`) or a sequence of them
/// (`<name><rdf:Seq><rdf:li>1</rdf:li><rdf:li>2</rdf:li></rdf:Seq></name>`). `None` when the
/// property is absent or one of its values is no number.
pub(crate) fn numbers(xml: &str, name: &str) -> Option<Vec<f64>> {
    let open = format!("<{name}>");
    let Some(i) = xml.find(&open) else {
        return Some(vec![value(xml, name)?.parse().ok()?]);
    };
    let rest = &xml[i + open.len()..];
    let body = &rest[..rest.find(&format!("</{name}>"))?];
    if !body.contains("<rdf:li") {
        return Some(vec![value(xml, name)?.parse().ok()?]);
    }
    body.split("<rdf:li")
        .skip(1)
        .map(|item| {
            let text = item.split_once('>')?.1;
            text[..text.find('<')?].trim().parse().ok()
        })
        .collect()
}

/// An item of the `Container:Directory` of a packet (Google's container format).
pub(crate) struct ContainerItem<'a> {
    pub(crate) semantic: Option<&'a str>,
    pub(crate) length: u64,
    pub(crate) padding: u64,
}

/// Where the items that follow the primary picture lie in a file of `file_len` bytes, from the last
/// one backwards: `(semantic, start, len)`. The items are stored in directory order after the
/// primary picture and the last ends the file, so their places come from the end. Stops at the
/// first item that does not fit in the file (the ones already found are good).
pub(crate) fn items_after_primary(packet: &str, file_len: u64) -> Vec<(Option<&str>, u64, u64)> {
    let items: Vec<ContainerItem> = packet
        .split("<Container:Item")
        .skip(1)
        .map(|chunk| ContainerItem {
            semantic: value(chunk, "Item:Semantic"),
            length: number(chunk, "Item:Length"),
            padding: number(chunk, "Item:Padding"),
        })
        .collect();
    // Everything up to the primary picture is part of the file's head.
    let first_after = items
        .iter()
        .position(|i| i.semantic == Some("Primary"))
        .map_or(1, |at| at + 1);
    let mut found = Vec::new();
    let mut end = file_len;
    for item in items.get(first_after..).unwrap_or_default().iter().rev() {
        let Some(start) = end
            .checked_sub(item.padding)
            .and_then(|content_end| content_end.checked_sub(item.length))
        else {
            break;
        };
        found.push((item.semantic, start, item.length));
        end = start;
    }
    found
}

fn number(chunk: &str, name: &str) -> u64 {
    value(chunk, name).and_then(|v| v.parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_come_as_an_attribute_an_element_or_a_sequence() {
        let xml = "<d a:One=\"1.5\" a:Bad=\"x\"><a:Two>2</a:Two><a:Three><rdf:Seq><rdf:li>1</rdf:li>\
                   <rdf:li> 2.5 </rdf:li><rdf:li>3</rdf:li></rdf:Seq></a:Three><a:Cut><rdf:Seq>\
                   <rdf:li>1</a:Cut></d>";
        assert_eq!(numbers(xml, "a:One"), Some(vec![1.5]));
        assert_eq!(numbers(xml, "a:Two"), Some(vec![2.0]));
        assert_eq!(numbers(xml, "a:Three"), Some(vec![1.0, 2.5, 3.0]));
        assert_eq!(numbers(xml, "a:Bad"), None);
        assert_eq!(numbers(xml, "a:Cut"), None);
        assert_eq!(numbers(xml, "a:Missing"), None);
    }

    #[test]
    fn the_items_after_the_primary_are_placed_from_the_end_of_the_file() {
        let item = |semantic: &str, length: u64, padding: u64| {
            format!(
                "<Container:Item Item:Semantic=\"{semantic}\" Item:Length=\"{length}\" \
                 Item:Padding=\"{padding}\"/>"
            )
        };
        let xml = [
            item("Primary", 0, 0),
            item("GainMap", 100, 0),
            item("Video", 40, 8),
        ]
        .concat();
        let placed = items_after_primary(&xml, 1000);
        assert_eq!(
            placed,
            [(Some("Video"), 952, 40), (Some("GainMap"), 852, 100)]
        );
        // The items no longer fit: the ones that do are kept, the end of the file counting first.
        assert_eq!(items_after_primary(&xml, 120), [(Some("Video"), 72, 40)]);
        assert!(items_after_primary("<d/>", 10).is_empty());
    }
}
