//! The XMP packet of a saved picture.

use crate::image::save::xmp::{Unsafe, for_new_picture};

const SIZE: (u32, u32) = (300, 200);

fn packet(description: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         {description}</rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
    )
}

fn described(attributes: &str, children: &str) -> String {
    packet(&format!(
        "<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmlns:tiff=\"http://ns.adobe.com/tiff/1.0/\" \
         xmlns:exif=\"http://ns.adobe.com/exif/1.0/\" \
         xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" \
         xmp:Rating=\"4\" {attributes}>{children}</rdf:Description>"
    ))
}

const KEYWORDS: &str = "<dc:subject><rdf:Bag><li xmlns=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">sunset &amp; sea</li></rdf:Bag></dc:subject>\
     <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">A title with &lt;marks&gt;</rdf:li></rdf:Alt></dc:title>";

#[test]
fn titles_keywords_and_ratings_stay() {
    let out = for_new_picture(&described("", KEYWORDS), SIZE).unwrap();
    for kept in [
        "xmp:Rating=\"4\"",
        "sunset &amp; sea",
        "A title with &lt;marks&gt;",
        "x-default",
    ] {
        assert!(out.contains(kept), "{kept} in {out}");
    }
    assert!(out.starts_with("<?xpacket begin="));
    assert!(out.ends_with("<?xpacket end=\"w\"?>"));
}

#[test]
fn the_orientation_and_sizes_are_new_in_the_attribute_form() {
    let out = for_new_picture(
        &described(
            "tiff:Orientation=\"6\" tiff:ImageWidth='4000' tiff:ImageLength=\"3000\" exif:PixelXDimension=\"4000\" exif:PixelYDimension=\"3000\"",
            "",
        ),
        SIZE,
    )
    .unwrap();
    for text in [
        "tiff:Orientation=\"1\"",
        "tiff:ImageWidth='300'",
        "tiff:ImageLength=\"200\"",
        "exif:PixelXDimension=\"300\"",
        "exif:PixelYDimension=\"200\"",
    ] {
        assert!(out.contains(text), "{text} in {out}");
    }
    assert!(!out.contains("\"6\"") && !out.contains("4000"));
}

#[test]
fn the_orientation_and_sizes_are_new_in_the_element_form() {
    let out = for_new_picture(
        &described(
            "",
            "<tiff:Orientation>8</tiff:Orientation><tiff:ImageWidth>10</tiff:ImageWidth>\
             <exif:PixelYDimension> 7 </exif:PixelYDimension>",
        ),
        SIZE,
    )
    .unwrap();
    assert!(
        out.contains("<tiff:Orientation>1</tiff:Orientation>"),
        "{out}"
    );
    assert!(out.contains("<tiff:ImageWidth>300</tiff:ImageWidth>"));
    assert!(out.contains("<exif:PixelYDimension>200</exif:PixelYDimension>"));
}

#[test]
fn an_element_form_that_is_not_one_text_drops_the_packet() {
    for shape in [
        "<tiff:Orientation/>",
        "<tiff:Orientation><b>6</b></tiff:Orientation>",
        "<tiff:Orientation></tiff:Orientation>",
    ] {
        assert_eq!(
            for_new_picture(&described("", shape), SIZE),
            Err(Unsafe),
            "{shape}"
        );
    }
}

#[test]
fn develop_settings_and_the_thumbnail_go_in_both_forms() {
    let out = for_new_picture(
        &described(
            "crs:Exposure2012=\"+0.50\" crs:Version=\"15.0\"",
            "<crs:ToneCurve><rdf:Seq><rdf:li>0, 0</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq></crs:ToneCurve>\
             <crs:Sharpness>40</crs:Sharpness><crs:Empty/>\
             <xmp:Thumbnails><rdf:Alt><rdf:li xmlns:xmpGImg=\"http://ns.adobe.com/xap/1.0/g/img/\" xmpGImg:image=\"AAAA\"/></rdf:Alt></xmp:Thumbnails>\
             <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">kept</rdf:li></rdf:Alt></dc:title>",
        ),
        SIZE,
    )
    .unwrap();
    for gone in [
        "Exposure2012",
        "crs:Version",
        "ToneCurve",
        "crs:Sharpness",
        "crs:Empty",
        "Thumbnails",
        "AAAA",
    ] {
        assert!(!out.contains(gone), "{gone} in {out}");
    }
    assert!(out.contains("kept") && out.contains("xmp:Rating=\"4\""));
    // The namespace declaration of an attribute that is gone is harmless and stays.
    assert!(out.contains("xmlns:crs="));
}

#[test]
fn what_would_be_false_in_a_new_file_drops_the_packet() {
    for (name, description) in [
        ("gain map", "hdrgm:Version=\"1.0\""),
        ("camera motion", "GCamera:MicroVideo=\"1\""),
        ("motion photo", "Camera:MotionPhoto=\"1\""),
        ("directory", "Container:Directory=\"x\""),
        ("extended", "xmpNote:HasExtendedXMP=\"ABC\""),
        ("apple", "HDRGainMap:HDRGainMapVersion=\"65536\""),
        ("case", "HDRGM:version=\"1\""),
    ] {
        let packet = described(description, "");
        assert_eq!(for_new_picture(&packet, SIZE), Err(Unsafe), "{name}");
    }
    let in_an_element = described("", "<Container:Item/>");
    assert_eq!(for_new_picture(&in_an_element, SIZE), Err(Unsafe));
}

