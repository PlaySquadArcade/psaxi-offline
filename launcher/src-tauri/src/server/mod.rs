//! PSAXI-Offline: the local LandSandBoat server the launcher installs, starts
//! and stops. The server runs in a separate headless supervisor process
//! (`--supervise`, see supervisor.rs) so it keeps running when the launcher
//! window closes.

pub mod bundle;
pub mod db;
pub mod lan;
pub mod preset;
pub mod proc;
pub mod patch;
pub mod supervisor;

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::settings::{self, Settings};

/// Local ports (LandSandBoat's own ports are its defaults: 54001, 54002,
/// 54230, 54231; the client expects those).
pub const DB_PORT: u16 = 54306;
pub const CONTROL_PORT: u16 = 54390;
pub const WEB_PORT: u16 = 54380;

/// Public half of the PSAXI-Offline release signing key (tauri.conf.json
/// plugins.updater.pubkey); server releases are signed with it too.
pub const RELEASE_PUBKEY: &str = include_str!("../../release-pubkey.txt");

// ---------- paths ----------

/// Folder of the launcher program (the AppImage file's folder on Linux).
fn program_dir() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        return PathBuf::from(appimage).parent().map(Path::to_path_buf);
    }
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// Portable install: the program sits next to `portable.txt` or a `server/`
/// bundle, and keeps all its data next to itself.
pub fn portable_root() -> Option<PathBuf> {
    let dir = program_dir()?;
    (dir.join("portable.txt").is_file() || dir.join("server").join("bundle.json").is_file()).then_some(dir)
}

/// Where settings, the database and logs live.
pub fn data_root(app: &AppHandle) -> Result<PathBuf, String> {
    match portable_root() {
        Some(root) => Ok(root.join("data")),
        None => app.path().app_local_data_dir().map_err(|e| e.to_string()),
    }
}

pub fn default_bundle_dir(app: &AppHandle) -> Result<PathBuf, String> {
    match portable_root() {
        Some(root) => Ok(root.join("server")),
        None => Ok(data_root(app)?.join("server")),
    }
}

pub fn bundle_dir(app: &AppHandle, s: &Settings) -> Result<PathBuf, String> {
    match s.server_dir.as_deref().filter(|d| !d.trim().is_empty()) {
        Some(d) => Ok(PathBuf::from(d)),
        None => default_bundle_dir(app),
    }
}

/// Database, logs, run.json.
pub fn server_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let d = data_root(app)?.join("server-data");
    fs::create_dir_all(&d).map_err(|e| format!("Could not create {}: {e}", d.display()))?;
    Ok(d)
}

// ---------- settings -> run config ----------

/// The value every server setting gets: player override, else PSA preset.
/// Settings in neither, and overrides set to "" ("use LandSandBoat's
/// default"), are left out.
pub fn effective_env(s: &Settings) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = preset::PSA_PRESET.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    for (k, v) in &s.server_env {
        if !preset::valid_env_name(k) || !preset::valid_env_value(v) {
            continue;
        }
        if v.trim().is_empty() {
            env.remove(k);
        } else {
            env.insert(k.clone(), v.clone());
        }
    }
    env
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleEntry {
    pub id: String,
    pub file: String,
    pub name: String,
    pub description: String,
    pub required: bool,
    pub enabled: bool,
    /// Tunables ({env, default, description, min, max}), set as PSAXI_* settings.
    pub settings: Vec<serde_json::Value>,
}

/// PSA XI modules in the bundle (schema/modules.json, else the psaxi folder).
pub fn modules(bundle: &Path, s: &Settings) -> Vec<ModuleEntry> {
    let mut out = Vec::new();
    let listed: Option<Vec<serde_json::Value>> =
        fs::read_to_string(bundle.join("schema").join("modules.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    if let Some(list) = listed {
        for m in list {
            let id = m["id"].as_str().unwrap_or_default().to_string();
            if id.is_empty() {
                continue;
            }
            let required = m["required"].as_bool().unwrap_or(false);
            out.push(ModuleEntry {
                file: m["file"].as_str().map(str::to_string).unwrap_or_else(|| format!("psaxi/{id}.lua")),
                name: m["name"].as_str().unwrap_or(&id).to_string(),
                description: m["description"].as_str().unwrap_or_default().to_string(),
                required,
                enabled: required || !s.disabled_modules.contains(&id),
                settings: m["settings"].as_array().cloned().unwrap_or_default(),
                id,
            });
        }
    } else if let Ok(rd) = fs::read_dir(bundle.join("lsb").join("modules").join("psaxi")) {
        let mut files: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".lua")).collect();
        files.sort();
        for f in files {
            let id = f.trim_end_matches(".lua").to_string();
            let required = id == "web_bridge";
            out.push(ModuleEntry {
                file: format!("psaxi/{f}"),
                name: id.replace('_', " "),
                description: String::new(),
                required,
                enabled: required || !s.disabled_modules.contains(&id),
                settings: Vec::new(),
                id,
            });
        }
    }
    out
}

