//! Embeds Windows resources and stages libmpv and its licences.

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=lanterna.rc");
    println!("cargo:rerun-if-changed=lanterna.manifest");
    println!("cargo:rerun-if-changed=assets/lanterna.ico");
    println!("cargo:rerun-if-changed=assets/file-video.ico");
    println!("cargo:rerun-if-changed=assets/file-audio.ico");
    println!("cargo:rerun-if-changed=assets/file-video-360.ico");
    let rc = write_version_rc();
    embed_resource::compile(rc, embed_resource::NONE)
        .manifest_required()
        .unwrap();
    copy_libmpv();
    copy_licences();
}

/// Copies `vendor/libmpv/libmpv-2.dll`, FFmpeg's DLLs (`avcodec-N.dll`, ...) and `ffmpeg.exe` into `target/<profile>/`,
/// the layout the installer produces (libmpv loads the FFmpeg DLLs from the executable's folder).
fn copy_libmpv() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let src = manifest.join("../vendor/libmpv/libmpv-2.dll");
    println!("cargo:rerun-if-changed={}", src.display());
    if !src.is_file() {
        println!(
            "cargo:warning=libmpv-2.dll not found at {}; the player will not start",
            src.display()
        );
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    // OUT_DIR = target/<profile>/build/<package>-<hash>/out
    let Some(profile_dir) = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|p| p.parent())
    else {
        println!(
            "cargo:warning=cannot locate the target directory from {}",
            out.display()
        );
        return;
    };
    copy_if_changed(&src, &profile_dir.join("libmpv-2.dll"));
    // The other binaries of the libmpv build: FFmpeg's DLLs and the ffmpeg program.
    let Ok(entries) = fs::read_dir(src.parent().expect("vendor/libmpv")) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_ffmpeg_dll = name.ends_with(".dll")
            && [
                "avcodec-",
                "avformat-",
                "avutil-",
                "avfilter-",
                "swscale-",
                "swresample-",
            ]
            .iter()
            .any(|p| name.starts_with(p));
        if is_ffmpeg_dll || name == "ffmpeg.exe" {
            println!("cargo:rerun-if-changed={}", entry.path().display());
            copy_if_changed(&entry.path(), &profile_dir.join(entry.file_name()));
        }
    }
}

fn copy_if_changed(src: &std::path::Path, dst: &std::path::Path) {
    let up_to_date = match (fs::metadata(dst), fs::metadata(src)) {
        (Ok(a), Ok(b)) => a.len() == b.len() && a.modified().ok() >= b.modified().ok(),
        _ => false,
    };
    if !up_to_date && let Err(e) = fs::copy(src, dst) {
        println!(
            "cargo:warning=cannot copy {} to {}: {e}",
            src.display(),
            dst.display()
        );
    }
}

/// Copies `vendor/libmpv/licenses/`, the icon licence and `windows/installer/THIRD-PARTY-NOTICES.txt`
/// next to the executable, the layout the installer produces, so the About panel finds them in
/// development builds too.
fn copy_licences() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let licences = manifest.join("../vendor/libmpv/licenses");
    let icon_licence = manifest.join("../shared/icons/material/LICENSE");
    let notices = manifest.join("installer/THIRD-PARTY-NOTICES.txt");
    println!("cargo:rerun-if-changed={}", licences.display());
    println!("cargo:rerun-if-changed={}", icon_licence.display());
    println!("cargo:rerun-if-changed={}", notices.display());
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let Some(profile_dir) = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|p| p.parent())
    else {
        return;
    };
    let dst_licences = profile_dir.join("licenses");
    if licences.is_dir()
        && let Err(e) = copy_dir(&licences, &dst_licences)
    {
        println!(
            "cargo:warning=cannot copy the licences to {}: {e}",
            profile_dir.display()
        );
    }
    if icon_licence.is_file() {
        let _ = fs::create_dir_all(&dst_licences);
        if let Err(e) = fs::copy(
            &icon_licence,
            dst_licences.join("Material-Symbols-Apache-2.0.txt"),
        ) {
            println!(
                "cargo:warning=cannot copy the icon licence to {}: {e}",
                dst_licences.display()
            );
        }
    }
    if notices.is_file()
        && let Err(e) = fs::copy(&notices, profile_dir.join("THIRD-PARTY-NOTICES.txt"))
    {
        println!(
            "cargo:warning=cannot copy THIRD-PARTY-NOTICES.txt to {}: {e}",
            profile_dir.display()
        );
    }
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// Writes the resource script compiled into the exe: the static `lanterna.rc` (manifest, icon) plus a
/// VERSIONINFO built from the package version, so Explorer shows the same version the installer uses.
fn write_version_rc() -> PathBuf {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut nums = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let (a, b, c) = (
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
        nums.next().unwrap_or(0),
    );
    let base = fs::read_to_string(manifest.join("lanterna.rc")).expect("lanterna.rc");
    let dir = manifest.to_string_lossy().replace('\\', "/");
    let base = base.replace(
        "\"lanterna.manifest\"",
        &format!("\"{dir}/lanterna.manifest\""),
    );
    let base = base.replace(
        "\"assets/lanterna.ico\"",
        &format!("\"{dir}/assets/lanterna.ico\""),
    );
    let base = ["file-video", "file-audio", "file-video-360"]
        .iter()
        .fold(base, |text, name| {
            text.replace(
                &format!("\"assets/{name}.ico\""),
                &format!("\"{dir}/assets/{name}.ico\""),
            )
        });
    let text = format!(
        r#"{base}
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x4
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Lanterna"
      VALUE "FileDescription", "Lanterna video player"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "lanterna"
      VALUE "OriginalFilename", "lanterna.exe"
      VALUE "ProductName", "Lanterna"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("lanterna_generated.rc");
    fs::write(&out, text).expect("write generated rc");
    out
}
