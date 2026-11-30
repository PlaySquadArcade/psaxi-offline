//! Lists attached game controllers through DirectInput, the API FFXI uses,
//! so a player can pick which device the game attaches to (`padguid000`).

use std::ffi::c_void;

use serde::Serialize;
use windows::{
    core::{Interface, BOOL, GUID},
    Win32::{
        Devices::HumanInterfaceDevice::{
            DirectInput8Create, IDirectInput8W, DI8DEVCLASS_GAMECTRL, DIDEVICEINSTANCEW, DIEDFL_ATTACHEDONLY,
            DIENUM_CONTINUE, DIRECTINPUT_VERSION,
        },
        System::LibraryLoader::GetModuleHandleW,
    },
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Controller {
    /// DirectInput instance GUID in registry form: {XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}.
    pub guid: String,
    pub name: String,
}

fn guid_string(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

fn wide_str(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

unsafe extern "system" fn on_device(dev: *mut DIDEVICEINSTANCEW, ctx: *mut c_void) -> BOOL {
    // SAFETY: DirectInput passes a valid device instance, and `ctx` is the
    // Vec handed to EnumDevices below, alive for the whole enumeration.
    let (dev, list) = unsafe { (&*dev, &mut *(ctx as *mut Vec<Controller>)) };
    let instance = wide_str(&dev.tszInstanceName);
    let product = wide_str(&dev.tszProductName);
    let name = if instance.is_empty() { product } else { instance };
    list.push(Controller { guid: guid_string(&dev.guidInstance), name });
    BOOL(DIENUM_CONTINUE as i32)
}

pub fn list() -> Result<Vec<Controller>, String> {
    let mut list: Vec<Controller> = Vec::new();
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let mut raw: *mut c_void = std::ptr::null_mut();
        DirectInput8Create(hinst.into(), DIRECTINPUT_VERSION, &IDirectInput8W::IID, &mut raw, None)
            .map_err(|e| format!("DirectInput is unavailable: {e}"))?;
        let di = IDirectInput8W::from_raw(raw);
        di.EnumDevices(
            DI8DEVCLASS_GAMECTRL,
            Some(on_device),
            &mut list as *mut Vec<Controller> as *mut c_void,
            DIEDFL_ATTACHEDONLY,
        )
        .map_err(|e| format!("Could not list controllers: {e}"))?;
    }

    // Number identical devices so they can be told apart.
    let names: Vec<String> = list.iter().map(|c| c.name.clone()).collect();
    for (i, c) in list.iter_mut().enumerate() {
        if names.iter().filter(|n| **n == names[i]).count() > 1 {
            let nth = names[..=i].iter().filter(|n| **n == names[i]).count();
            c.name = format!("{} #{nth}", c.name);
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_guid_like_the_registry() {
        let g = GUID::from_u128(0x6f1d2b61_d5a0_11cf_bfc7_444553540000);
        assert_eq!(guid_string(&g), "{6F1D2B61-D5A0-11CF-BFC7-444553540000}");
    }

    /// Prints the controllers attached to this PC. `cargo test -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lists_local_controllers() {
        for c in list().expect("enumerate") {
            println!("{} {}", c.guid, c.name);
        }
    }
}
