//! FFXI game settings, applied through the `[ffxi.registry]` section of the
//! Ashita boot config (Ashita's sandbox ignores the real registry).
//! Key meanings: https://docs.ashitaxi.com/usage/configurations/ ([ffxi.registry]).

use std::collections::BTreeMap;

pub const SECTION: &str = "ffxi.registry";

/// Game screenshot folder key; set by the launcher to the player's game folder.
pub const SCREENSHOT_PATH_KEY: &str = "0042";

/// Gamepad options written when a player sets a controller or button layout
/// without choosing them. Same as FFXiPadConfig's XInput defaults: gamepad and
/// rumble on, sliders and hat switches off, background off, XInput on.
pub const PADMODE_DEFAULT: &str = "1,1,0,0,0,1";

/// Linux (Steam Deck) when the player hasn't set up the gamepad: on, in XInput
/// mode (Steam Input presents the Deck's controls as an Xbox controller), and
/// working in the background, since gamescope doesn't always give the game
/// window focus. The client's own default is off, which hides all controllers.
pub const PADMODE_LINUX_DEFAULT: &str = "1,1,0,0,1,1";

/// Button map slots the game reads. Ashita's docs list 27 actions, but
/// FFXiPadConfig always writes 32 (the last five unused, -1).
pub const PADSIN_SLOTS: usize = 32;
const PADSIN_MIN_SLOTS: usize = 27;

enum Kind {
    /// Whole number in an inclusive range.
    Int(i64, i64),
    /// Comma-separated list of `n` 0/1 flags (padmode000).
    Flags(usize),
    /// Comma-separated list of PADSIN_MIN_SLOTS..=PADSIN_SLOTS button ids (padsin000).
    Buttons,
    /// Device GUID in braces (padguid000).
    Guid,
}

/// Settings the launcher lets players change. "-1" (use the game default)
/// is accepted for every key.
const KEYS: &[(&str, Kind)] = &[
    ("0000", Kind::Int(0, 6)),       // mip mapping
    ("0001", Kind::Int(320, 7680)),  // window width
    ("0002", Kind::Int(240, 4320)),  // window height
    ("0003", Kind::Int(256, 8192)),  // background resolution width
    ("0004", Kind::Int(256, 8192)),  // background resolution height
    ("0007", Kind::Int(0, 1)),       // sound enabled
    ("0011", Kind::Int(0, 2)),       // environment animation
    ("0017", Kind::Int(0, 1)),       // bump mapping
    ("0018", Kind::Int(0, 2)),       // texture compression
    ("0019", Kind::Int(0, 1)),       // on-screen map compression
    ("0021", Kind::Int(0, 1)),       // hardware mouse
    ("0022", Kind::Int(0, 1)),       // opening movie
    ("0023", Kind::Int(0, 1)),       // simplified character creation
    ("0029", Kind::Int(12, 20)),     // max sounds
    ("0034", Kind::Int(0, 3)),       // window mode
    ("0035", Kind::Int(0, 1)),       // sound in background
    ("0036", Kind::Int(0, 2)),       // font quality
    ("0037", Kind::Int(320, 7680)),  // menu (UI) width
    ("0038", Kind::Int(240, 4320)),  // menu (UI) height
    ("0040", Kind::Int(0, 1)),       // graphics stabilization
    ("0044", Kind::Int(0, 1)),       // maintain aspect ratio
    ("padmode000", Kind::Flags(6)),
    ("padsin000", Kind::Buttons),
    ("padguid000", Kind::Guid),
];

fn kind(key: &str) -> Option<&'static Kind> {
    KEYS.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, kind)| kind)
}