/// Address other PCs reach this one at (Host mode).
pub fn host_address(s: &Settings) -> String {
    s.host_ip.clone().filter(|ip| !ip.trim().is_empty()).or_else(|| lan::local_ips().into_iter().next()).unwrap_or_else(|| "127.0.0.1".into())
}

/// The address the game client logs in to for the current mode.
pub fn login_address(s: &Settings) -> String {
    match s.mode.as_str() {
        "join" => s.join_address.trim().to_string(),
        "host" => host_address(s),
        _ => "127.0.0.1".into(),
    }
}

fn run_config(app: &AppHandle, s: &Settings) -> Result<supervisor::RunConfig, String> {
    let bundle = bundle_dir(app, s)?;
    let info = bundle::validate(&bundle)?;
    let mode = if s.mode == "host" { "host" } else { "solo" };
    Ok(supervisor::RunConfig {
        bundle_version: info.version,
        data_dir: server_data_dir(app)?,
        db_port: DB_PORT,
        control_port: CONTROL_PORT,
        mode: mode.into(),
        zone_ip: if mode == "host" { host_address(s) } else { "127.0.0.1".into() },
        server_name: if s.server_name.trim().is_empty() { "PSAXI-Offline".into() } else { s.server_name.trim().chars().take(30).collect() },
        env: effective_env(s),
        modules: modules(&bundle, s).into_iter().filter(|m| m.enabled).map(|m| m.file).collect(),
        web_enabled: s.web_enabled,
        web_port: WEB_PORT,
        gm_level: s.gm_level.min(5),
        auto_stop: s.auto_stop,
        client_dir: s.game_dir.clone(),
        bundle_dir: bundle,
    })
}

// ---------- commands ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub portable: bool,
    pub bundle_dir: String,
    pub data_dir: String,
    pub bundle: Option<bundle::BundleInfo>,
    pub bundle_error: Option<String>,
    pub status: Option<supervisor::Status>,
    pub lan_ips: Vec<String>,
    pub login_address: String,
    pub web_port: u16,
    pub platform: &'static str,
}

