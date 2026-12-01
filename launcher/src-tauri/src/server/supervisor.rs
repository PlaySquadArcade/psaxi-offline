//! The headless server supervisor: `PSAXI-Offline --supervise <run.json>`.
//!
//! Started by the launcher window and independent of it (so the launcher can
//! close, e.g. in Steam Deck Game Mode). It sets up and runs MariaDB, the
//! LandSandBoat processes and the dashboard, restarts processes that crash,
//! optionally stops everything once every game window has closed, and answers
//! "status" / "stop" on a localhost control port.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Child,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use super::{db, lan, patch, proc};

/// Everything the supervisor needs, written by the launcher as run.json.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunConfig {
    pub bundle_dir: PathBuf,
    pub data_dir: PathBuf,
    pub bundle_version: String,
    pub db_port: u16,
    pub control_port: u16,
    /// "solo" (this PC only) or "host" (LAN).
    pub mode: String,
    /// Address the game client is sent to for zones (zone_settings.zoneip).
    pub zone_ip: String,
    /// Name announced to the LAN.
    pub server_name: String,
    /// XI_* (and PSAXI_*) settings for every LandSandBoat process.
    pub env: BTreeMap<String, String>,
    /// modules/init.txt entries for the PSA XI modules that are on.
    pub modules: Vec<String>,
    pub web_enabled: bool,
    pub web_port: u16,
    /// gmlevel given to every character (0 = leave as is).
    pub gm_level: u8,
    /// Stop the server once every game window has been closed for a minute.
    pub auto_stop: bool,
    /// Game client folder (the dashboard reads models/icons from it).
    pub client_dir: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcStatus {
    pub name: String,
    pub label: String,
    pub running: bool,
    pub pid: Option<u32>,
    pub restarts: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// "starting", "running", "stopping", "stopped", "error"
    pub phase: String,
    pub message: String,
    pub mode: String,
    pub zone_ip: String,
    pub bundle_version: String,
    pub web_url: Option<String>,
    pub started_at: u64,
    pub ready: bool,
    pub game_windows: usize,
    pub supervisor_pid: u32,
    pub procs: Vec<ProcStatus>,
}

struct Proc {
    name: &'static str,
    label: &'static str,
    child: Option<Child>,
    restarts: u32,
    last_start: Instant,
}

const LSB_ORDER: &[(&str, &str)] = &[
    ("xi_connect", "Login server"),
    ("xi_search", "Search server"),
    ("xi_world", "World server"),
    ("xi_map", "Map server"),
];
const MAX_RESTARTS: u32 = 5;
/// How long every game window must be closed before auto-stop.
const AUTO_STOP_GRACE: Duration = Duration::from_secs(60);

pub fn log_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

struct Shared {
    status: Mutex<Status>,
    stop: AtomicBool,
}

impl Shared {
    fn set(&self, phase: &str, message: impl Into<String>) {
        let mut s = self.status.lock().unwrap();
        s.phase = phase.into();
        s.message = message.into();
    }
}

struct Logger(Mutex<fs::File>);

impl Logger {
    fn line(&self, msg: &str) {
        if let Ok(mut f) = self.0.lock() {
            let _ = writeln!(f, "[{}] {msg}", now_secs());
        }
    }
}

/// Entry point of `--supervise <run.json>`. Returns the process exit code.
pub fn main(run_file: &Path) -> i32 {
    let cfg: RunConfig = match fs::read_to_string(run_file).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("bad run file {}: {e}", run_file.display());
            return 2;
        }
    };
    let logs = log_dir(&cfg.data_dir);
    let _ = fs::create_dir_all(&logs);
    let Ok(log_file) = fs::File::create(logs.join("supervisor.log")) else { return 2 };
    let log = Logger(Mutex::new(log_file));

    // One supervisor at a time: the control port doubles as the lock.
    let listener = match TcpListener::bind(("127.0.0.1", cfg.control_port)) {
        Ok(l) => l,
        Err(e) => {
            log.line(&format!("control port {} busy ({e}); another server is already running", cfg.control_port));
            return 3;
        }
    };

    let shared = Arc::new(Shared {
        status: Mutex::new(Status {
            phase: "starting".into(),
            message: "Starting…".into(),
            mode: cfg.mode.clone(),
            zone_ip: cfg.zone_ip.clone(),
            bundle_version: cfg.bundle_version.clone(),
            web_url: None,
            started_at: now_secs(),
            ready: false,
            game_windows: 0,
            supervisor_pid: std::process::id(),
            procs: Vec::new(),
        }),
        stop: AtomicBool::new(false),
    });
    {
        let shared = shared.clone();
        std::thread::spawn(move || control_loop(listener, shared));
    }

    let job = proc::Job::new();
    let code = match run(&cfg, &shared, &log, job.as_ref()) {
        Ok(()) => {
            shared.set("stopped", "Server stopped.");
            0
        }
        Err(e) => {
            log.line(&format!("error: {e}"));
            shared.set("error", e);
            // Keep answering "status" briefly so the launcher can show the error.
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until && !shared.stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
            1
        }
    };
    log.line("supervisor exiting");
    code
}

