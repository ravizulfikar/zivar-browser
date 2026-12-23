use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    println!("cargo:rerun-if-changed=setup.manifest");
    println!("cargo:rerun-if-changed=../target/release/zivar-browser.exe");
    println!("cargo:rerun-if-changed=../target/release/WebView2Loader.dll");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_file = out_dir.join("setup.rc");
    let res_obj = out_dir.join("setup.o");

    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let path = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let icon = path(root.join("..").join("assets").join("icon.ico"));
    let manifest = path(root.join("setup.manifest"));
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = format!("{},0", version.replace('.', ","));
    let _ = std::fs::write(
        &rc_file,
        format!(
            r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Zivar (zivar.my.id)"
      VALUE "FileDescription", "Zivar Browser Setup"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Zivar Browser"
      VALUE "ProductVersion", "{version}"
      VALUE "Comments", "https://zivar.my.id"
      VALUE "OriginalFilename", "ZivarBrowserSetup.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
        ),
    );

    embed_icon(&rc_file, &res_obj);
}

/// Links the icon, manifest and version details into the executable. A missing resource
/// tool only costs those.
fn embed_icon(rc_file: &Path, res_obj: &Path) {
    // MSVC builds use the Windows SDK compiler. A windres found on PATH may be 32-bit
    // only, and its output makes the 64-bit linker fail with LNK1112.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        if let Err(e) = embed_resource::compile(rc_file, embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=Resources not embedded: {e}");
        }
        return;
    }

    let winlibs_windres = PathBuf::from(
        r"C:\Users\User\AppData\Local\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin\windres.exe",
    );
    let windres_bin = if winlibs_windres.exists() {
        winlibs_windres
    } else {
        PathBuf::from("windres")
    };

    let mut windres = Command::new(&windres_bin);
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        windres.arg("--target=pe-x86-64");
    }
    let status = windres
        .arg(rc_file)
        .args(["-O", "coff", "-o"])
        .arg(res_obj)
        .status();

    if let Ok(s) = status {
        if s.success() {
            println!("cargo:rustc-link-arg-bins={}", res_obj.display());
        }
    }
}
