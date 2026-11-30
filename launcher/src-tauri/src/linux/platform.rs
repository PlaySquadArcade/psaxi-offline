//! Linux (Steam Deck): runs the Windows game through Steam's Proton, or Wine
//! when no Proton is installed. The game gets its own prefix in the
//! launcher's data folder.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::Serialize;

use crate::config;

/// A way to run the Windows game: a Proton build or Wine.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Runner {
    pub name: String,
    pub path: String,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// Steam installs (native and Flatpak) that exist on this machine.
fn steam_roots() -> Vec<PathBuf> {
    let h = home();
    let mut seen = BTreeSet::new();
    [
        h.join(".steam/steam"),
        h.join(".local/share/Steam"),
        h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
    .into_iter()
    .filter(|p| p.is_dir())
    .filter(|p| seen.insert(fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
    .collect()
}

/// Steam library folders of a Steam install (internal storage, SD card...).
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut libs = vec![root.to_path_buf()];
    if let Ok(vdf) = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
        for line in vdf.lines() {
            let parts: Vec<&str> = line.split('"').collect();
            // Lines look like:  "path"    "/run/media/mmcblk0p1"
            if parts.len() >= 4 && parts[1] == "path" {
                let p = PathBuf::from(parts[3]);
                if p.is_dir() && !libs.contains(&p) {
                    libs.push(p);
                }
            }
        }
    }
    libs
}

/// Sort key: Proton Experimental first, then newest numbered Proton, then the rest.
fn rank(name: &str) -> (u8, Vec<u32>) {
    let nums: Vec<u32> = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    let group = if name.contains("Experimental") {
        0
    } else if name.starts_with("Proton") {
        1
    } else {
        2
    };
    (group, nums)
}

/// Every Proton build found, best first, then Wine if it's installed.
pub fn runners() -> Vec<Runner> {
    let mut found: Vec<Runner> = Vec::new();
    for root in steam_roots() {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for lib in libraries(&root) {
            if let Ok(rd) = fs::read_dir(lib.join("steamapps/common")) {
                dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| {
                    p.file_name().map_or(false, |n| n.to_string_lossy().starts_with("Proton"))
                }));
            }
        }
        if let Ok(rd) = fs::read_dir(root.join("compatibilitytools.d")) {
            dirs.extend(rd.flatten().map(|e| e.path()));
        }
        for d in dirs {
            let proton = d.join("proton");
            if proton.is_file() && !found.iter().any(|r| Path::new(&r.path) == proton) {
                let name = d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                found.push(Runner { name, path: proton.display().to_string() });
            }
        }
    }
    found.sort_by(|a, b| {
        let (ga, na) = rank(&a.name);
        let (gb, nb) = rank(&b.name);
        ga.cmp(&gb).then(nb.cmp(&na))
    });
    if let Some(wine) = which("wine") {
        found.push(Runner { name: "Wine".into(), path: wine.display().to_string() });
    }
    found
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?
        .to_string_lossy()
        .split(':')
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

/// Steam Deck hardware (LCD "Jupiter" or OLED "Galileo").
fn is_steam_deck() -> bool {
    let read = |f: &str| fs::read_to_string(format!("/sys/class/dmi/id/{f}")).map(|s| s.trim().to_string()).unwrap_or_default();
    std::env::var("SteamDeck").is_ok_and(|v| v == "1")
        || (read("board_vendor") == "Valve" && matches!(read("product_name").as_str(), "Jupiter" | "Galileo"))
}

/// Game settings for the Steam Deck when the player hasn't set them: the
/// client's defaults (1920x1080, 2048 background, smooth animation) render
/// far more than the Deck's 1280x800 screen shows and cost a lot of frame rate.
pub fn device_game_defaults() -> &'static [(&'static str, &'static str)] {
    const DECK: &[(&str, &str)] = &[
        ("0001", "1280"), ("0002", "800"),   // window resolution
        ("0037", "1280"), ("0038", "800"),   // UI resolution
        ("0003", "1024"), ("0004", "1024"),  // background resolution
        ("0034", "2"),                       // borderless window (gamescope fills the screen)
        ("0011", "1"),                       // environment animation: normal
    ];
    if is_steam_deck() { DECK } else { &[] }
}