#[test]
fn a_namespace_under_another_prefix_drops_the_packet() {
    let moved =
        packet("<rdf:Description xmlns:t=\"http://ns.adobe.com/tiff/1.0/\" t:Orientation=\"6\"/>");
    assert_eq!(for_new_picture(&moved, SIZE), Err(Unsafe));
    let default = packet("<rdf:Description xmlns=\"http://ns.adobe.com/tiff/1.0/\"/>");
    assert_eq!(for_new_picture(&default, SIZE), Err(Unsafe));
    let reused = packet("<rdf:Description xmlns:tiff=\"urn:other\"/>");
    assert_eq!(for_new_picture(&reused, SIZE), Err(Unsafe));
}

#[test]
fn packets_that_are_not_well_formed_are_dropped() {
    let good = described("", KEYWORDS);
    assert!(for_new_picture(&good, SIZE).is_ok());
    for (name, bad) in [
        ("unclosed", good.replace("</dc:title>", "")),
        ("crossed", good.replace("</dc:subject>", "</dc:title>")),
        ("two roots", format!("{good}<a/>")),
        ("text outside", format!("{good}tail")),
        (
            "bare ampersand",
            good.replace("sunset &amp; sea", "sunset & sea"),
        ),
        ("custom entity", good.replace("&amp;", "&custom;")),
        ("doctype", format!("<!DOCTYPE x [<!ENTITY a \"b\">]>{good}")),
        ("cdata", good.replace("sunset", "<![CDATA[sunset]]>")),
        (
            "duplicate attribute",
            good.replace("xmp:Rating=\"4\"", "xmp:Rating=\"4\" xmp:Rating=\"5\""),
        ),
        (
            "lt in value",
            good.replace("xmp:Rating=\"4\"", "xmp:Rating=\"<4\""),
        ),
        (
            "no quotes",
            good.replace("xmp:Rating=\"4\"", "xmp:Rating=4"),
        ),
        ("control character", good.replace("sunset", "sun\u{1}set")),
        ("comment cut", format!("{good}<!-- x")),
        ("empty", String::new()),
        ("text only", "hello".into()),
        ("cdata end in text", good.replace("sunset", "a]]>b")),
    ] {
        assert_eq!(for_new_picture(&bad, SIZE), Err(Unsafe), "{name}");
    }
}

#[test]
fn a_greater_than_in_a_value_does_not_end_the_tag() {
    let out = for_new_picture(
        &described("dc:note=\"a > b\" tiff:Orientation=\"3\"", ""),
        SIZE,
    )
    .unwrap();
    assert!(
        out.contains("dc:note=\"a > b\"") && out.contains("tiff:Orientation=\"1\""),
        "{out}"
    );
}

#[test]
fn padding_is_not_kept_and_hostile_depth_is_refused() {
    let padded = format!("{}{}", described("", KEYWORDS), " ".repeat(2000));
    let out = for_new_picture(
        &padded.replace(
            "<?xpacket end",
            &format!("{}<?xpacket end", " ".repeat(2000)),
        ),
        SIZE,
    )
    .unwrap();
    assert!(out.len() < padded.len() / 2 + 2000, "{}", out.len());
    let deep = format!("{}{}", "<a>".repeat(1000), "</a>".repeat(1000));
    assert_eq!(for_new_picture(&deep, SIZE), Err(Unsafe));
    let wide = format!("<a>{}</a>", "<b/>".repeat(200_000));
    assert_eq!(for_new_picture(&wide, SIZE), Err(Unsafe));
    assert_eq!(for_new_picture(&"x".repeat(2 << 20), SIZE), Err(Unsafe));
}

#[test]
fn no_cut_or_changed_packet_panics_and_every_result_is_well_formed() {
    let good = described(
        "tiff:Orientation=\"6\" crs:Exposure2012=\"+1\"",
        "<tiff:ImageWidth>9</tiff:ImageWidth><crs:Tone><rdf:Seq><rdf:li>1</rdf:li></rdf:Seq></crs:Tone>",
    );
    let chars: Vec<char> = good.chars().collect();
    for cut in 0..chars.len() {
        let prefix: String = chars[..cut].iter().collect();
        let _ = for_new_picture(&prefix, SIZE);
        for replacement in ['<', '>', '"', '&', '/', ' '] {
            let mut changed = chars.clone();
            changed[cut] = replacement;
            let text: String = changed.into_iter().collect();
            if let Ok(out) = for_new_picture(&text, SIZE) {
                // Whatever comes out passes again.
                assert!(for_new_picture(&out, SIZE).is_ok(), "{out}");
            }
        }
    }
}
