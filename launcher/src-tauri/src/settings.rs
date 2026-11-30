use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub game_dir: Option<String>,
    pub server: String,
    pub remember_username: bool,
    pub username: String,
    pub remember_password: bool,
    pub close_on_launch: bool,
    /// Target frame rate: 30 (original), 60, 0 = uncapped, or a custom value
    /// in FPS_MIN..=FPS_MAX. Filled in by `load` when missing.
    pub fps_limit: Option<u16>,
    /// Pre-custom-FPS setting (2 = 30, 1 = 60, 0 = uncapped); read once to
    /// migrate into `fps_limit`, never written back.
    #[serde(skip_serializing)]
    pub fps_divisor: Option<u8>,
    /// Player-changed FFXI settings, written to [ffxi.registry] at launch.
    /// Keys not listed here use the client's psaxi.ini values.
    pub game_registry: BTreeMap<String, String>,
    /// Optional mods (ids from mods::MODS) the player turned on.
    pub mods: BTreeSet<String>,
    /// Pre-Mods-tab toggles; read once to migrate into `mods`, never written back.
    #[serde(skip_serializing)]
    pub hd_textures: bool,
    /// Play launches with the files as they are (no update check or download).
    /// Only the frontend acts on it; stored here so it is remembered.
    pub skip_client_check: bool,
    /// Game volume (0-100) set through Windows' per-app mixer at launch.
    /// None: the launcher leaves the game's volume alone.
    pub game_volume: Option<u8>,
    /// Play may start another game window while one is already running
    /// (each logs in with its own account).
    pub allow_multiple_clients: bool,
    /// Linux: path of the Proton `proton` script or `wine` to run the game
    /// with. None: the best one found.
    pub linux_runner: Option<String>,
    #[serde(skip_serializing)]
    pub xiui: bool,

    // ---------- PSAXI-Offline ----------
    /// "solo" (local server, this PC only), "host" (local server open to the
    /// LAN) or "join" (play on another PC's server).
    pub mode: String,
    /// Join mode: the host's address.
    pub join_address: String,
    /// Host mode: the LAN address to give players (None: detected).
    pub host_ip: Option<String>,
    /// Server name (lobby and LAN list).
    pub server_name: String,
    /// Player overrides of server settings (XI_* / PSAXI_* names -> value),
    /// on top of the PSA XI preset (server::preset).
    pub server_env: BTreeMap<String, String>,
    /// PSA XI modules (ids from the bundle's schema/modules.json) turned off.
    pub disabled_modules: BTreeSet<String>,
    /// Run the PSA XI web dashboard (AH Market, GM tools) with the server.
    pub web_enabled: bool,
    /// GM level given to every character on the local server (0 = none).
    pub gm_level: u8,
    /// Stop the local server a minute after the last game window closes.
    pub auto_stop: bool,
    /// Contact the release feed for launcher/server updates and the client
    /// source for game file updates on Play. Off: nothing is checked
    /// unless the player asks.
    pub check_updates: bool,
    /// Where the game client and client mods are downloaded from.
    pub client_source: String,
    /// Signing key of that client source (None: the PSA XI key).
    pub client_pubkey: Option<String>,
    /// Launcher and server release feed.
    pub release_source: String,
    /// Server bundle folder (None: next to a portable launcher, or the app data folder).
    pub server_dir: Option<String>,
    /// Play also starts a second game window with the second account.
    pub dual_box: bool,
    pub username2: String,
    /// Boot config in config/boot to start Ashita with (None: psaxi.ini when
    /// present, else the launcher's built-in one).
    pub boot_profile: Option<String>,
    /// Log in with xiloader's --server/--user/--pass (older xiloader builds).
    pub legacy_login: bool,
}

impl Settings {
    pub fn frame_rate(&self) -> u16 {
        self.fps_limit.unwrap_or(30)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_dir: None,
            server: config::DEFAULT_SERVER.to_string(),
            remember_username: true,
            username: String::new(),
            // Local accounts on your own PC: remembering the password is the norm.
            remember_password: true,
            close_on_launch: false,
            fps_limit: Some(30),
            fps_divisor: None,
            game_registry: BTreeMap::new(),
            mods: BTreeSet::new(),
            hd_textures: false,
            skip_client_check: false,
            game_volume: None,
            allow_multiple_clients: false,
            linux_runner: None,
            xiui: false,
            mode: "solo".into(),
            join_address: String::new(),
            host_ip: None,
            server_name: "PSAXI-Offline".into(),
            server_env: BTreeMap::new(),
            disabled_modules: BTreeSet::new(),
            web_enabled: true,
            gm_level: 0,
            auto_stop: true,
            check_updates: false,
            client_source: config::DEFAULT_CLIENT_SOURCE.into(),
            client_pubkey: None,
            release_source: config::DEFAULT_RELEASE_SOURCE.into(),
            server_dir: None,
            dual_box: false,
            username2: String::new(),
            boot_profile: None,
            legacy_login: false,
        }
    }
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    // Portable installs keep their settings next to the program.
    let dir = match crate::server::portable_root() {
        Some(root) => root.join("data"),
        None => app.path().app_config_dir().map_err(|e| e.to_string())?,
    };
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    Ok(dir.join("settings.json"))
}