/// Running inside gamescope, Steam Deck Game Mode's compositor.
pub fn in_gamescope() -> bool {
    std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.eq_ignore_ascii_case("gamescope"))
}

/// Number of running game windows (xiloader.exe hosts the game).
pub fn game_count() -> usize {
    let Ok(rd) = fs::read_dir("/proc") else { return 0 };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter(|e| {
            fs::read(e.path().join("cmdline"))
                .map(|c| {
                    // argv[0] only: the Windows path of the program Wine is running.
                    let argv0 = c.split(|&b| b == 0).next().unwrap_or(&[]);
                    String::from_utf8_lossy(argv0).to_ascii_lowercase().ends_with("xiloader.exe")
                })
                .unwrap_or(false)
        })
        .count()
}

/// Ashita's default window position is fine on Linux.
pub fn screen_size() -> Option<(i64, i64)> {
    None
}

/// A path as the game sees it: Wine maps the Linux root to drive Z:.
pub fn game_path(path: &Path) -> String {
    format!("Z:{}", path.display().to_string().replace('/', "\\"))
}

/// Variables set by the AppImage for the launcher's own GTK/WebKit; the game
/// must not inherit them.
const APPIMAGE_VARS: [&str; 13] = [
    "APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME", "GDK_PIXBUF_MODULE_FILE", "GIO_MODULE_DIR",
    "GI_TYPELIB_PATH", "GSETTINGS_SCHEMA_DIR", "GTK_DATA_PREFIX", "GTK_EXE_PREFIX", "GTK_IM_MODULE_FILE", "GTK_PATH",
];

/// Path-list variables cleaned of AppImage and Steam Runtime entries.
const PATH_LISTS: [&str; 3] = ["PATH", "LD_LIBRARY_PATH", "XDG_DATA_DIRS"];

fn foreign_entry(entry: &str, appdir: Option<&str>) -> bool {
    appdir.is_some_and(|a| !a.is_empty() && entry.starts_with(a))
        || entry.contains("steam-runtime")
        || entry.contains("/ubuntu12_32")
        || entry.contains("/ubuntu12_64")
}

/// Environment changes for the runner: (name, Some(value)) to set,
/// (name, None) to remove. Launched from Steam (Game Mode) or the AppImage,
/// the environment carries Python and library settings that break Proton's
/// Python script ("No module named 'encodings'") and Wine.
pub fn runner_env(vars: &[(String, String)]) -> Vec<(String, Option<String>)> {
    let appdir = vars.iter().find(|(k, _)| k == "APPDIR").map(|(_, v)| v.as_str());
    let mut out = Vec::new();
    for (k, v) in vars {
        if k.starts_with("PYTHON") || APPIMAGE_VARS.contains(&k.as_str()) {
            out.push((k.clone(), None));
        } else if PATH_LISTS.contains(&k.as_str()) {
            let kept: Vec<&str> = v.split(':').filter(|e| !e.is_empty() && !foreign_entry(e, appdir)).collect();
            if kept.len() != v.split(':').filter(|e| !e.is_empty()).count() {
                out.push((k.clone(), (!kept.is_empty()).then(|| kept.join(":"))));
            }
        }
    }
    out
}

