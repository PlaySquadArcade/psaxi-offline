//! Windows: counting game windows, the screen size, and starting Ashita-cli
//! with its UAC prompt. The Linux version is linux/platform.rs.

use std::{
    ffi::OsStr,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::Path,
    process::Command,
};

use serde::Serialize;

use crate::config;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_CANCELLED: i32 = 1223;

/// A way to run the Windows game (only used on Linux).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Runner {
    pub name: String,
    pub path: String,
}

pub fn runners() -> Vec<Runner> {
    Vec::new()
}

/// Game settings for this device when the player hasn't set them (Steam Deck only).
pub fn device_game_defaults() -> &'static [(&'static str, &'static str)] {
    &[]
}

/// Steam Deck Game Mode's compositor (Linux only).
pub fn in_gamescope() -> bool {
    false
}

/// Number of running game windows (xiloader.exe hosts the game).
pub fn game_count() -> usize {
    Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq xiloader.exe", "/NH", "/FO", "CSV"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().matches("\"xiloader.exe\"").count())
        .unwrap_or(0)
}

/// Primary screen size in physical pixels (the launcher is DPI aware).
pub fn screen_size() -> Option<(i64, i64)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    // SAFETY: GetSystemMetrics has no preconditions.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    (w > 0 && h > 0).then_some((w as i64, h as i64))
}

/// A path as the game sees it.
pub fn game_path(path: &Path) -> String {
    path.display().to_string()
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Starts Ashita-cli through the shell so its requireAdministrator manifest
/// triggers the normal UAC prompt (CreateProcess fails with error 740).
pub fn start_ashita(game: &Path, _data_dir: &Path, _runner: Option<&str>) -> Result<(), String> {
    use windows_sys::Win32::UI::{
        Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    };

    let file = wide(game.join("Ashita-cli.exe").as_os_str());
    let params = wide(OsStr::new(config::BOOT_GENERATED));
    let dir = wide(game.as_os_str());

    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC;
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.lpDirectory = dir.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    // SAFETY: every pointer in `info` refers to a NUL-terminated buffer that
    // outlives the call.
    if unsafe { ShellExecuteExW(&mut info) } != 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(ERROR_CANCELLED) {
        Err("Launch cancelled. Ashita needs administrator permission to start the game.".into())
    } else {
        Err(format!("Could not start Ashita-cli.exe: {err}"))
    }
}
