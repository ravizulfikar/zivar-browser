use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../assets/app.rc");
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    println!("cargo:rerun-if-changed=../target/release/zivar-browser.exe");
    println!("cargo:rerun-if-changed=../target/release/WebView2Loader.dll");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_file = out_dir.join("setup_icon.rc");
    let res_obj = out_dir.join("setup_icon.o");

    let ico_abs = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("..")
        .join("assets")
        .join("icon.ico");
    let ico_escaped = ico_abs.to_string_lossy().replace('\\', "/");
    let _ = std::fs::write(&rc_file, format!("1 ICON \"{ico_escaped}\"\n"));

    let winlibs_windres = PathBuf::from(
        r"C:\Users\User\AppData\Local\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin\windres.exe",
    );
    let windres_bin = if winlibs_windres.exists() {
        winlibs_windres
    } else {
        PathBuf::from("windres")
    };

    let status = Command::new(&windres_bin)
        .args([
            &rc_file.to_string_lossy(),
            "-O",
            "coff",
            "-o",
            &res_obj.to_string_lossy(),
        ])
        .status();

    if let Ok(s) = status {
        if s.success() {
            println!("cargo:rustc-link-arg-bins={}", res_obj.display());
        }
    }
}