#[tauri::command]
pub async fn server_overview(app: AppHandle) -> Result<Overview, String> {
    let s = settings::load(&app);
    let dir = bundle_dir(&app, &s)?;
    let data = server_data_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (bundle, bundle_error) = match bundle::validate(&dir) {
            Ok(i) => (Some(i), None),
            Err(e) => (None, Some(e)),
        };
        Overview {
            portable: portable_root().is_some(),
            bundle_dir: dir.display().to_string(),
            data_dir: data.display().to_string(),
            bundle,
            bundle_error,
            status: supervisor::status(CONTROL_PORT),
            lan_ips: lan::local_ips(),
            login_address: login_address(&s),
            web_port: WEB_PORT,
            platform: bundle::PLATFORM,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    /// schema/settings.json of the bundle (every LandSandBoat setting).
    pub settings: serde_json::Value,
    pub modules: Vec<ModuleEntry>,
    pub preset: BTreeMap<String, String>,
    pub retail_extras: BTreeMap<String, String>,
}

#[tauri::command]
pub fn server_schema(app: AppHandle) -> Result<Schema, String> {
    let s = settings::load(&app);
    let dir = bundle_dir(&app, &s)?;
    let settings = fs::read_to_string(dir.join("schema").join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(serde_json::Value::Array(Vec::new()));
    Ok(Schema {
        settings,
        modules: modules(&dir, &s),
        preset: preset::PSA_PRESET.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        retail_extras: preset::RETAIL_EXTRAS.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    })
}

/// Program that runs the supervisor: this launcher (the AppImage itself on
/// Linux, since the mounted copy disappears when the window closes).
fn supervisor_program() -> Result<PathBuf, String> {
    if let Some(a) = std::env::var_os("APPIMAGE") {
        return Ok(PathBuf::from(a));
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

/// Starts the server (no-op if it is already running). Returns once the
/// supervisor answers; the server itself takes a while longer to be ready.
#[tauri::command]
pub async fn server_start(app: AppHandle) -> Result<(), String> {
    if supervisor::status(CONTROL_PORT).is_some_and(|st| !matches!(st.phase.as_str(), "stopped" | "error")) {
        return Ok(());
    }
    let s = settings::load(&app);
    if s.mode == "join" {
        return Err("In Join mode the server runs on the host's PC.".into());
    }
    let cfg = run_config(&app, &s)?;
    let run_file = cfg.data_dir.join("run.json");
    let json = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
    // Holds the DB login only indirectly (it's in db-login.json); still private.
    db::write_private(&run_file, &json)?;
    let program = supervisor_program()?;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        // Wait out a supervisor that is just exiting (it holds the control port).
        let until = Instant::now() + Duration::from_secs(25);
        while supervisor::status(CONTROL_PORT).is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
        }
        let mut cmd = proc::detached_command(&program);
        cmd.arg("--supervise").arg(&run_file);
        cmd.spawn().map_err(|e| format!("Could not start the server: {e}"))?;
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            if supervisor::status(CONTROL_PORT).is_some() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let log = supervisor::log_dir(&cfg.data_dir).join("supervisor.log");
        Err(format!(
            "The server did not start. {}",
            fs::read_to_string(&log).map(|t| t.lines().last().unwrap_or_default().to_string()).unwrap_or_default()
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn local_server_status() -> Option<supervisor::Status> {
    tauri::async_runtime::spawn_blocking(|| supervisor::status(CONTROL_PORT)).await.ok().flatten()
}

/// Asks the server to stop and waits (up to a minute) until it has.
#[tauri::command]
pub async fn server_stop() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        if supervisor::control(CONTROL_PORT, "stop").is_none() {
            return Ok(());
        }
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            if supervisor::status(CONTROL_PORT).is_none() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Err("The server is taking a long time to stop. It will finish on its own.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The last `max_bytes` of a process log (supervisor, mariadb, xi_map, ...).
#[tauri::command]
pub fn server_log(app: AppHandle, name: String, max_bytes: Option<u64>) -> Result<String, String> {
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.') || name.contains("..") {
        return Err("bad log name".into());
    }
    let dir = supervisor::log_dir(&server_data_dir(&app)?);
    let file = if name.contains('.') { dir.join(&name) } else { dir.join(format!("{name}.log")) };
    let mut f = match fs::File::open(&file) {
        Ok(f) => f,
        Err(_) => return Ok(String::new()),
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let max = max_bytes.unwrap_or(64 * 1024).min(1 << 20);
    if len > max {
        let _ = f.seek(SeekFrom::Start(len - max));
    }
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[tauri::command]
pub fn server_log_dir(app: AppHandle) -> Result<String, String> {
    Ok(supervisor::log_dir(&server_data_dir(&app)?).display().to_string())
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("PSAXI-Offline/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())
}

/// Compares dotted version strings numerically ("2026.11.29.1" style).
pub fn newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| v.trim_start_matches('v').split(['.', '-', '+']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parse(candidate) > parse(current)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerUpdate {
    pub installed: Option<String>,
    pub latest: bundle::ReleaseInfo,
    pub available: bool,
}

#[tauri::command]
pub async fn server_check_update(app: AppHandle) -> Result<ServerUpdate, String> {
    let s = settings::load(&app);
    let installed = bundle::read_info(&bundle_dir(&app, &s)?).map(|i| i.version);
    let latest = bundle::latest(&http_client()?, &s.release_source, RELEASE_PUBKEY).await?;
    let available = installed.as_deref().is_none_or(|v| newer(&latest.version, v));
    Ok(ServerUpdate { installed, latest, available })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallProgress {
    phase: &'static str,
    done: u64,
    total: u64,
}

/// Downloads and installs the newest server bundle from the release source.
#[tauri::command]
pub async fn server_install(app: AppHandle) -> Result<bundle::BundleInfo, String> {
    if supervisor::status(CONTROL_PORT).is_some() {
        return Err("Stop the server first.".into());
    }
    let s = settings::load(&app);
    let target = bundle_dir(&app, &s)?;
    let http = http_client()?;
    let release = bundle::latest(&http, &s.release_source, RELEASE_PUBKEY).await?;
    let parent = target.parent().ok_or("bad server folder")?.to_path_buf();
    fs::create_dir_all(&parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
    let archive = parent.join(&release.file);
    let handle = app.clone();
    let mut last = Instant::now() - Duration::from_secs(1);
    bundle::download(&http, &s.release_source, &release, &archive, move |done, total| {
        if last.elapsed() > Duration::from_millis(200) || done == total {
            last = Instant::now();
            let _ = handle.emit("server-install-progress", InstallProgress { phase: "download", done, total });
        }
    })
    .await?;
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut last = Instant::now() - Duration::from_secs(1);
        let r = bundle::install_archive(&archive, &target, |done, total| {
            if last.elapsed() > Duration::from_millis(200) {
                last = Instant::now();
                let _ = handle.emit("server-install-progress", InstallProgress { phase: "extract", done, total });
            }
        });
        let _ = fs::remove_file(&archive);
        r
    })
    .await
    .map_err(|e| e.to_string())?;
    result
}

/// Points the launcher at a server bundle folder that is already on disk.
#[tauri::command]
pub async fn server_pick_dir(app: AppHandle) -> Result<Option<String>, String> {
    let handle = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || handle.dialog().file().set_title("Select the PSAXI-Offline server folder").blocking_pick_folder())
        .await
        .map_err(|e| e.to_string())?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    bundle::validate(&path)?;
    let mut s = settings::load(&app);
    s.server_dir = Some(path.display().to_string());
    settings::save(&app, &s)?;
    Ok(Some(path.display().to_string()))
}

/// Queued and applied server patches, plus where to drop them by hand.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Patches {
    pub dir: String,
    pub backups_dir: String,
    pub patches: Vec<patch::PatchInfo>,
}

#[tauri::command]
pub fn server_patches(app: AppHandle) -> Result<Patches, String> {
    let data = server_data_dir(&app)?;
    let dir = patch::patches_dir(&data);
    let _ = fs::create_dir_all(&dir);
    Ok(Patches { dir: dir.display().to_string(), backups_dir: patch::backups_dir(&data).display().to_string(), patches: patch::list(&data) })
}

/// Checks a patch .zip (dropped on the window or picked) and queues it for the next start.
#[tauri::command]
pub async fn server_add_patch(app: AppHandle, path: String) -> Result<patch::PatchInfo, String> {
    let data = server_data_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || patch::queue(Path::new(&path), &data)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn server_pick_patch(app: AppHandle) -> Result<Option<patch::PatchInfo>, String> {
    let handle = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        handle.dialog().file().set_title("Select a PSAXI-Offline server patch").add_filter("Server patch", &["zip"]).blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    server_add_patch(app, path.display().to_string()).await.map(Some)
}

/// Removes a patch that has not been applied yet.
#[tauri::command]
pub fn server_remove_patch(app: AppHandle, file: String) -> Result<(), String> {
    let dir = patch::patches_dir(&server_data_dir(&app)?);
    let p = Path::new(&file);
    if p.parent() != Some(dir.as_path()) {
        return Err("Only queued patches can be removed.".into());
    }
    fs::remove_file(p).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_external(target: String) -> Result<(), String> {
    let ok = target.starts_with("http://") || target.starts_with("https://") || Path::new(&target).is_dir();
    if !ok {
        return Err("Can only open web pages and folders.".into());
    }
    proc::open_external(&target)
}

#[tauri::command]
pub async fn scan_lan() -> Result<Vec<lan::LanHost>, String> {
    tauri::async_runtime::spawn_blocking(|| lan::scan(Duration::from_secs(4))).await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub login: String,
    pub characters: Vec<String>,
}

/// Accounts and characters on the local server (it must be running).
#[tauri::command]
pub async fn list_accounts(app: AppHandle) -> Result<Vec<Account>, String> {
    let s = settings::load(&app);
    let bundle = bundle_dir(&app, &s)?;
    let data = server_data_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        if supervisor::status(CONTROL_PORT).is_none() {
            return Err("Start the server to see its accounts.".to_string());
        }
        let database = db::Db { mariadb_dir: bundle.join("mariadb"), datadir: data.join("db"), port: DB_PORT, log_dir: supervisor::log_dir(&data) };
        let out = database.sql(
            Some(db::DATABASE),
            "SELECT a.login, IFNULL(GROUP_CONCAT(c.charname ORDER BY c.charid SEPARATOR ','), '') FROM accounts a LEFT JOIN chars c ON c.accid = a.id GROUP BY a.id ORDER BY a.id;",
        )?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let mut parts = l.splitn(2, '\t');
                let login = parts.next()?.to_string();
                let chars = parts.next().unwrap_or_default();
                Some(Account { login, characters: chars.split(',').filter(|c| !c.is_empty()).map(str::to_string).collect() })
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn version_order() {
        assert!(newer("2026.11.30.1", "2026.11.29.4"));
        assert!(newer("0.2.0", "0.1.9"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(newer("v1.0.1", "1.0.0"));
    }
}
