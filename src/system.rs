//! What Zivar asks of the computer itself: the time on its clock, to sleep, and to shut down.

use std::io;
#[cfg(not(target_os = "windows"))]
use std::process::Command;

use serde::{Deserialize, Serialize};

/// The day of the week, 0 for Sunday, and the minutes since midnight.
#[cfg(target_os = "windows")]
pub fn local_time() -> (u8, u16) {
    let time = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (time.wDayOfWeek as u8, time.wHour * 60 + time.wMinute)
}

#[cfg(not(target_os = "windows"))]
pub fn local_time() -> (u8, u16) {
    let now = crate::storage::now_secs() as libc::time_t;
    let mut time: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&now, &mut time) };
    (time.tm_wday as u8, (time.tm_hour * 60 + time.tm_min) as u16)
}

#[cfg(target_os = "windows")]
pub fn sleep() -> io::Result<()> {
    use windows::Win32::System::Power::SetSuspendState;
    let is_asleep = unsafe { SetSuspendState(false, false, false) };
    if is_asleep { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Programs with unsaved work can still hold this up, as with the button in the Start menu.
#[cfg(target_os = "windows")]
pub fn shut_down() -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let program = std::path::PathBuf::from(system).join("System32").join("shutdown.exe");
    let status = std::process::Command::new(program).args(["/s", "/t", "0"]).creation_flags(crate::video::NO_WINDOW).status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(status.to_string())) }
}

#[cfg(target_os = "macos")]
pub fn sleep() -> io::Result<()> {
    run(Command::new("pmset").arg("sleepnow"))
}

#[cfg(target_os = "macos")]
pub fn shut_down() -> io::Result<()> {
    run(Command::new("osascript").args(["-e", "tell application \"System Events\" to shut down"]))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn sleep() -> io::Result<()> {
    run(Command::new("systemctl").arg("suspend"))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn shut_down() -> io::Result<()> {
    run(Command::new("systemctl").arg("poweroff"))
}

#[cfg(not(target_os = "windows"))]
fn run(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(status.to_string())) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_clock_gives_a_day_and_a_time() {
        let (day, minutes) = super::local_time();
        assert!(day < 7 && minutes < 24 * 60);
    }
}

/// What to do once all downloads are over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterAll {
    #[default]
    Nothing,
    Quit,
    Sleep,
    ShutDown,
}

impl AfterAll {
    pub fn run(self) -> io::Result<()> {
        match self {
            Self::Sleep => sleep(),
            Self::ShutDown => shut_down(),
            Self::Nothing | Self::Quit => Ok(()),
        }
    }
}
