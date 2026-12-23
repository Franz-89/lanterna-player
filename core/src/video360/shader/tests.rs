use super::{GL, GL_WITH_FLIP, GLES_WITH_FLIP, MPV};
use std::path::Path;

/// Runs `glslangValidator` (the Khronos reference GLSL front end) on `source` as a fragment shader.
/// `None` when it is not installed.
fn validate(name: &str, source: &str, dir: &Path) -> Option<Result<(), String>> {
    let file = dir.join(format!("{name}.frag"));
    std::fs::write(&file, source).unwrap();
    match std::process::Command::new("glslangValidator")
        .arg(&file)
        .output()
    {
        Ok(out) if out.status.success() => Some(Ok(())),
        Ok(out) => Some(Err(String::from_utf8_lossy(&out.stdout).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(Err(e.to_string())),
    }
}

/// The mpv user shader as libplacebo would hand it to the driver: every `//!PARAM` becomes a
/// uniform and the names of the frame and the target are declared.
fn mpv_as_fragment_shader() -> String {
    let mut out = String::from(
        "#version 150\n\
         uniform sampler2D HOOKED_raw;\n\
         uniform vec2 HOOKED_size;\n\
         uniform vec2 target_size;\n\
         in vec2 HOOKED_pos;\n\
         out vec4 fragColor;\n\
         #define HOOKED_tex(pos) texture(HOOKED_raw, pos)\n",
    );
    let lines: Vec<&str> = MPV.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = line.strip_prefix("//!PARAM ") {
            let ty = lines[i..]
                .iter()
                .find_map(|l| l.strip_prefix("//!TYPE DYNAMIC "))
                .expect("a type");
            out.push_str(&format!("uniform {ty} {};\n", name.trim()));
        }
    }
    // The value line after the options of a parameter is its default, not code.
    for line in MPV.lines().filter(|l| l.trim().parse::<f64>().is_err()) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("\nvoid main() { fragColor = hook(); }\n");
    out
}

/// Every target's text must compile; a slip in the text otherwise only shows at run time, as a 360
/// video drawn flat. The text is the same on every platform: the macOS and Linux jobs of CI install
/// `glslang` and must run the check; on Windows and locally it is skipped when the tool is absent.
#[test]
fn every_target_is_valid_glsl() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("gl", GL.to_owned()),
        ("gl_flip", GL_WITH_FLIP.to_owned()),
        ("gles_flip", GLES_WITH_FLIP.to_owned()),
        ("mpv", mpv_as_fragment_shader()),
    ] {
        match validate(name, &source, dir.path()) {
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{name} shader does not compile:\n{e}"),
            None if std::env::var_os("CI").is_some() && !cfg!(windows) => {
                panic!("glslangValidator is not installed (CI must have it)")
            }
            None => {
                eprintln!("glslangValidator not installed: shader check skipped");
                return;
            }
        }
    }
}

/// The projection maths is one text: every target contains it whole, in the same place.
#[test]
fn every_target_carries_the_same_projection_maths() {
    let body = include_str!("../../../shaders/sphere.glsl");
    for (name, source) in [
        ("mpv", MPV),
        ("gl", GL),
        ("gl_flip", GL_WITH_FLIP),
        ("gles_flip", GLES_WITH_FLIP),
    ] {
        assert!(source.contains(body), "{name} lacks the shared text");
    }
}

/// The uniforms the apps upload are exactly these, whatever the target.
#[test]
fn the_host_targets_declare_the_documented_uniforms() {
    let declared = |source: &str| -> Vec<String> {
        source
            .lines()
            .filter_map(|l| l.strip_prefix("uniform "))
            .flat_map(|rest| {
                rest.trim_end_matches(';')
                    .split_once(' ')
                    .map(|(_, names)| names.split(',').map(|n| n.trim().to_owned()).collect())
                    .unwrap_or_else(Vec::new)
            })
            .collect()
    };
    let documented = [
        "uTex", "uSize", "uTarget", "uYaw", "uPitch", "uRoll", "uFov", "uCovH", "uCovV", "uOffH",
        "uOffV", "uStereo", "uMode", "uL1Geo", "uL2Geo", "uL1Rot", "uL2Rot", "uL1Ka", "uL2Ka",
        "uL1K5", "uL2K5", "uLv0", "uLv1", "uLv2", "uEac",
    ];
    assert_eq!(declared(GL), documented);
    let mut with_flip = documented.to_vec();
    with_flip.push("uFlip");
    for source in [GL_WITH_FLIP, GLES_WITH_FLIP] {
        let mut got = declared(source);
        got.sort();
        with_flip.sort();
        assert_eq!(got, with_flip);
    }
}

/// The cubemap layout of the mpv target is the GoPro MAX strip the geometry module describes.
#[test]
fn the_mpv_cubemap_layout_matches_the_gopro_geometry() {
    let l = crate::video360::gopro::geometry::EacLayout::max_5k();
    let expected = format!(
        "#define uEac vec4(HOOKED_size.y - {:.1}, {:.1}, {:.1}, HOOKED_size.y)",
        f64::from(l.margin * 2),
        f64::from(l.margin),
        f64::from(l.overlap)
    );
    assert!(MPV.contains(&expected), "{expected}");
}