fn check(key: &str, value: &str) -> Result<(), String> {
    let kind = kind(key).ok_or_else(|| format!("Unknown game setting '{key}'."))?;
    let v = value.trim();
    if v == "-1" {
        return Ok(());
    }
    let ints = |n: usize| -> Option<Vec<i64>> {
        let parts: Option<Vec<i64>> = v.split(',').map(|p| p.trim().parse().ok()).collect();
        parts.filter(|p| p.len() == n)
    };
    let ok = match kind {
        Kind::Int(min, max) => v.parse::<i64>().is_ok_and(|n| (*min..=*max).contains(&n)),
        Kind::Flags(n) => ints(*n).is_some_and(|p| p.iter().all(|x| *x == 0 || *x == 1)),
        Kind::Buttons => (PADSIN_MIN_SLOTS..=PADSIN_SLOTS)
            .find_map(ints)
            .is_some_and(|p| p.iter().all(|x| (-128..=128).contains(x))),
        Kind::Guid => is_guid(v),
    };
    if ok {
        Ok(())
    } else {
        Err(format!("Invalid value '{v}' for game setting {key}."))
    }
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`
fn is_guid(v: &str) -> bool {
    let Some(inner) = v.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

pub fn validate(values: &BTreeMap<String, String>) -> Result<(), String> {
    values.iter().try_for_each(|(k, v)| check(k, v))
}

/// The gamepad options (`padmode000`) to launch with: the player's own, or
/// the defaults if they set a controller/button layout but never touched the
/// options (the game would otherwise keep its gamepad off), or the client's.
pub fn effective_padmode(player: &BTreeMap<String, String>, client: Option<&str>) -> Option<String> {
    if let Some(v) = player.get("padmode000").filter(|v| v.trim() != "-1") {
        return Some(v.trim().to_string());
    }
    let pad_configured = ["padsin000", "padguid000"]
        .iter()
        .any(|k| player.get(*k).is_some_and(|v| v.trim() != "-1"));
    if pad_configured {
        return Some(PADMODE_DEFAULT.to_string());
    }
    client
        .map(str::trim)
        .filter(|v| *v != "-1")
        .map(str::to_string)
        .or_else(|| cfg!(target_os = "linux").then(|| PADMODE_LINUX_DEFAULT.to_string()))
}

/// Ashita [ashita.input] values that go with the gamepad options. Ashita's
/// `gamepad.disableenumeration` stops the game finding any controller, so it
/// is only left on when the gamepad is off (it avoids a micro-stutter).
pub fn ashita_input(padmode: &str) -> Vec<(&'static str, String)> {
    let flags: Vec<&str> = padmode.split(',').map(str::trim).collect();
    if flags.len() != 6 {
        return Vec::new();
    }
    if flags[0] == "1" {
        vec![
            ("gamepad.disableenumeration", "0".into()),
            ("gamepad.allowbackground", if flags[4] == "1" { "1" } else { "0" }.into()),
        ]
    } else {
        vec![("gamepad.disableenumeration", "1".into())]
    }
}

/// Pads a button map to the PADSIN_SLOTS entries the game expects.
pub fn full_padsin(value: &str) -> String {
    let v = value.trim();
    if v == "-1" {
        return v.to_string();
    }
    let mut slots: Vec<&str> = v.split(',').map(str::trim).collect();
    while slots.len() < PADSIN_SLOTS {
        slots.push("-1");
    }
    slots.join(",")
}

/// Whether the game will find a controller: at least one is attached and,
/// if the player picked a specific one (`padguid000`), that one is attached.
/// When this is false and the gamepad is on, FFXI keeps re-scanning for
/// controllers, which freezes the game for a moment every few seconds.
pub fn controller_available(chosen: Option<&str>, attached: &[String]) -> bool {
    if attached.is_empty() {
        return false;
    }
    match chosen.map(str::trim) {
        None | Some("-1") | Some("") => true,
        Some(guid) => attached.iter().any(|a| a.eq_ignore_ascii_case(guid)),
    }
}

/// Keeps only the settings the launcher manages (used to read the client's
/// defaults out of psaxi.ini).
pub fn managed(values: Vec<(String, String)>) -> BTreeMap<String, String> {
    values.into_iter().filter(|(k, _)| kind(k).is_some()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padmode_defaults_when_controller_set() {
        let mut p = BTreeMap::new();
        let unset = cfg!(target_os = "linux").then(|| PADMODE_LINUX_DEFAULT.to_string());
        assert_eq!(effective_padmode(&p, Some("-1")), unset, "Windows: off; Linux: Steam Deck default");
        assert_eq!(effective_padmode(&p, Some("1,0,1,1,0,0")).as_deref(), Some("1,0,1,1,0,0"));
        p.insert("padguid000".to_string(), "{77088710-ED8B-11F0-8001-444553540000}".to_string());
        assert_eq!(effective_padmode(&p, Some("-1")).as_deref(), Some(PADMODE_DEFAULT));
        p.insert("padmode000".to_string(), "0,0,0,0,0,0".to_string());
        assert_eq!(effective_padmode(&p, None).as_deref(), Some("0,0,0,0,0,0"));
    }

    #[test]
    fn controller_availability() {
        let bt = "{77088710-ED8B-11F0-8001-444553540000}".to_string();
        let stick = "{F59369F0-0682-11F1-8004-444553540000}".to_string();
        assert!(!controller_available(None, &[]));
        assert!(controller_available(None, &[stick.clone()]));
        assert!(controller_available(Some("-1"), &[stick.clone()]));
        assert!(!controller_available(Some(&bt), &[stick.clone()]), "chosen pad asleep");
        assert!(controller_available(Some(&bt.to_lowercase()), &[stick, bt]));
    }

    #[test]
    fn controller_enables_enumeration() {
        assert_eq!(
            ashita_input("1,1,1,1,1,1"),
            vec![("gamepad.disableenumeration", "0".to_string()), ("gamepad.allowbackground", "1".to_string())]
        );
        assert_eq!(ashita_input("0,1,1,1,0,1"), vec![("gamepad.disableenumeration", "1".to_string())]);
        assert!(ashita_input("-1").is_empty());
    }

    #[test]
    fn validates_values() {
        assert!(check("0001", "2560").is_ok());
        assert!(check("0001", "-1").is_ok());
        assert!(check("0001", "99999").is_err());
        assert!(check("0034", "3").is_ok());
        assert!(check("0042", "C:\\x").is_err()); // not player-editable
        assert!(check("padmode000", "1,1,1,1,0,1").is_ok());
        assert!(check("padmode000", "1,1,2,1,0,1").is_err());
        assert!(check("padmode000", "1,1,1").is_err());
        assert!(check("padsin000", "8,9,13,12,10,0,1,3,2,15,-1,-1,14,-33,-33,32,32,-36,-36,35,35,6,7,5,4,11,-1").is_ok());
        assert!(check("padsin000", "8,9").is_err());
        assert!(check("padsin000", "8,9,13,12,10,0,1,3,2,15,-1,-1,14,-33,-33,32,32,-36,-36,35,35,6,7,5,4,11,-1,-1,-1,-1,-1,-1").is_ok());
        let full = full_padsin("8,9,13,12,10,0,1,3,2,15,-1,-1,14,-33,-33,32,32,-36,-36,35,35,6,7,5,4,11,-1");
        assert_eq!(full.split(',').count(), PADSIN_SLOTS);
        assert!(full.ends_with(",11,-1,-1,-1,-1,-1,-1"));
        assert_eq!(full_padsin("-1"), "-1");
        assert!(check("padguid000", "{6F1D2B61-D5A0-11CF-BFC7-444553540000}").is_ok());
        assert!(check("padguid000", "6F1D2B61-D5A0-11CF-BFC7-444553540000").is_err());
        assert!(check("padguid000", "{6F1D2B61-D5A0-11CF-BFC7}").is_err());
    }
}