pub fn load(app: &AppHandle) -> Settings {
    let mut s: Settings = settings_path(app)
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if std::mem::take(&mut s.hd_textures) {
        s.mods.insert("hd".into());
    }
    if std::mem::take(&mut s.xiui) {
        s.mods.insert("xiui".into());
    }
    s.mods.retain(|id| crate::mods::get(id).is_some());
    if !matches!(s.mode.as_str(), "solo" | "host" | "join") {
        s.mode = "solo".into();
    }
    if s.client_source.trim().is_empty() {
        s.client_source = config::DEFAULT_CLIENT_SOURCE.into();
    }
    if s.release_source.trim().is_empty() {
        s.release_source = config::DEFAULT_RELEASE_SOURCE.into();
    }
    if s.fps_limit.is_none() {
        s.fps_limit = Some(match s.fps_divisor {
            Some(0) => 0,
            Some(1) => 60,
            _ => 30,
        });
    }
    s
}

pub fn save(app: &AppHandle, settings: &Settings) -> Result<(), String> {
    let path = settings_path(app)?;
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Could not save settings: {e}"))
}

// Saved passwords: Windows Credential Manager on Windows; on Linux a private
// file (see file_store), because Steam Deck's Game Mode has no keyring service
// and a password saved to KDE's wallet in Desktop Mode would be missing there.

#[cfg(windows)]
fn entry(username: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(config::KEYRING_SERVICE, &username.to_lowercase()).map_err(|e| e.to_string())
}

pub fn saved_password(username: &str) -> Option<String> {
    if username.is_empty() {
        return None;
    }
    #[cfg(windows)]
    return entry(username).ok()?.get_password().ok();
    #[cfg(not(windows))]
    return file_store::get(username);
}

pub fn store_password(username: &str, password: &str) -> Result<(), String> {
    #[cfg(windows)]
    return entry(username)?.set_password(password).map_err(|e| e.to_string());
    #[cfg(not(windows))]
    return file_store::set(username, password);
}

pub fn forget_password(username: &str) {
    #[cfg(windows)]
    if let Ok(e) = entry(username) {
        let _ = e.delete_credential();
    }
    #[cfg(not(windows))]
    file_store::remove(username);
}

/// Linux: saved passwords in a file only this user can read (0600, in a 0700
/// folder), like ~/.netrc or git's credential store.
#[cfg(not(windows))]
mod file_store {
    use std::{
        collections::BTreeMap,
        fs,
        io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt},
        path::PathBuf,
    };

    fn path() -> PathBuf {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
        base.join("com.playsquadarcade.offline").join("saved-passwords.json")
    }

    fn load() -> BTreeMap<String, String> {
        fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save(map: &BTreeMap<String, String>) -> Result<(), String> {
        let path = path();
        let dir = path.parent().ok_or("Bad data folder")?;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| e.to_string())?;
        if map.is_empty() {
            let _ = fs::remove_file(&path);
            return Ok(());
        }
        let tmp = path.with_extension("tmp");
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("Could not save the password: {e}"))?;
        f.write_all(serde_json::to_string(map).map_err(|e| e.to_string())?.as_bytes())
            .map_err(|e| format!("Could not save the password: {e}"))?;
        drop(f);
        fs::rename(&tmp, &path).map_err(|e| format!("Could not save the password: {e}"))
    }

    pub fn get(username: &str) -> Option<String> {
        load().remove(&username.to_lowercase())
    }

    pub fn set(username: &str, password: &str) -> Result<(), String> {
        let mut map = load();
        map.insert(username.to_lowercase(), password.to_string());
        save(&map)
    }

    pub fn remove(username: &str) {
        let mut map = load();
        if map.remove(&username.to_lowercase()).is_some() {
            let _ = save(&map);
        }
    }
    #[cfg(test)]
    mod tests {
        use std::os::unix::fs::PermissionsExt;

        #[test]
        fn private_file_round_trip() {
            let dir = std::env::temp_dir().join(format!("psaxi-pw-{}", std::process::id()));
            std::env::set_var("XDG_DATA_HOME", &dir);
            super::set("Sais", "secret").unwrap();
            assert_eq!(super::get("sais").as_deref(), Some("secret"));
            let mode = std::fs::metadata(super::path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = std::fs::metadata(super::path().parent().unwrap()).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            super::remove("SAIS");
            assert_eq!(super::get("sais"), None);
            assert!(!super::path().exists(), "empty store is deleted");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