fn control_loop(listener: TcpListener, shared: Arc<Shared>) {
    for stream in listener.incoming().flatten() {
        let _ = handle_control(stream, &shared);
    }
}

fn handle_control(stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut out = stream;
    match line.trim() {
        "status" => {
            let s = shared.status.lock().unwrap().clone();
            writeln!(out, "{}", serde_json::to_string(&s).unwrap_or_default())?;
        }
        "stop" => {
            shared.stop.store(true, Ordering::SeqCst);
            writeln!(out, "{{\"ok\":true}}")?;
        }
        _ => writeln!(out, "{{\"error\":\"unknown command\"}}")?,
    }
    Ok(())
}

/// Sends one command to a running supervisor and returns its reply.
pub fn control(port: u16, command: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    writeln!(s, "{command}").ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    Some(line)
}

pub fn status(port: u16) -> Option<Status> {
    control(port, "status").and_then(|l| serde_json::from_str(&l).ok())
}

fn stopping(shared: &Shared) -> bool {
    shared.stop.load(Ordering::SeqCst)
}

fn run(cfg: &RunConfig, shared: &Shared, log: &Logger, job: Option<&proc::Job>) -> Result<(), String> {
    let bundle = &cfg.bundle_dir;
    let lsb = bundle.join("lsb");
    let logs = log_dir(&cfg.data_dir);
    let database = db::Db {
        mariadb_dir: bundle.join("mariadb"),
        datadir: cfg.data_dir.join("db"),
        port: cfg.db_port,
        log_dir: logs.clone(),
    };

    // ---- database ----
    if !database.initialized() {
        shared.set("starting", "Setting up the database (first start)…");
        log.line("mariadb-install-db");
        database.install()?;
    }
    shared.set("starting", "Starting the database…");
    let mut mariadb = database.server_command()?;
    proc::log_to(&mut mariadb, &logs.join("mariadb.log"))?;
    let mut mariadb = mariadb.spawn().map_err(|e| format!("Could not start MariaDB: {e}"))?;
    if let Some(j) = job {
        j.assign(&mariadb);
    }
    let mut procs: Vec<Proc> = Vec::new();
    let result = (|| -> Result<(), String> {
        if !database.wait_ready(Duration::from_secs(90)) {
            return Err(format!("The database did not start. See {}", logs.join("mariadb.err").display()));
        }
        log.line("mariadb ready");
        let creds = database.ensure_login(&cfg.data_dir.join("db-login.json"))?;
        // Dropped-in patches (e.g. a live server snapshot) before the schema check,
        // so the bundle's static tables and PSA XI tweaks still apply on top.
        if patch::list(&cfg.data_dir).iter().any(|p| p.state == "pending") {
            shared.set("starting", "Applying server patches (backing up the database first)…");
            let n = patch::apply_pending(&cfg.data_dir, &database, &|l| log.line(l))?;
            log.line(&format!("{n} patch(es) applied"));
        }
        prepare_schema(cfg, &database, shared, log)?;
        apply_runtime_sql(cfg, &database)?;
        match patch::apply_overlay(&cfg.data_dir, &cfg.bundle_dir) {
            Ok(0) => {}
            Ok(n) => log.line(&format!("overlay: {n} file(s)")),
            Err(e) => log.line(&format!("overlay failed: {e}")),
        }
        write_init_txt(&cfg.bundle_dir, &lsb, &cfg.modules)?;
        write_settings_lua(&lsb, &cfg.env)?;
        if stopping(shared) {
            return Ok(());
        }

        // ---- game server ----
        let env = lsb_env(cfg, &creds);
        for (name, label) in LSB_ORDER {
            if stopping(shared) {
                return Ok(());
            }
            shared.set("starting", format!("Starting the {}…", label.to_lowercase()));
            if *name == "xi_map" {
                // The map server registers with the world server over ZMQ.
                let zmq = cfg.env.get("XI_NETWORK_ZMQ_PORT").and_then(|p| p.parse().ok()).unwrap_or(54003);
                db::port_open(zmq, Duration::from_secs(30));
            }
            let mut p = Proc { name, label, child: None, restarts: 0, last_start: Instant::now() };
            start_lsb(&mut p, cfg, &lsb, &env, &logs, job)?;
            procs.push(p);
        }
        if cfg.web_enabled {
            let mut p = Proc { name: "web", label: "Dashboard", child: None, restarts: 0, last_start: Instant::now() };
            match start_web(&mut p, cfg, &creds, &logs, job) {
                Ok(()) => {
                    shared.status.lock().unwrap().web_url = Some(format!("http://127.0.0.1:{}/", cfg.web_port));
                    procs.push(p);
                }
                Err(e) => log.line(&format!("dashboard not started: {e}")),
            }
        }
        shared.set("starting", "Loading zones (about 30 seconds)…");
        supervise(cfg, shared, log, &database, &mut procs, &lsb, &env, &creds, &logs, job)
    })();

    // ---- shutdown ----
    shared.set("stopping", "Stopping the server…");
    log.line("stopping");
    for p in procs.iter_mut().rev() {
        if let Some(c) = p.child.as_mut() {
            proc::terminate(c, Duration::from_secs(if p.name == "xi_map" { 20 } else { 8 }));
        }
    }
    database.shutdown();
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline && matches!(mariadb.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(200));
    }
    proc::terminate(&mut mariadb, Duration::from_secs(5));
    result
}

