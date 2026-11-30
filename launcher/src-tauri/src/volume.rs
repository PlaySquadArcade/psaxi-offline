//! Game volume through Windows' per-app audio sessions (the Volume Mixer).
//! FFXI's own music/effects volumes live in its in-game Config menu; this sets
//! the game's overall level. The game runs inside xiloader.exe (Ashita injects
//! into it), so its audio session belongs to that executable.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use windows::{
    core::{Interface, PWSTR},
    Win32::{
        Media::Audio::{
            eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
            MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
        },
        System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED},
    },
};

/// Executables whose audio sessions are the game's.
const GAME_EXES: [&str; 2] = ["\\xiloader.exe", "\\pol.exe"];
/// How often, and for how long after launch, to look for the game's session
/// (it only appears once the game first plays a sound).
const POLL: Duration = Duration::from_secs(2);
const WATCH_FOR: Duration = Duration::from_secs(10 * 60);

fn take(p: PWSTR) -> String {
    // SAFETY: p is a CoTaskMemAlloc'd string returned by the audio API.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

/// Sets `level` on the game's audio sessions on every active output device.
/// Sessions already in `done` (by instance id) are skipped unless `reapply`.
/// Returns how many sessions were set.
fn apply(level: f32, done: &mut HashSet<String>, reapply: bool) -> windows::core::Result<usize> {
    let mut count = 0;
    // SAFETY: plain COM calls on interfaces we own; COM is initialized by the caller.
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            let Ok(device) = devices.Item(i) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for j in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(control) = sessions.GetSession(j) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                let id = control2.GetSessionIdentifier().map(take).unwrap_or_default().to_ascii_lowercase();
                if !GAME_EXES.iter().any(|exe| id.contains(exe)) {
                    continue;
                }
                let instance = control2.GetSessionInstanceIdentifier().map(take).unwrap_or(id);
                if !reapply && done.contains(&instance) {
                    continue;
                }
                if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                    if volume.SetMasterVolume(level, std::ptr::null()).is_ok() {
                        done.insert(instance);
                        count += 1;
                    }
                }
            }
        }
    }
    Ok(count)
}

fn with_com<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: balanced with CoUninitialize below on this thread.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let out = f();
    if init {
        unsafe { CoUninitialize() };
    }
    out
}

fn level(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

/// Applies the volume to the game if it is running now. Returns sessions set.
pub fn set_now(percent: u8) -> Result<usize, String> {
    with_com(|| apply(level(percent), &mut HashSet::new(), true)).map_err(|e| e.to_string())
}

/// After launching: keeps looking for the game's audio sessions for a while and
/// sets each new one to `percent` once (later mixer changes by the player stick).
pub fn watch_after_launch(percent: u8) {
    std::thread::spawn(move || {
        with_com(|| {
            let start = Instant::now();
            let mut done = HashSet::new();
            while start.elapsed() < WATCH_FOR {
                let _ = apply(level(percent), &mut done, false);
                std::thread::sleep(POLL);
            }
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level(0), 0.0);
        assert_eq!(level(80), 0.8);
        assert_eq!(level(250), 1.0);
    }

    /// Lists audio sessions on this PC (no changes). `cargo test lists_sessions -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lists_sessions() {
        with_com(|| unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let devs = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).unwrap();
            for i in 0..devs.GetCount().unwrap() {
                let m: IAudioSessionManager2 = devs.Item(i).unwrap().Activate(CLSCTX_ALL, None).unwrap();
                let s = m.GetSessionEnumerator().unwrap();
                for j in 0..s.GetCount().unwrap() {
                    let c2: IAudioSessionControl2 = s.GetSession(j).unwrap().cast().unwrap();
                    println!("device {i}: {}", c2.GetSessionIdentifier().map(take).unwrap_or_default());
                }
            }
        });
    }
}
