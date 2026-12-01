mod auth;
mod client_update;
mod config;
mod launch;
mod mods;
mod registry;
mod server;
mod settings;
mod status;

// Windows-only features; Linux (Steam Deck) gets stand-ins with the same API.
#[cfg(windows)]
mod controllers;
#[cfg(not(windows))]
#[path = "linux/controllers.rs"]
mod controllers;
#[cfg(windows)]
mod ffxi_tools;
#[cfg(not(windows))]
#[path = "linux/ffxi_tools.rs"]
mod ffxi_tools;
#[cfg(windows)]
mod platform;
#[cfg(not(windows))]
#[path = "linux/platform.rs"]
mod platform;
#[cfg(windows)]
mod volume;
#[cfg(not(windows))]
#[path = "linux/volume.rs"]
mod volume;

/// Ashita's Wine fixes, published as a package and installed only on Linux.
const LINUX_PACKAGE: (&str, &str) = ("winefix", "Steam Deck support");

use std::{collections::BTreeMap, fs, path::{Path, PathBuf}};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_dialog::DialogExt;

use settings::Settings;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LauncherState {
    settings: Settings,
    has_saved_password: bool,
    game_dir_error: Option<String>,
    default_server: &'static str,
    fps_min: u16,
    fps_max: u16,
    /// Optional mods with their state (Mods tab).
    mods: Vec<mods::ModInfo>,
    /// "windows" or "linux": the UI hides what a platform can't do.
    platform: &'static str,
    /// Linux: Proton builds / Wine found to run the game with, best first.
    runners: Vec<platform::Runner>,
    /// Steam Deck Game Mode: the launcher always closes once the game starts.
    gamescope: bool,
    /// Launcher keeps its data next to itself (portable zip).
    portable: bool,
    /// Boot configs found in the client's config/boot folder.
    boot_profiles: Vec<String>,
    default_client_source: &'static str,
    default_release_source: &'static str,
    /// Address the game logs in to for the current mode.
    login_address: String,
}

fn run_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("run"))
}

/// Runs blocking work (network, file system, dialogs) off the main thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn get_state(app: AppHandle) -> LauncherState {
    let s = settings::load(&app);
    let game_dir_error = match &s.game_dir {
        Some(dir) => launch::validate_game_dir(dir).err(),
        None => Some("Link your FFXI client folder (or download one) in Settings to get started.".into()),
    };
    let game = s.game_dir.as_ref().map(PathBuf::from);
    let mods = mods::MODS
        .iter()
        .map(|m| mods::ModInfo {
            id: m.id,
            name: m.name,
            description: m.description,
            size: m.size,
            credit: m.credit,
            enabled: s.mods.contains(m.id),
            installed_version: game.as_deref().and_then(|g| client_update::installed_version(g, Some(m.id))),
            files_present: game.as_deref().is_some_and(|g| m.files_present(g)),
        })
        .collect();
    let boot_profiles = game.as_deref().map(launch::boot_profiles).unwrap_or_default();
    LauncherState {
        portable: server::portable_root().is_some(),
        boot_profiles,
        default_client_source: config::DEFAULT_CLIENT_SOURCE,
        default_release_source: config::DEFAULT_RELEASE_SOURCE,
        login_address: server::login_address(&s),
        mods,
        has_saved_password: s.remember_password && settings::saved_password(&s.username).is_some(),
        settings: s,
        game_dir_error,
        default_server: config::DEFAULT_SERVER,
        fps_min: config::FPS_MIN,
        fps_max: config::FPS_MAX,
        platform: if cfg!(windows) { "windows" } else { "linux" },
        runners: platform::runners(),
        gamescope: platform::in_gamescope(),
    }
}

#[tauri::command]
fn save_settings(app: AppHandle, new_settings: Settings) -> Result<(), String> {
    let fps = new_settings.frame_rate();
    if fps != 0 && !(config::FPS_MIN..=config::FPS_MAX).contains(&fps) {
        return Err(format!("Frame rate must be between {} and {} FPS.", config::FPS_MIN, config::FPS_MAX));
    }
    registry::validate(&new_settings.game_registry)?;
    for (k, v) in &new_settings.server_env {
        if !server::preset::valid_env_name(k) || !server::preset::valid_env_value(v) {
            return Err(format!("Invalid server setting {k}."));
        }
    }
    for url in [&new_settings.client_source, &new_settings.release_source] {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(format!("{url:?} is not a web address (http:// or https://)."));
        }
    }
    let old = settings::load(&app);
    if !new_settings.remember_password && old.remember_password {
        settings::forget_password(&old.username);
    }
    settings::save(&app, &new_settings)
}