/// Network plumbing for the LandSandBoat processes. Gameplay settings go
/// through settings/psaxi_offline.lua instead (typed, so `false` stays false).
fn lsb_env(cfg: &RunConfig, creds: &db::Credentials) -> Vec<(String, String)> {
    // PSAXI_<MODULE>_<CONST>: module tunables the bundled psaxi modules read with os.getenv.
    let mut env: Vec<(String, String)> = cfg.env.iter().filter(|(k, _)| k.starts_with("PSAXI_")).map(|(k, v)| (k.clone(), v.clone())).collect();
    let bind = if cfg.mode == "host" { "0.0.0.0" } else { "127.0.0.1" };
    for (k, v) in [
        ("XI_NETWORK_SQL_HOST", "127.0.0.1".to_string()),
        ("XI_NETWORK_SQL_PORT", cfg.db_port.to_string()),
        ("XI_NETWORK_SQL_LOGIN", creds.user.clone()),
        ("XI_NETWORK_SQL_PASSWORD", creds.password.clone()),
        ("XI_NETWORK_SQL_DATABASE", db::DATABASE.to_string()),
        ("XI_NETWORK_ZMQ_IP", "127.0.0.1".to_string()),
        ("XI_NETWORK_LOGIN_DATA_IP", bind.to_string()),
        ("XI_NETWORK_LOGIN_VIEW_IP", bind.to_string()),
        ("XI_NETWORK_LOGIN_AUTH_IP", bind.to_string()),
        ("XI_MAIN_SERVER_NAME", cfg.server_name.clone()),
    ] {
        env.retain(|(ek, _)| ek != k);
        env.push((k.to_string(), v));
    }
    env
}

