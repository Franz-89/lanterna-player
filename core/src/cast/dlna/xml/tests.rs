use super::*;

#[test]
fn escape_roundtrip() {
    let s = "a & b < c > \"d\" 'e'";
    assert_eq!(
        escape(s),
        "a &amp; b &lt; c &gt; &quot;d&quot; &apos;e&apos;"
    );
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
    assert_eq!(
        kids.iter().map(|k| k.0).collect::<Vec<_>>(),
        vec!["s", "s", "e"]
    );
}

#[test]
fn cdata_and_quoted_gt() {
    let xml = r#"<a x="1>2"><b><![CDATA[<x>&]]></b></a>"#;
    assert_eq!(text(xml, "b").as_deref(), Some("<x>&"));
    assert!(first(xml, "a").is_some());
}

#[test]
fn escape_drops_control_characters_xml_cannot_carry() {
    assert_eq!(escape("a\u{0}b\u{8}c\u{b}d\u{1f}e"), "abcde");
    assert_eq!(escape("tab\tnl\ncr\r"), "tab\tnl\ncr\r");
    assert_eq!(escape("caff\u{e8}"), "caff\u{e8}");
}