/// The client's own FFXI settings (from config/boot/psaxi.ini) for the keys
/// the launcher manages; the Game settings tab shows these as defaults.
#[tauri::command]
fn get_game_defaults(app: AppHandle) -> Result<BTreeMap<String, String>, String> {
    let s = settings::load(&app);
    let dir = s.game_dir.ok_or("Choose your game folder in Settings first.")?;
    let template = launch::boot_template(Path::new(&dir), s.boot_profile.as_deref())?;
    let mut defaults = registry::managed(launch::section_values(&template, registry::SECTION));
    // What the launcher uses on this device (Steam Deck) unless the player changes it.
    for (k, v) in platform::device_game_defaults() {
        defaults.insert(k.to_string(), v.to_string());
    }
    Ok(defaults)
}

#[tauri::command]
async fn list_controllers() -> Result<Vec<controllers::Controller>, String> {
    blocking(controllers::list).await?
}

/// Opens FFXI's gamepad tool (if `run`), then copies the gamepad settings it
/// saved in the real registry into the launcher's game settings.
#[tauri::command]
async fn import_ffxi_pad_settings(app: AppHandle, run: bool) -> Result<BTreeMap<String, String>, String> {
    let s = settings::load(&app);
    let game_dir = s.game_dir.clone().ok_or("Choose your game folder first.")?;
    let found = blocking(move || -> Result<BTreeMap<String, String>, String> {
        if run {
            ffxi_tools::run_pad_tool(&game_dir)?;
        }
        Ok(ffxi_tools::read_pad_settings())
    })
    .await??;
    if found.is_empty() {
        return Err("No settings from the FFXI gamepad tool were found. Open it, set up your controller and press OK.".into());
    }
    registry::validate(&found).map_err(|e| format!("The FFXI gamepad tool saved settings the launcher can't use: {e}"))?;

    let mut s = settings::load(&app);
    s.game_registry.extend(found.clone());
    settings::save(&app, &s)?;
    Ok(found)
}

// ---------- updates ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LauncherUpdate {
    version: String,
    current_version: String,
    notes: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadProgress {
    done_bytes: u64,
    total_bytes: Option<u64>,
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("PSAXI-Offline/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())
}

/// Game folder for client updates: it only has to exist (it may be empty for
/// a first install).
fn update_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = settings::load(app).game_dir.ok_or("Choose a game folder in Settings first.")?;
    let path = PathBuf::from(dir);
    if !path.is_dir() {
        return Err("The game folder does not exist.".into());
    }
    Ok(path)
}

/// Updater for the release source in Settings (latest.json there).
fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    let source = settings::load(app).release_source;
    let url = format!("{}/latest.json", source.trim_end_matches('/'));
    let url = url.parse().map_err(|e| format!("Invalid release address {url}: {e}"))?;
    app.updater_builder().endpoints(vec![url]).map_err(|e| e.to_string())?.build().map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_launcher_update(app: AppHandle) -> Result<Option<LauncherUpdate>, String> {
    let update = updater(&app)?.check().await.map_err(|e| e.to_string())?;
    Ok(update.map(|u| LauncherUpdate { version: u.version.clone(), current_version: u.current_version.clone(), notes: u.body.clone() }))
}

/// Downloads the signed launcher installer, runs it, and restarts.
#[tauri::command]
async fn install_launcher_update(app: AppHandle) -> Result<(), String> {
    let update = updater(&app)?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("The launcher is already up to date.")?;
    let mut done = 0u64;
    let handle = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                done += chunk as u64;
                let _ = handle.emit("launcher-update-progress", DownloadProgress { done_bytes: done, total_bytes: total });
            },
            || {},
        )
        .await
        .map_err(|e| format!("Launcher update failed: {e}"))?;
    app.restart();
}

