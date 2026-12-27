//! The XMP packet of a saved picture.

use crate::image::save::xmp::{
    Unsafe, for_new_picture, for_same_geometry, has_places, scaled, without_subject,
};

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

const REGIONS: &str = "<mwg-rs:Regions rdf:parseType=\"Resource\"><mwg-rs:RegionList><rdf:Bag><rdf:li>\
     <rdf:Description mwg-rs:Name=\"Ada\"/></rdf:li></rdf:Bag></mwg-rs:RegionList></mwg-rs:Regions>\
     <MP:RegionInfo><MPRI:Regions>x</MPRI:Regions></MP:RegionInfo>\
     <Iptc4xmpExt:ImageRegion><rdf:Bag><rdf:li>y</rdf:li></rdf:Bag></Iptc4xmpExt:ImageRegion>";

const PLACES: &str = "xmlns:mwg-rs=\"http://www.metadataworkinggroup.com/schemas/regions/\" \
     xmlns:MP=\"http://ns.microsoft.com/photo/1.2/\" \
     xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" \
     xmlns:GPano=\"http://ns.google.com/photos/1.0/panorama/\" \
     GPano:ProjectionType=\"equirectangular\" GPano:FullPanoWidthPixels=\"8000\"";

#[test]
fn regions_and_the_panorama_go_when_the_geometry_changes_and_stay_when_it_does_not() {
    let packet = described(PLACES, &format!("{REGIONS}{KEYWORDS}"));
    assert!(has_places(&packet));
    let out = for_new_picture(&packet, SIZE).unwrap();
    for gone in [
        "mwg-rs:Regions",
        "RegionInfo",
        "ImageRegion",
        "GPano:",
        "Ada",
    ] {
        assert!(!out.contains(gone), "{gone} in {out}");
    }
    assert!(out.contains("sunset &amp; sea") && out.contains("xmp:Rating"));
    let same = for_same_geometry(&packet, SIZE).unwrap();
    for stays in [
        "mwg-rs:Regions",
        "RegionInfo",
        "ImageRegion",
        "GPano:FullPanoWidthPixels",
        "Ada",
    ] {
        assert!(same.contains(stays), "{stays} in {same}");
    }
    assert!(!has_places(&described("", KEYWORDS)));
}

#[test]
fn a_prefix_of_the_places_bound_to_another_namespace_is_not_trusted() {
    let packet = described(
        "xmlns:GPano=\"http://example.com/other/\" GPano:ProjectionType=\"x\"",
        "",
    );
    assert_eq!(for_new_picture(&packet, SIZE), Err(Unsafe));
}

#[test]
fn a_tag_with_a_thousand_attributes_is_not_trusted() {
    let many: String = (0..1000).map(|i| format!(" a{i}=\"x\"")).collect();
    assert_eq!(for_new_picture(&described(&many, ""), SIZE), Err(Unsafe));
    let some: String = (0..100).map(|i| format!(" a{i}=\"x\"")).collect();
    assert!(for_new_picture(&described(&some, ""), SIZE).is_ok());
}

#[test]
fn what_is_in_pixels_follows_a_picture_made_smaller() {
    let whole = described(
        "xmlns:GPano=\"http://ns.google.com/photos/1.0/panorama/\" \
         xmlns:mwg-rs=\"http://www.metadataworkinggroup.com/schemas/regions/\" \
         xmlns:stDim=\"http://ns.adobe.com/xap/1.0/sType/Dimensions#\" \
         GPano:FullPanoWidthPixels=\"8000\" GPano:CroppedAreaTopPixels=\"100\" \
         GPano:PoseHeadingDegrees=\"90\"",
        "<GPano:CroppedAreaImageHeightPixels>3000</GPano:CroppedAreaImageHeightPixels>\
         <mwg-rs:Regions><mwg-rs:AppliedToDimensions stDim:w=\"4000\" stDim:h=\"3000\" \
         stDim:unit=\"pixel\"/><mwg-rs:Area>0.25</mwg-rs:Area></mwg-rs:Regions>",
    );
    let (out, left_out) = scaled(&whole, (4000, 3000), (1000, 750)).unwrap();
    assert!(!left_out);
    for said in [
        "GPano:FullPanoWidthPixels=\"2000\"",
        "GPano:CroppedAreaTopPixels=\"25\"",
        "GPano:PoseHeadingDegrees=\"90\"",
        ">750</GPano:CroppedAreaImageHeightPixels>",
        "stDim:w=\"1000\" stDim:h=\"750\"",
        "<mwg-rs:Area>0.25</mwg-rs:Area>",
    ] {
        assert!(out.contains(said), "{said} in {out}");
    }
}

#[test]
fn a_region_given_in_pixels_is_taken_out_and_told() {
    let whole = described(
        "xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\"",
        "<Iptc4xmpExt:ImageRegion><Iptc4xmpExt:rbUnit>pixel</Iptc4xmpExt:rbUnit>\
         </Iptc4xmpExt:ImageRegion>",
    );
    let (out, left_out) = scaled(&whole, (4000, 3000), (1000, 750)).unwrap();
    assert!(left_out);
    assert!(!out.contains("ImageRegion"), "{out}");
    assert!(out.contains("xmp:Rating=\"4\""));
}

#[test]
fn the_subject_told_in_pixels_follows_a_picture_made_smaller() {
    let whole = described(
        "exif:SubjectLocation=\"301 200\"",
        "<exif:SubjectArea><rdf:Seq><rdf:li>300</rdf:li><rdf:li>200</rdf:li>\
         <rdf:li>40</rdf:li><rdf:li>30</rdf:li></rdf:Seq></exif:SubjectArea>",
    );
    let (out, left_out) = scaled(&whole, (400, 300), (200, 150)).unwrap();
    assert!(!left_out);
    for said in [
        "exif:SubjectLocation=\"151 100\"",
        "<rdf:li>150</rdf:li><rdf:li>100</rdf:li>",
        "<rdf:li>20</rdf:li><rdf:li>15</rdf:li>",
    ] {
        assert!(out.contains(said), "{said} in {out}");
    }
}

#[test]
fn a_turned_picture_made_smaller_loses_the_place_of_the_subject() {
    let whole = described(
        "exif:SubjectLocation=\"301 200\"",
        "<exif:SubjectArea><rdf:Seq><rdf:li>300</rdf:li></rdf:Seq></exif:SubjectArea>",
    );
    let out = without_subject(&whole).unwrap();
    assert!(!out.contains("Subject"), "{out}");
    assert!(out.contains("xmp:Rating=\"4\""));
}
