//! Gives the program for Windows its icon and its version. The manifest is GPUI's.

fn main() {
    println!("cargo::rerun-if-changed=../bundle/icon.ico");
    #[cfg(windows)]
    embed();
}

#[cfg(windows)]
fn embed() {
    let folder = std::env::var("CARGO_MANIFEST_DIR").expect("cargo names the folder").replace('\\', "/");
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo names the version");
    let numbers = version.replace('.', ",");
    let resources = format!(
        r#"1 ICON "{folder}/../bundle/icon.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "muxboard"
      VALUE "ProductName", "muxboard"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "muxboard-app.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let file = std::path::Path::new(&std::env::var("OUT_DIR").expect("cargo names the folder")).join("app.rc");
    std::fs::write(&file, resources).expect("write the resources");
    embed_resource::compile_for(&file, ["muxboard-app"], embed_resource::NONE).manifest_required().expect("compile the resources");
}