/// Update state of the game folder: base client plus, when enabled, HD textures.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientStatus {
    // Totals across everything that will be installed (what Play waits for).
    version: String,
    notes: String,
    files: usize,
    bytes: u64,
    deletes: usize,
    installed_version: Option<String>,
    /// Pending downloads per enabled mod (included in the totals above).
    mods: Vec<ModStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModStatus {
    id: &'static str,
    name: &'static str,
    files: usize,
    bytes: u64,
    installed_version: Option<String>,
}

/// The packages to keep current: (package, progress label).
fn packages(app: &AppHandle) -> Vec<(Option<&'static str>, &'static str)> {
    let s = settings::load(app);
    let mut list = vec![(None, "Game files")];
    if cfg!(target_os = "linux") {
        list.push((Some(LINUX_PACKAGE.0), LINUX_PACKAGE.1));
    }
    list.extend(mods::MODS.iter().filter(|m| s.mods.contains(m.id)).map(|m| (Some(m.id), m.name)));
    list
}

/// Checks (and with `install`, downloads) one package.
async fn sync_package(
    app: &AppHandle,
    http: &reqwest::Client,
    dir: &std::path::Path,
    package: Option<&'static str>,
    label: &'static str,
    repair: bool,
    install: bool,
) -> Result<client_update::Plan, String> {
    let s = settings::load(app);
    let base = s.client_source.clone();
    let pubkey = s.client_pubkey.clone().filter(|k| !k.trim().is_empty()).unwrap_or_else(|| config::CLIENT_PUBKEY.to_string());
    let manifest = client_update::fetch_manifest(http, &base, &pubkey, package).await?;
    let (handle, d, m) = (app.clone(), dir.to_path_buf(), manifest.clone());
    let (needed, plan) = blocking(move || {
        client_update::plan(&d, &m, package, label, repair, |p| {
            let _ = handle.emit("client-update-progress", p);
        })
    })
    .await??;
    if install {
        let handle = app.clone();
        client_update::apply(http, &base, dir, &manifest, package, label, &needed, |p| {
            let _ = handle.emit("client-update-progress", p);
        })
        .await?;
    }
    Ok(plan)
}

/// Held while files in the game folder are checked or written, so a mod
/// download and a game update never run at the same time.
static SYNC_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn sync_all(app: &AppHandle, repair: bool, install: bool) -> Result<ClientStatus, String> {
    let _lock = SYNC_LOCK.lock().await;
    let dir = update_dir(app)?;
    let http = http_client()?;
    let mut status = ClientStatus {
        version: String::new(),
        notes: String::new(),
        files: 0,
        bytes: 0,
        deletes: 0,
        installed_version: None,
        mods: Vec::new(),
    };
    for (package, label) in packages(app) {
        let plan = sync_package(app, &http, &dir, package, label, repair, install).await?;
        status.files += plan.files;
        status.bytes += plan.bytes;
        status.deletes += plan.deletes;
        match package {
            None => {
                status.version = plan.version.clone();
                status.notes = plan.notes.clone();
                status.installed_version = if install { Some(plan.version) } else { plan.installed_version };
            }
            Some(id) => status.mods.push(ModStatus {
                id,
                name: label,
                files: plan.files,
                bytes: plan.bytes,
                installed_version: if install { Some(plan.version) } else { plan.installed_version },
            }),
        }
    }
    Ok(status)
}

/// Compares the game folder with the published client (and HD textures when
/// enabled). `repair` re-hashes every file instead of trusting the cache.
#[tauri::command]
async fn check_client_update(app: AppHandle, repair: bool) -> Result<ClientStatus, String> {
    sync_all(&app, repair, false).await
}

/// Downloads and installs every changed file of the client (and HD textures when enabled).
#[tauri::command]
async fn update_client(app: AppHandle, repair: bool) -> Result<ClientStatus, String> {
    sync_all(&app, repair, true).await
}

/// Turns an optional mod on or off (it installs/updates on the next Play).
#[tauri::command]
fn set_mod(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    mods::get(&id).ok_or_else(|| format!("Unknown mod {id:?}"))?;
    let mut s = settings::load(&app);
    if enabled {
        s.mods.insert(id);
    } else {
        s.mods.remove(&id);
    }
    settings::save(&app, &s)
}

