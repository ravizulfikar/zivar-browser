//! Whether Windows opens links with Zivar. Only the person can choose that, in the settings of
//! Windows, so Zivar tells what is chosen now and leads there.

use serde::Serialize;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Shell::{
    AL_EFFECTIVE, AT_URLPROTOCOL, ApplicationAssociationRegistration, IApplicationAssociationRegistration, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

/// These two are what the installer registers, see `register_browser` there.
const CLASS: &str = "ZivarHTML";
const NAME: PCWSTR = w!("Zivar Browser");

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Default,
    /// Windows offers Zivar, but the person uses another browser.
    Offered,
    /// Zivar was not installed on this computer, so Windows does not offer it.
    Unknown,
}

pub fn standing() -> Standing {
    if ["https", "http"].iter().all(|scheme| opener_of(scheme).is_some_and(|class| class == CLASS)) {
        Standing::Default
    } else if is_registered() {
        Standing::Offered
    } else {
        Standing::Unknown
    }
}

/// The class that opens links of this kind now.
fn opener_of(scheme: &str) -> Option<String> {
    unsafe {
        let registration: IApplicationAssociationRegistration =
            CoCreateInstance(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER).ok()?;
        let class = registration.QueryCurrentDefault(&HSTRING::from(scheme), AT_URLPROTOCOL, AL_EFFECTIVE).ok()?;
        let text = class.to_string().ok();
        CoTaskMemFree(Some(class.0.cast()));
        text
    }
}

fn is_registered() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\RegisteredApplications"), NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

/// Opens the page of Zivar in the settings of Windows. Older versions show all default apps.
pub fn open_settings() -> bool {
    const PAGE: PCWSTR = w!("ms-settings:defaultapps?registeredAppUser=Zivar%20Browser");
    let answer = unsafe { ShellExecuteW(None, w!("open"), PAGE, None, None, SW_SHOWNORMAL) };
    answer.0 as usize > 32
}
