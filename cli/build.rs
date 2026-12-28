//! Gives the Windows program its manifest, icon and version, as the other programs have.
//! On the other systems there is nothing to do.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    windows_resources();
}

#[cfg(windows)]
fn windows_resources() {
    use std::env;
    use std::path::PathBuf;

    println!("cargo:rerun-if-changed=lanterna-cli.manifest");
    println!("cargo:rerun-if-changed=../windows/assets/lanterna.ico");
    let var = |name: &str| env::var(name).expect(name);
    let dir = var("CARGO_MANIFEST_DIR").replace('\\', "/");
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!(
        "{},{},{},0",
        var("CARGO_PKG_VERSION_MAJOR"),
        var("CARGO_PKG_VERSION_MINOR"),
        var("CARGO_PKG_VERSION_PATCH")
    );
    // Type 24 is the application manifest.
    let text = format!(
        r#"1 24 "{dir}/lanterna-cli.manifest"
1 ICON "{dir}/../windows/assets/lanterna.ico"

1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x4
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Lanterna"
      VALUE "FileDescription", "Lanterna command line"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "lanterna-cli"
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
    let rc = PathBuf::from(var("OUT_DIR")).join("lanterna_cli.rc");
    std::fs::write(&rc, text).expect("write the resource script");
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_required()
        .expect("compile the resources");
}
