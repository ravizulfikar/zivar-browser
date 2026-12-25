//! Registers Zivar as a Windows package, so that Task Manager shows the browser and its
//! WebView2 processes as one program. Zivar works the same without it.

use std::fs;
use std::io;
use std::path::Path;

use crate::setup::{VERSION, hidden, write_file};

static MANIFEST: &str = include_str!("../../identity/AppxManifest.xml");
static LOGOS: [(&str, &[u8]); 3] = [
    ("logo44.png", include_bytes!("../../identity/logo44.png")),
    ("logo50.png", include_bytes!("../../identity/logo50.png")),
    ("logo150.png", include_bytes!("../../identity/logo150.png")),
];
/// The app ID that the package gives to the windows of Zivar. Windows derives the middle part
/// from the publisher in the manifest, so it changes together with that.
pub const APP_ID: &str = "Zivar.Browser_183bee6fqxqky!App";
const FOLDER: &str = "identity";
const MANIFEST_NAME: &str = "AppxManifest.xml";

/// Windows accepts a package without a certificate only in Developer Mode. Elsewhere this
/// is an error and the WebView2 processes keep their own group.
pub fn add(install_dir: &Path) -> io::Result<()> {
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        Get-AppxPackage Zivar.Browser | Remove-AppxPackage; \
        $key = 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AppModelUnlock'; \
        $mode = Get-ItemProperty $key -ErrorAction SilentlyContinue; \
        if ($mode.AllowDevelopmentWithoutDevLicense -ne 1) { exit 1 }; \
        Add-AppxPackage -Register $env:ZIVAR_MANIFEST -ExternalLocation $env:ZIVAR_DIR";
    let folder = install_dir.join(FOLDER);
    let manifest = folder.join(MANIFEST_NAME);
    fs::create_dir_all(&folder)?;
    write_file(&manifest, MANIFEST.replace("{VERSION}", VERSION).as_bytes())?;
    // Task Manager looks for the logos next to the program, not next to the manifest.
    for (name, data) in LOGOS {
        write_file(&folder.join(name), data)?;
        write_file(&install_dir.join(name), data)?;
    }
    let status = hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("ZIVAR_MANIFEST", &manifest)
        .env("ZIVAR_DIR", install_dir)
        .status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other("package not registered")) }
}

/// Must run before the program files are deleted.
pub fn remove(install_dir: &Path) {
    let _ = hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg("Get-AppxPackage Zivar.Browser | Remove-AppxPackage")
        .status();
    // Windows adds a folder of its own in here, so removing only our files is not enough.
    let _ = fs::remove_dir_all(install_dir.join(FOLDER));
    for (name, _) in LOGOS {
        let _ = fs::remove_file(install_dir.join(name));
    }
}
