//! Optional mods players turn on in the Mods tab. Each mod is published as an
//! update package (client/packages/<id>/) and installed under `path`.
//! The table order is the pivot overlay order: earlier overlays win.

use std::path::Path;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Folder of replacement DATs, loaded as a pivot overlay with this name.
    Overlay(&'static str),
    /// Ashita addon/plugin started by this script command.
    Script(&'static str),
}

#[derive(Debug, Clone, Copy)]
pub struct ModDef {
    /// Package id on the update server and in settings.
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Approximate download / installed size, shown on the card.
    pub size: &'static str,
    pub credit: &'static str,
    /// Install location in the game folder (a folder, or a single file).
    pub path: &'static str,
    /// File whose presence means the mod is installed.
    pub marker: &'static str,
    pub kind: Kind,
}

pub const MODS: &[ModDef] = &[
    ModDef {
        id: "maps",
        name: "Combined maps",
        description: "Edited, labelled in-game maps for every area (XICombinedMaps: original labelled maps, Remapster and Moops Remapster Labeled). High resolution, with standard-resolution fallbacks.",
        size: "about 820 MB download, 1.8 GB installed",
        credit: "Maps by RadialArcana, the FFXI Remapster Project and Moophorizon; combined by CriticalXI (github.com/CriticalXI/XICombinedMaps)",
        path: "polplugins/DATs/PSAXI-Maps",
        marker: "polplugins/DATs/PSAXI-Maps/ROM",
        kind: Kind::Overlay("PSAXI-Maps"),
    },
    ModDef {
        id: "hd",
        name: "HD textures",
        description: "High-resolution texture pack for characters, gear and the world.",
        size: "about 8 GB download, 28 GB installed",
        credit: "PSAXI HD texture pack",
        path: "polplugins/DATs/PSAXI-HD",
        marker: "polplugins/DATs/PSAXI-HD/ROM",
        kind: Kind::Overlay("PSAXI-HD"),
    },
    ModDef {
        id: "xiui",
        name: "XIUI",
        description: "Modern replacement HUD: player and target bars, party list, hotbar, cast bar, treasure pool and more. Type /xiui in game to configure.",
        size: "about 31 MB download",
        credit: "XIUI by tirem, GPL v3 (github.com/tirem/XIUI)",
        path: "addons/XIUI",
        marker: "addons/XIUI/XIUI.lua",
        kind: Kind::Script("/addon load xiui"),
    },
    ModDef {
        id: "minimap",
        name: "Minimap",
        description: "On-screen minimap of the current area with nearby players, NPCs and monsters. Type /minimap in game to configure. Pairs well with Combined maps.",
        size: "under 1 MB download",
        credit: "Minimap plugin by the Ashita team (github.com/AshitaXI)",
        path: "plugins/minimap.dll",
        marker: "plugins/minimap.dll",
        kind: Kind::Script("/load minimap"),
    },
    ModDef {
        id: "marimode",
        name: "Mari Mode",
        description: "M opens the map. Left click only selects a target; right click or \\ (backslash) opens the command menu (Attack, Magic, Abilities, Items...). The keys only work while the chat line is closed, so typing is unaffected.",
        size: "under 1 MB download",
        credit: "Play Squad Arcade",
        path: "addons/marimode",
        marker: "addons/marimode/marimode.lua",
        kind: Kind::Script("/addon load marimode"),
    },
    ModDef {
        id: "shorthand",
        name: "Shorthand",
        description: "Forgiving typed commands: skip spaces and symbols, use numbers for spell tiers, partial target names, and // for any spell, ability, weapon skill or item (e.g. //cure4 or //warpring). Type /shh in game for options. English client only.",
        size: "under 1 MB download",
        credit: "Shorthand by Thorny, GPL v3 (github.com/ThornyFFXI/Shorthand)",
        path: "plugins/shorthand.dll",
        marker: "plugins/shorthand.dll",
        kind: Kind::Script("/load shorthand"),
    },
    ModDef {
        id: "simplelog",
        name: "SimpleLog",
        description: "Cleaner combat log: condenses actions, targets and damage into single lines, with filters and custom colors for each message type. Type /slog in game to configure.",
        size: "under 1 MB download",
        credit: "SimpleLog by Spiken, based on Battlemod by Byrth, MIT (github.com/Spike2D/SimpleLog)",
        path: "addons/simplelog",
        marker: "addons/simplelog/simplelog.lua",
        kind: Kind::Script("/addon load simplelog"),
    },
];

pub fn get(id: &str) -> Option<&'static ModDef> {
    MODS.iter().find(|m| m.id == id)
}

impl ModDef {
    pub fn installed(&self, game: &Path) -> bool {
        game.join(self.marker).exists()
    }

    /// Any of the mod's files are present (installed, partial, or copied in by hand).
    pub fn files_present(&self, game: &Path) -> bool {
        let p = game.join(self.path);
        if p.is_dir() {
            std::fs::read_dir(p).is_ok_and(|mut e| e.next().is_some())
        } else {
            p.is_file()
        }
    }

    pub fn overlay(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Overlay(name) => Some(name),
            Kind::Script(_) => None,
        }
    }
}

/// Mod card data for the UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub size: &'static str,
    pub credit: &'static str,
    pub enabled: bool,
    pub installed_version: Option<String>,
    pub files_present: bool,
}

/// Overlays to load, in table order: enabled and actually installed.
pub fn active_overlays(enabled: &[String], game: &Path) -> Vec<&'static str> {
    MODS.iter()
        .filter(|m| enabled.iter().any(|e| e == m.id) && m.installed(game))
        .filter_map(|m| m.overlay())
        .collect()
}

/// Startup script commands for enabled, installed addon/plugin mods.
pub fn active_commands(enabled: &[String], game: &Path) -> Vec<&'static str> {
    MODS.iter()
        .filter(|m| enabled.iter().any(|e| e == m.id) && m.installed(game))
        .filter_map(|m| match m.kind {
            Kind::Script(cmd) => Some(cmd),
            Kind::Overlay(_) => None,
        })
        .collect()
}

/// All overlay folder names the launcher manages (removed from pivot.ini when off).
pub fn all_overlays() -> Vec<&'static str> {
    MODS.iter().filter_map(|m| m.overlay()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        for m in MODS {
            assert!(m.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "{}", m.id);
            assert!(m.marker.starts_with(m.path), "{} marker inside path", m.id);
        }
        assert_eq!(all_overlays(), vec!["PSAXI-Maps", "PSAXI-HD"], "maps before HD");
    }

    #[test]
    fn only_installed_enabled_mods_are_active() {
        let dir = std::env::temp_dir().join(format!("psaxi-mods-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("polplugins/DATs/PSAXI-HD/ROM")).unwrap();
        std::fs::create_dir_all(dir.join("polplugins/DATs/PSAXI-Maps/ROM")).unwrap();
        std::fs::create_dir_all(dir.join("plugins")).unwrap();
        std::fs::write(dir.join("plugins/minimap.dll"), b"x").unwrap();
        let on = vec!["hd".to_string(), "maps".to_string(), "minimap".to_string(), "xiui".to_string()];
        assert_eq!(active_overlays(&on, &dir), vec!["PSAXI-Maps", "PSAXI-HD"]);
        assert_eq!(active_commands(&on, &dir), vec!["/load minimap"], "xiui not installed");
        assert!(active_overlays(&["hd".to_string()], &dir) == vec!["PSAXI-HD"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
