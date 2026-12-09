use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_obj = out_dir.join("zivar_icon.o");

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
            "assets/app.rc",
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
