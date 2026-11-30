//! Linux (Steam Deck): FFXiPadConfig and the Windows registry aren't available.

use std::collections::BTreeMap;

pub fn read_pad_settings() -> BTreeMap<String, String> {
    BTreeMap::new()
}

pub fn run_pad_tool(_game_dir: &str) -> Result<(), String> {
    Err("FFXiPadConfig isn't available on Linux. Set the controller up in the game settings instead.".into())
}
