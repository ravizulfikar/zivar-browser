use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=identity/app.manifest");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_file = out_dir.join("zivar_icon.rc");
    let res_obj = out_dir.join("zivar_icon.o");

    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let path = |p: PathBuf| p.to_string_lossy().replace('\\', "/");
    let icon = path(root.join("assets").join("icon.ico"));
    let manifest = path(root.join("identity").join("app.manifest"));
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = format!("{},0", version.replace('.', ","));
    // Task Manager shows FileDescription as the name of the app.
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
      VALUE "FileDescription", "Zivar Browser"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "zivar-browser"
      VALUE "OriginalFilename", "zivar-browser.exe"
      VALUE "ProductName", "Zivar Browser"
      VALUE "ProductVersion", "{version}"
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

    // Copy WebView2Loader.dll (x64) next to the compiled executable so double-click works
    if let Some(profile_dir) = out_dir.ancestors().nth(3) {
        let build_dir = profile_dir.join("build");
        if let Ok(entries) = std::fs::read_dir(&build_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with("webview2-com-sys") {
                    let candidates = [
                        entry.path().join("out").join("x64").join("WebView2Loader.dll"),
                    ];
                    for src in candidates {
                        if src.exists() {
                            let _ = std::fs::copy(&src, profile_dir.join("WebView2Loader.dll"));
                        }
                    }
                    if let Ok(sub) = std::fs::read_dir(entry.path()) {
                        for s in sub.flatten() {
                            let src = s.path().join("out").join("x64").join("WebView2Loader.dll");
                            if src.exists() {
                                let _ = std::fs::copy(&src, profile_dir.join("WebView2Loader.dll"));
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Links the app icon into the executable. A missing resource tool only costs the icon.
fn embed_icon(rc_file: &Path, res_obj: &Path) {
    // MSVC builds use the Windows SDK compiler. A windres found on PATH may be 32-bit
    // only, and its output makes the 64-bit linker fail with LNK1112.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        if let Err(e) = embed_resource::compile(rc_file, embed_resource::NONE).manifest_optional() {
            println!("cargo:warning=Icon not embedded: {e}");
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