fn start_lsb(p: &mut Proc, cfg: &RunConfig, lsb: &Path, env: &[(String, String)], logs: &Path, job: Option<&proc::Job>) -> Result<(), String> {
    let exe = proc::exe(lsb, p.name);
    if !exe.is_file() {
        return Err(format!("{} is missing from the server bundle.", exe.display()));
    }
    let mut cmd = proc::child_command(&exe);
    cmd.current_dir(lsb);
    // Without --ip the map server listens on every interface.
    if p.name == "xi_map" && cfg.mode != "host" {
        // --ip needs --port too: the map picks its zones by (zoneip, zoneport),
        // and port 0 would match none.
        let port = cfg.env.get("XI_NETWORK_MAP_PORT").cloned().unwrap_or_else(|| "54230".into());
        cmd.arg("--ip").arg("127.0.0.1").arg("--port").arg(port);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    if cfg!(target_os = "linux") {
        // Bundled shared libraries (also set as RPATH; this is a fallback).
        cmd.env("LD_LIBRARY_PATH", lsb.join("lib"));
    }
    proc::log_to(&mut cmd, &logs.join(format!("{}.log", p.name)))?;
    let child = cmd.spawn().map_err(|e| format!("Could not start {}: {e}", p.name))?;
    if let Some(j) = job {
        j.assign(&child);
    }
    p.child = Some(child);
    p.last_start = Instant::now();
    Ok(())
}

fn start_web(p: &mut Proc, cfg: &RunConfig, creds: &db::Credentials, logs: &Path, job: Option<&proc::Job>) -> Result<(), String> {
    let web = cfg.bundle_dir.join("web");
    let node = proc::exe(&cfg.bundle_dir.join("node"), "node");
    if !node.is_file() || !web.join("server").join("index.js").is_file() {
        return Err("the dashboard is not part of this server bundle".into());
    }
    let mut cmd = proc::child_command(&node);
    cmd.arg("server/index.js").current_dir(&web);
    // AH Market and other PSAXI_* settings, then the connection details.
    for (k, v) in cfg.env.iter().filter(|(k, _)| k.starts_with("PSAXI_")) {
        cmd.env(k, v);
    }
    let mut data_dir = web.join("data").display().to_string();
    data_dir.push(std::path::MAIN_SEPARATOR);
    cmd.env("NODE_ENV", "production")
        .env("PORT", cfg.web_port.to_string())
        .env("HOST", if cfg.mode == "host" { "0.0.0.0" } else { "127.0.0.1" })
        .env("MARIADB_DATABASE", db::DATABASE)
        .env("MARIADB_USER", &creds.user)
        .env("MARIADB_PASSWORD", &creds.password)
        .env("XI_NETWORK_SQL_HOST", "127.0.0.1")
        .env("XI_NETWORK_SQL_PORT", cfg.db_port.to_string())
        .env("FFXI_PUBLIC_IP", &cfg.zone_ip)
        .env("PSAXI_SERVER_NAME", &cfg.server_name)
        .env("PSAXI_DATA_DIR", data_dir)
        .env("PSAXI_XIMESH_DIR", cfg.bundle_dir.join("lsb").join("ximeshes"));
    if let Some(dir) = &cfg.client_dir {
        cmd.env("PSAXI_CLIENT_DIR", dir);
    }
    proc::log_to(&mut cmd, &logs.join("web.log"))?;
    let child = cmd.spawn().map_err(|e| format!("could not start node: {e}"))?;
    if let Some(j) = job {
        j.assign(&child);
    }
    p.child = Some(child);
    p.last_start = Instant::now();
    Ok(())
}

/// Imports the game data on first start, and again whenever the bundle changes.
fn prepare_schema(cfg: &RunConfig, database: &db::Db, shared: &Shared, log: &Logger) -> Result<(), String> {
    let dbdir = cfg.bundle_dir.join("db");
    let marker = cfg.data_dir.join("db-bundle-version.txt");
    let installed = fs::read_to_string(&marker).ok().map(|s| s.trim().to_string());
    let wanted = format!(
        "{}|{}",
        cfg.bundle_version,
        fs::read_to_string(dbdir.join("schema_version.txt")).unwrap_or_default().trim()
    );
    if installed.as_deref() != Some(wanted.as_str()) {
        let first = installed.is_none();
        shared.set(
            "starting",
            if first { "Importing the game database (first start, a minute or two)…" } else { "Updating the game database for the new server version…" },
        );
        // Player tables first (CREATE TABLE IF NOT EXISTS: existing characters are kept).
        for f in ["player-schema.sql.gz", "player-schema.sql", "static.sql.gz", "static.sql"] {
            let path = dbdir.join(f);
            if path.is_file() {
                log.line(&format!("import {f}"));
                database.import(&path)?;
            }
        }
        fs::write(&marker, &wanted).map_err(|e| e.to_string())?;
    }
    // PSA XI tweaks are idempotent: run them every start.
    let psaxi = dbdir.join("psaxi.sql");
    if psaxi.is_file() {
        database.import(&psaxi)?;
    }
    Ok(())
}

/// Settings that live in the database rather than in XI_* variables.
fn apply_runtime_sql(cfg: &RunConfig, database: &db::Db) -> Result<(), String> {
    let mut sql = format!("UPDATE zone_settings SET zoneip = {} WHERE zoneport <> 0;\n", db::quote(&cfg.zone_ip));
    if let Some(recast) = cfg.env.get("PSAXI_SP_ABILITY_RECAST").and_then(|v| v.trim().parse::<u32>().ok()) {
        sql.push_str(&format!("UPDATE abilities SET recastTime = {recast} WHERE recastId IN (0, 254) AND recastTime > 0;\n"));
    }
    // Nobody is logged in yet: clear sessions left over from a crash.
    sql.push_str("DELETE FROM accounts_sessions;\n");
    database.sql(Some(db::DATABASE), &sql)?;
    apply_gm(cfg, database);
    Ok(())
}

fn apply_gm(cfg: &RunConfig, database: &db::Db) {
    if cfg.gm_level > 0 {
        let _ = database.sql(Some(db::DATABASE), &format!("UPDATE chars SET gmlevel = {0} WHERE gmlevel < {0};", cfg.gm_level.min(5)));
    }
}

/// Lua literal for a setting value: booleans and numbers keep their type.
fn lua_value(v: &str) -> String {
    let t = v.trim();
    match t {
        "true" | "false" => t.to_string(),
        _ if !t.is_empty() && t.parse::<f64>().is_ok_and(f64::is_finite) && !t.starts_with('+') => t.to_string(),
        _ => {
            let mut out = String::from("\"");
            for c in v.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    c if (c as u32) < 0x20 => {}
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        }
    }
}

/// settings/psaxi_offline.lua: the XI_<FILE>_<SETTING> overrides as Lua
/// assignments. LandSandBoat runs settings/*.lua after settings/default/.
pub fn settings_lua(env: &BTreeMap<String, String>) -> String {
    let mut text = String::from("-- Written by PSAXI-Offline at every server start (Server settings tab). Edits here are lost.\nxi = xi or {}\nxi.settings = xi.settings or {}\n");
    let mut tables: Vec<String> = Vec::new();
    for (k, v) in env {
        let Some(rest) = k.strip_prefix("XI_") else { continue };
        let Some((file, key)) = rest.split_once('_') else { continue };
        let file = file.to_ascii_lowercase();
        if !tables.contains(&file) {
            text.push_str(&format!("xi.settings.{file} = xi.settings.{file} or {{}}\n"));
            tables.push(file.clone());
        }
        text.push_str(&format!("xi.settings.{file}.{key} = {}\n", lua_value(v)));
    }
    text
}

fn write_settings_lua(lsb: &Path, env: &BTreeMap<String, String>) -> Result<(), String> {
    let dir = lsb.join("settings");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("psaxi_offline.lua");
    fs::write(&path, settings_lua(env)).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

/// modules/init.txt: the upstream entries the PSA XI server keeps
/// (schema/psaxi-defaults.json "init_modules", else the bundle's own init.txt)
/// plus the PSA XI modules that are on.
fn write_init_txt(bundle: &Path, lsb: &Path, modules: &[String]) -> Result<(), String> {
    let dir = lsb.join("modules");
    let init = dir.join("init.txt");
    let defaults: Option<serde_json::Value> =
        fs::read_to_string(bundle.join("schema").join("psaxi-defaults.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    let mut text = String::from("# Written by PSAXI-Offline at every server start.\n");
    match defaults.as_ref().and_then(|d| d["init_modules"].as_array()) {
        Some(list) => {
            for l in list.iter().filter_map(|v| v.as_str()) {
                text.push_str(l);
                text.push('\n');
            }
        }
        None => {
            let upstream_copy = dir.join("init.upstream.txt");
            if !upstream_copy.is_file() {
                let _ = fs::copy(&init, &upstream_copy);
            }
            text.push_str(&fs::read_to_string(&upstream_copy).unwrap_or_default());
            text.push('\n');
        }
    }
    text.push_str("\n# PSA XI modules turned on in the launcher\n");
    for m in modules {
        let safe = !m.contains("..") && !m.starts_with(['/', '\\']) && m.ends_with(".lua");
        if safe && dir.join(m).is_file() {
            text.push_str(m);
            text.push('\n');
        }
    }
    fs::write(&init, text).map_err(|e| format!("Could not write {}: {e}", init.display()))
}

fn log_contains(path: &Path, needle: &str) -> bool {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).to_ascii_lowercase().contains(needle)).unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
fn supervise(
    cfg: &RunConfig,
    shared: &Shared,
    log: &Logger,
    database: &db::Db,
    procs: &mut [Proc],
    lsb: &Path,
    env: &[(String, String)],
    creds: &db::Credentials,
    logs: &Path,
    job: Option<&proc::Job>,
) -> Result<(), String> {
    let beacon = if cfg.mode == "host" { lan::beacon_socket() } else { None };
    let mut tick: u64 = 0;
    let mut seen_game = false;
    let mut no_game_since: Option<Instant> = None;
    let mut windows = 0usize;
    let map_log = logs.join("xi_map.log");
    let started = Instant::now();
    loop {
        if stopping(shared) {
            return Ok(());
        }
        // Crashed processes come back (a few times).
        for p in procs.iter_mut() {
            let exited = match p.child.as_mut().map(|c| c.try_wait()) {
                Some(Ok(Some(status))) => Some(status.to_string()),
                Some(Err(e)) => Some(e.to_string()),
                _ => None,
            };
            if let Some(why) = exited {
                log.line(&format!("{} exited: {why}", p.name));
                p.child = None;
                if p.restarts >= MAX_RESTARTS {
                    return Err(format!("The {} keeps stopping ({why}). See its log on the Server tab.", p.label.to_lowercase()));
                }
                // Back off a little when it dies right after starting.
                if p.last_start.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_secs(3));
                }
                p.restarts += 1;
                let restarted = if p.name == "web" { start_web(p, cfg, creds, logs, job) } else { start_lsb(p, cfg, lsb, env, logs, job) };
                if let Err(e) = restarted {
                    log.line(&format!("restart failed: {e}"));
                }
            }
        }

        {
            let mut s = shared.status.lock().unwrap();
            s.procs = procs
                .iter()
                .map(|p| ProcStatus {
                    name: p.name.into(),
                    label: p.label.into(),
                    running: p.child.is_some(),
                    pid: p.child.as_ref().map(|c| c.id()),
                    restarts: p.restarts,
                })
                .collect();
            s.game_windows = windows;
            if !s.ready && (log_contains(&map_log, "ready to work") || started.elapsed() > Duration::from_secs(240)) {
                s.ready = true;
                s.phase = "running".into();
                s.message = if cfg.mode == "host" { format!("Running · LAN address {}", cfg.zone_ip) } else { "Running".into() };
                log.line("ready");
            }
        }

        if tick % 5 == 0 {
            windows = crate::platform::game_count();
            if windows > 0 {
                seen_game = true;
                no_game_since = None;
            } else if seen_game && no_game_since.is_none() {
                no_game_since = Some(Instant::now());
            }
            if cfg.auto_stop && cfg.mode == "solo" && no_game_since.is_some_and(|t| t.elapsed() >= AUTO_STOP_GRACE) {
                log.line("every game window closed: auto-stop");
                return Ok(());
            }
        }
        if tick % 3 == 0 {
            if let Some(sock) = &beacon {
                let players = windows;
                lan::announce(sock, &lan::beacon_bytes(&cfg.server_name, &cfg.bundle_version, &cfg.zone_ip, players), &cfg.zone_ip);
            }
        }
        if tick % 30 == 15 {
            apply_gm(cfg, database);
        }
        tick += 1;
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_file_keeps_types() {
        let mut env = BTreeMap::new();
        env.insert("XI_MAP_FISHING_ENABLE".to_string(), "false".to_string());
        env.insert("XI_MAP_EXP_RATE".to_string(), "3".to_string());
        env.insert("XI_MAIN_SERVER_NAME".to_string(), "Sais \"XI\"".to_string());
        env.insert("PSAXI_AH_MARKET".to_string(), "true".to_string());
        let lua = settings_lua(&env);
        assert!(lua.contains("xi.settings.map.FISHING_ENABLE = false\n"));
        assert!(lua.contains("xi.settings.map.EXP_RATE = 3\n"));
        assert!(lua.contains("xi.settings.main.SERVER_NAME = \"Sais \\\"XI\\\"\"\n"));
        assert!(!lua.contains("PSAXI_AH"));
        assert!(lua.contains("xi.settings.map = xi.settings.map or {}"));
    }
}