/// Downloads (or brings up to date) one mod right away, whatever the
/// "Skip file check" setting. Returns the installed version.
#[tauri::command]
async fn install_mod(app: AppHandle, id: String) -> Result<String, String> {
    let m = mods::get(&id).ok_or_else(|| format!("Unknown mod {id:?}"))?;
    let _lock = SYNC_LOCK.lock().await;
    let dir = update_dir(&app)?;
    let http = http_client()?;
    let plan = sync_package(&app, &http, &dir, Some(m.id), m.name, false, true).await?;
    Ok(plan.version)
}

/// Deletes a mod's files and turns it off.
#[tauri::command]
async fn remove_mod(app: AppHandle, id: String) -> Result<(), String> {
    let m = mods::get(&id).ok_or_else(|| format!("Unknown mod {id:?}"))?;
    let _lock = SYNC_LOCK.lock().await;
    let dir = update_dir(&app)?;
    let path = dir.join(m.path);
    blocking(move || -> Result<(), String> {
        let removed = if path.is_dir() { fs::remove_dir_all(&path) } else if path.exists() { fs::remove_file(&path) } else { Ok(()) };
        removed.map_err(|e| format!("Could not delete {}: {e}. Close the game and try again.", path.display()))?;
        client_update::clear_installed(&dir, Some(m.id));
        Ok(())
    })
    .await??;
    let mut s = settings::load(&app);
    s.mods.remove(&id);
    settings::save(&app, &s)
}

/// Saves the game volume and applies it to the game if it is running.
/// Returns how many of the game's audio sessions were changed (0 = not running).
#[tauri::command]
async fn set_game_volume(app: AppHandle, percent: u8) -> Result<usize, String> {
    let percent = percent.min(100);
    let mut s = settings::load(&app);
    s.game_volume = Some(percent);
    settings::save(&app, &s)?;
    blocking(move || volume::set_now(percent)).await?
}

#[tauri::command]
async fn pick_game_dir(app: AppHandle) -> Result<Option<String>, String> {
    let picked = blocking(move || app.dialog().file().set_title("Select your FFXI client folder").blocking_pick_folder()).await?;
    Ok(picked.and_then(|p| p.into_path().ok()).map(|p| p.display().to_string()))
}

#[tauri::command]
fn validate_game_dir(path: String) -> Result<(), String> {
    launch::validate_game_dir(&path)
}

#[tauri::command]
async fn server_status(server: String) -> Result<status::ServerStatus, String> {
    blocking(move || status::check(&server)).await
}

/// Creates the account if it doesn't exist yet. Returns true if it was created.
#[tauri::command]
async fn ensure_account(server: String, username: String, password: String) -> Result<bool, String> {
    blocking(move || auth::ensure_account(&server, username.trim(), &password)).await?
}

#[tauri::command]
async fn create_account(server: String, username: String, password: String) -> Result<String, String> {
    blocking(move || auth::create_account(&server, username.trim(), &password)).await?
}

#[tauri::command]
async fn change_password(
    app: AppHandle,
    server: String,
    username: String,
    password: String,
    new_password: String,
    otp: String,
) -> Result<String, String> {
    let user = username.trim().to_string();
    let (u, np) = (user.clone(), new_password.clone());
    let msg = blocking(move || auth::change_password(&server, &u, &password, &np, otp.trim())).await??;

    // Keep a remembered password in sync.
    let s = settings::load(&app);
    if s.remember_password && s.username.eq_ignore_ascii_case(&user) && settings::saved_password(&user).is_some() {
        let _ = settings::store_password(&user, &new_password);
    }
    Ok(msg)
}

