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