/// Starts Ashita-cli with the chosen runner (or the best one found).
pub fn start_ashita(game: &Path, data_dir: &Path, runner: Option<&str>) -> Result<(), String> {
    let all = runners();
    let chosen = match runner.filter(|r| !r.trim().is_empty()) {
        Some(path) if Path::new(path).is_file() => Runner { name: path.to_string(), path: path.to_string() },
        _ => all.first().cloned().ok_or(
            "Proton wasn't found. In Steam (Desktop Mode), search your Library for \"Proton Experimental\" and install it, then press Play again.",
        )?,
    };

    let prefix = data_dir.join("prefix");
    fs::create_dir_all(&prefix).map_err(|e| format!("Could not create {}: {e}", prefix.display()))?;
    let mut log = fs::File::create(data_dir.join("game-launch.log")).map_err(|e| e.to_string())?;

    let exe = game.join("Ashita-cli.exe");
    let python = Path::new("/usr/bin/python3");
    let mut cmd = if chosen.path.ends_with("/proton") {
        let steam = steam_roots().into_iter().next().unwrap_or_else(|| home().join(".steam/steam"));
        // Run Proton's script with the system Python, not whatever python3
        // comes first on Steam's PATH.
        let mut c = if python.is_file() {
            let mut c = Command::new(python);
            c.arg(&chosen.path);
            c
        } else {
            Command::new(&chosen.path)
        };
        c.arg("run")
            .env("STEAM_COMPAT_DATA_PATH", &prefix)
            .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", steam);
        c
    } else {
        let mut c = Command::new(&chosen.path);
        c.env("WINEPREFIX", prefix.join("pfx"));
        c
    };

    let vars: Vec<(String, String)> = std::env::vars_os()
        .map(|(k, v): (OsString, OsString)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .collect();
    let changes = runner_env(&vars);
    for (k, v) in &changes {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }

    // What the game was started with, for troubleshooting (no secrets here).
    let _ = writeln!(log, "runner: {} ({})", chosen.name, chosen.path);
    let _ = writeln!(log, "python: {}", if python.is_file() { "/usr/bin/python3" } else { "from PATH" });
    let _ = writeln!(log, "prefix: {}", prefix.display());
    for (k, v) in &changes {
        let _ = writeln!(log, "env {k}: {}", v.as_deref().unwrap_or("(removed)"));
    }
    let _ = writeln!(log, "---");
    let log_err = log.try_clone().map_err(|e| e.to_string())?;

    cmd.arg(&exe)
        .arg(config::BOOT_GENERATED)
        .current_dir(game)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start the game with {}: {e}", chosen.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wine_paths() {
        assert_eq!(game_path(Path::new("/home/deck/Games/PSAXI")), "Z:\\home\\deck\\Games\\PSAXI");
    }

    #[test]
    fn cleans_runner_environment() {
        let v = |k: &str, val: &str| (k.to_string(), val.to_string());
        let vars = vec![
            v("APPDIR", "/tmp/.mount_abc"),
            v("PYTHONHOME", "/x"),
            v("PYTHONPATH", "/y"),
            v("GTK_PATH", "/tmp/.mount_abc/usr/lib/gtk-3.0"),
            v("PATH", "/home/deck/.local/share/Steam/ubuntu12_32/steam-runtime/amd64/usr/bin:/usr/bin:/bin"),
            v("LD_LIBRARY_PATH", "/home/deck/.local/share/Steam/ubuntu12_32/steam-runtime/lib"),
            v("XDG_DATA_DIRS", "/tmp/.mount_abc/usr/share:/usr/share"),
            v("HOME", "/home/deck"),
            v("LD_PRELOAD", "/home/deck/.local/share/Steam/ubuntu12_64/gameoverlayrenderer.so"),
        ];
        let out = runner_env(&vars);
        let get = |k: &str| out.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("PYTHONHOME"), Some(None));
        assert_eq!(get("PYTHONPATH"), Some(None));
        assert_eq!(get("APPDIR"), Some(None));
        assert_eq!(get("GTK_PATH"), Some(None));
        assert_eq!(get("PATH"), Some(Some("/usr/bin:/bin".to_string())));
        assert_eq!(get("LD_LIBRARY_PATH"), Some(None));
        assert_eq!(get("XDG_DATA_DIRS"), Some(Some("/usr/share".to_string())));
        assert_eq!(get("HOME"), None, "untouched");
        assert_eq!(get("LD_PRELOAD"), None, "Steam overlay stays");
    }

    #[test]
    fn proton_order() {
        let mut names = vec!["GE-Proton9-20", "Proton 8.0", "Proton - Experimental", "Proton 9.0 (Beta)"];
        names.sort_by(|a, b| {
            let (ga, na) = rank(a);
            let (gb, nb) = rank(b);
            ga.cmp(&gb).then(nb.cmp(&na))
        });
        assert_eq!(names, vec!["Proton - Experimental", "Proton 9.0 (Beta)", "Proton 8.0", "GE-Proton9-20"]);
    }
}