#[tauri::command]
async fn launch_game(
    app: AppHandle,
    username: String,
    password: String,
    otp: String,
    remember_username: bool,
    remember_password: bool,
    // false for the first window of a dual-box launch: don't close/minimize yet,
    // and don't touch the remembered (first) account.
    last_window: Option<bool>,
    second_account: Option<bool>,
) -> Result<Option<String>, String> {
    let last_window = last_window.unwrap_or(true);
    let second_account = second_account.unwrap_or(false);
    let mut s = settings::load(&app);
    let game_dir = s.game_dir.clone().ok_or("Choose your game folder in Settings first.")?;
    let username = username.trim().to_string();
    if username.is_empty() {
        return Err("Enter your username.".into());
    }

    // An empty password field means "use the remembered one".
    let password = if password.is_empty() {
        settings::saved_password(&username).ok_or("Enter your password.")?
    } else {
        password
    };

    let running = blocking(platform::game_count).await?;
    if running > 0 && !s.allow_multiple_clients && !s.dual_box {
        return Err("The game is already running. To play more than one character at once, turn on \"Allow more than one game window\" in Settings.".into());
    }

    let run_dir = run_dir(&app)?;
    let data_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let runner = s.linux_runner.clone();
    let server = server::login_address(&s);
    if server.is_empty() {
        return Err("Enter the host's address (Play > Join a LAN game).".into());
    }
    let boot_profile = s.boot_profile.clone();
    let legacy_login = s.legacy_login;
    let frame_rate = s.frame_rate();
    let enabled_mods: Vec<String> = s.mods.iter().cloned().collect();
    let game_registry = s.game_registry.clone();
    registry::validate(&game_registry)?;
    let (u, p) = (username.clone(), password.clone());
    let (cred_file, notice) = blocking(move || {
        // Which controllers are plugged in, so the gamepad isn't left scanning for a missing one.
        let attached: Option<Vec<String>> = controllers::list().ok().map(|l| l.into_iter().map(|c| c.guid).collect());
        launch::launch(&launch::LaunchRequest {
            game_dir: &game_dir,
            run_dir: &run_dir,
            data_dir: &data_dir,
            runner: runner.as_deref(),
            server: &server,
            username: &u,
            password: &p,
            otp: otp.trim(),
            frame_rate,
            game_registry: &game_registry,
            enabled_mods: &enabled_mods,
            attached_controllers: attached.as_deref(),
            boot_profile: boot_profile.as_deref(),
            legacy_login,
        })
    })
    .await??;

    // Remember choices for next time.
    if second_account {
        s.username2 = username.clone();
        let _ = settings::save(&app, &s);
        if remember_password {
            let _ = settings::store_password(&username, &password);
        }
    } else {
    if s.remember_password && !remember_password {
        settings::forget_password(&s.username);
    }
    s.remember_username = remember_username || remember_password;
    s.remember_password = remember_password;
    s.username = if s.remember_username { username.clone() } else { String::new() };
    let _ = settings::save(&app, &s);
    if remember_password {
        let _ = settings::store_password(&username, &password);
    }
    }

    // Game volume through the Windows mixer, once the game's audio starts.
    if let Some(percent) = s.game_volume {
        volume::watch_after_launch(percent);
    }

    // Remove the credentials file once xiloader has read it, then close or
    // minimize the launcher. Under gamescope (Steam Deck Game Mode) the
    // launcher always closes: while any launcher window exists, gamescope keeps
    // showing it (black) instead of the game. Steam keeps tracking the game.
    let close = last_window && (s.close_on_launch || platform::in_gamescope());
    let handle = app.clone();
    std::thread::spawn(move || {
        launch::cleanup_after_start(&cred_file, running);
        if close {
            handle.exit(0);
        }
    });
    if last_window {
        if let Some(w) = app.get_webview_window("main") {
            let _ = if close { w.hide() } else { w.minimize() };
        }
    }
    Ok(notice)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Headless server supervisor (started by the launcher window).
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "--supervise") {
        let Some(run_file) = args.get(2) else { std::process::exit(2) };
        std::process::exit(server::supervisor::main(Path::new(run_file)));
    }
    // reqwest (updates) and rustls (login server) share one TLS crypto provider.
    let _ = rustls::crypto::ring::default_provider().install_default();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            if let Ok(dir) = run_dir(app.handle()) {
                launch::purge_run_dir(&dir);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            save_settings,
            get_game_defaults,
            list_controllers,
            import_ffxi_pad_settings,
            check_launcher_update,
            install_launcher_update,
            check_client_update,
            update_client,
            set_mod,
            install_mod,
            remove_mod,
            set_game_volume,
            pick_game_dir,
            validate_game_dir,
            server_status,
            create_account,
            change_password,
            launch_game,
            ensure_account,
            server::server_overview,
            server::server_schema,
            server::server_start,
            server::local_server_status,
            server::server_stop,
            server::server_log,
            server::server_log_dir,
            server::server_check_update,
            server::server_install,
            server::server_pick_dir,
            server::server_patches,
            server::server_add_patch,
            server::server_pick_patch,
            server::server_remove_patch,
            server::open_external,
            server::scan_lan,
            server::list_accounts,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the launcher");
}
