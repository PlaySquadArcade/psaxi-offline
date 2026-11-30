//! Bridges FFXI's own gamepad tool (FFXiPadConfig.exe) to the launcher.
//! The tool writes its settings to the real registry, which Ashita's sandbox
//! ignores, so the launcher reads them back and stores them as game settings.

use std::{collections::BTreeMap, ffi::OsStr, os::windows::ffi::OsStrExt, path::Path};

use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_SUCCESS},
    System::{
        Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY},
        Threading::{WaitForSingleObject, INFINITE},
    },
    UI::{
        Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

const PAD_KEYS: [&str; 3] = ["padmode000", "padsin000", "padguid000"];
/// Region keys FFXI uses (NA first; it's what this client runs as).
const REGION_KEYS: [&str; 3] = ["PlayOnlineUS", "PlayOnline", "PlayOnlineEU"];
const TOOL_DIRS: [&str; 3] = ["ToolsUS", "Tools", "ToolsEU"];
const ERROR_CANCELLED: i32 = 1223;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn read_string(subkey: &str, value: &str) -> Option<String> {
    let (k, v) = (wide(subkey), wide(value));
    let mut buf = vec![0u16; 512];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: buffers are NUL-terminated / sized as declared.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Gamepad settings saved by FFXiPadConfig, if any.
pub fn read_pad_settings() -> BTreeMap<String, String> {
    for region in REGION_KEYS {
        let subkey = format!("SOFTWARE\\{region}\\SquareEnix\\FinalFantasyXI");
        let found: BTreeMap<String, String> = PAD_KEYS
            .iter()
            .filter_map(|k| read_string(&subkey, k).map(|v| (k.to_string(), v)))
            .collect();
        if !found.is_empty() {
            return found;
        }
    }
    BTreeMap::new()
}

/// Opens FFXiPadConfig (it asks for admin) and waits for it to close.
pub fn run_pad_tool(game_dir: &str) -> Result<(), String> {
    let ffxi = Path::new(game_dir).join("SquareEnix").join("FINAL FANTASY XI");
    let exe = TOOL_DIRS
        .iter()
        .map(|d| ffxi.join(d).join("FFXiPadConfig.exe"))
        .find(|p| p.is_file())
        .ok_or("FFXiPadConfig.exe was not found in the game folder.")?;
    let dir = exe.parent().unwrap_or(&ffxi).to_path_buf();

    let file = wide(&exe.display().to_string());
    let cwd = wide(&dir.display().to_string());
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS;
    info.lpFile = file.as_ptr();
    info.lpDirectory = cwd.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    // SAFETY: pointers in `info` refer to NUL-terminated buffers alive for the call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = std::io::Error::last_os_error();
        return Err(if err.raw_os_error() == Some(ERROR_CANCELLED) {
            "The gamepad tool was cancelled.".into()
        } else {
            format!("Could not open the gamepad tool: {err}")
        });
    }
    if !info.hProcess.is_null() {
        // SAFETY: hProcess is a valid process handle owned by us.
        unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Prints what FFXiPadConfig saved on this PC. `cargo test -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_local_pad_settings() {
        let found = super::read_pad_settings();
        for (k, v) in &found {
            println!("{k} = {v}");
        }
        crate::registry::validate(&found).expect("tool values should pass validation");
    }
}
