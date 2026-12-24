//! Embeds Windows resources, stages libmpv and its licences, and compiles the 3D model shader.

use std::path::PathBuf;
use std::{env, fs};

#[path = "../shared/build/model_shader.rs"]
#[allow(
    dead_code,
    reason = "the GLSL half of the generator is only used by core's build script"
)]
mod model_shader;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=lanterna.rc");
    println!("cargo:rerun-if-changed=lanterna.manifest");
    println!("cargo:rerun-if-changed=assets/lanterna.ico");
    println!("cargo:rerun-if-changed=assets/file-video.ico");
    println!("cargo:rerun-if-changed=assets/file-audio.ico");
    println!("cargo:rerun-if-changed=assets/file-video-360.ico");
    println!("cargo:rerun-if-changed=assets/file-image.ico");
    println!("cargo:rerun-if-changed=assets/file-model.ico");
    println!("cargo:rerun-if-changed=assets/file-image-360.ico");
    println!("cargo:rerun-if-changed=../core/shaders/model.wgsl");
    println!("cargo:rerun-if-changed=../shared/build/model_shader.rs");
    let rc = write_version_rc();
    embed_resource::compile(rc, embed_resource::NONE)
        .manifest_required()
        .unwrap();
    copy_libmpv();
    copy_licences();
    compile_model_shaders();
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
    // Every icon of the script, whatever its name: a list here would be forgotten for the next one.
    let base = base
        .split('"')
        .enumerate()
        .map(|(i, part)| match part.strip_prefix("assets/") {
            Some(name) if i % 2 == 1 && name.ends_with(".ico") => format!("{dir}/{part}"),
            _ => part.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\"");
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

// ------------------------------------------------------------------------------------------------
// The 3D model shader. The HLSL comes from the one WGSL source (`shared/build/model_shader.rs`) and
// is compiled to bytecode here, so the first model opens without compiling anything at run time.

#[link(name = "d3dcompiler_47", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3DCompile(
        src: *const u8,
        src_len: usize,
        source_name: *const u8,
        defines: *const u8,
        include: *const u8,
        entry: *const u8,
        target: *const u8,
        flags1: u32,
        flags2: u32,
        code: *mut *mut Blob,
        errors: *mut *mut Blob,
    ) -> i32;
}

/// An `ID3DBlob`: an `IUnknown` with the size and the address of its bytes.
#[repr(C)]
struct Blob {
    vtable: *const BlobVtable,
}

#[repr(C)]
struct BlobVtable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut Blob) -> u32,
    get_buffer_pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
    get_buffer_size: unsafe extern "system" fn(*mut Blob) -> usize,
}

impl Blob {
    /// The bytes of the blob, copied; the blob is released.
    ///
    /// # Safety
    /// `blob` is a live blob returned by `D3DCompile`.
    unsafe fn take(blob: *mut Blob) -> Vec<u8> {
        // SAFETY: the vtable of a live `ID3DBlob` has these entries in this order.
        unsafe {
            let vtable = &*(*blob).vtable;
            let bytes = std::slice::from_raw_parts(
                (vtable.get_buffer_pointer)(blob),
                (vtable.get_buffer_size)(blob),
            )
            .to_vec();
            (vtable.release)(blob);
            bytes
        }
    }
}

const D3DCOMPILE_ENABLE_STRICTNESS: u32 = 1 << 11;
const D3DCOMPILE_OPTIMIZATION_LEVEL3: u32 = 1 << 15;
const D3DCOMPILE_WARNINGS_ARE_ERRORS: u32 = 1 << 18;

/// Compiles one entry point of `hlsl`; a warning is an error. The failure message is the compiler's.
fn compile_hlsl(hlsl: &str, entry: &str, target: &str) -> Result<Vec<u8>, String> {
    let entry_c = format!("{entry}\0");
    let target_c = format!("{target}\0");
    let mut code: *mut Blob = std::ptr::null_mut();
    let mut errors: *mut Blob = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the call; the blobs are taken exactly once.
    let (hr, code, errors) = unsafe {
        let hr = D3DCompile(
            hlsl.as_ptr(),
            hlsl.len(),
            c"model.hlsl".as_ptr().cast(),
            std::ptr::null(),
            std::ptr::null(),
            entry_c.as_ptr(),
            target_c.as_ptr(),
            D3DCOMPILE_ENABLE_STRICTNESS
                | D3DCOMPILE_OPTIMIZATION_LEVEL3
                | D3DCOMPILE_WARNINGS_ARE_ERRORS,
            0,
            &mut code,
            &mut errors,
        );
        let errors = (!errors.is_null()).then(|| Blob::take(errors));
        let code = (!code.is_null()).then(|| Blob::take(code));
        (hr, code, errors)
    };
    match (hr, code) {
        (hr, Some(code)) if hr >= 0 => Ok(code),
        (hr, _) => Err(format!(
            "D3DCompile {entry} ({target}) failed with 0x{:08X}:\n{}",
            hr as u32,
            errors.map_or_else(String::new, |e| String::from_utf8_lossy(&e).into_owned())
        )),
    }
}

fn compile_model_shaders() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let source = fs::read_to_string(manifest.join("../core/shaders/model.wgsl"))
        .expect("read core/shaders/model.wgsl");
    let hlsl = match model_shader::generate(&source) {
        Ok(shaders) => shaders.hlsl,
        Err(message) => {
            eprintln!("\nerror: the 3D model shader does not translate\n\n{message}\n");
            std::process::exit(1);
        }
    };
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    for (entry, target, file) in [
        (model_shader::VERTEX_ENTRY, "vs_5_0", "model_vs.dxbc"),
        (model_shader::FRAGMENT_ENTRY, "ps_5_0", "model_ps.dxbc"),
        (model_shader::POINT_VERTEX_ENTRY, "vs_5_0", "points_vs.dxbc"),
        (
            model_shader::POINT_FRAGMENT_ENTRY,
            "ps_5_0",
            "points_ps.dxbc",
        ),
    ] {
        match compile_hlsl(&hlsl, entry, target) {
            Ok(bytes) => fs::write(out.join(file), bytes).expect("write the shader bytecode"),
            Err(message) => {
                eprintln!("\nerror: the 3D model shader does not compile\n\n{message}\n");
                std::process::exit(1);
            }
        }
    }
}
