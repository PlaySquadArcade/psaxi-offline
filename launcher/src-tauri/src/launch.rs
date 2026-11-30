//! Starts the game the same way Ashita-cli does, with xiloader auto-login.
//!
//! xiloader v2.2.0 reads `--json <file>` (username, password, server, otp,
//! hide). The launcher writes that file to its per-user data folder, writes a
//! boot config pointing xiloader at it, starts Ashita-cli, then deletes the
//! file as soon as xiloader has started (xiloader never deletes it itself).

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use std::collections::BTreeMap;

use serde_json::json;

use crate::{config, mods, platform, registry};

/// Max time to keep the credentials file around if xiloader never shows up.
const CLEANUP_DEADLINE: Duration = Duration::from_secs(90);
/// Grace period after xiloader appears, so it has read the file.
const CLEANUP_GRACE: Duration = Duration::from_secs(5);

pub fn validate_game_dir(dir: &str) -> Result<(), String> {
    let root = Path::new(dir);
    if !root.is_dir() {
        return Err("That folder does not exist.".into());
    }
    let missing: Vec<&str> = config::REQUIRED_FILES.iter().copied().filter(|f| !root.join(f).is_file()).collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "This doesn't look like an Ashita v4 FFXI client folder (PSA XI or another server's client). Missing: {}",
            missing.join(", ")
        ))
    }
}

/// Boot config used when the client has none we know (other client flavors).
pub const BUILTIN_BOOT: &str = include_str!("../resources/default-boot.ini");
/// Startup script used when the client's script is missing.
pub const BUILTIN_SCRIPT: &str = include_str!("../resources/default-script.txt");
/// `boot_profile` value for the built-in boot config.
pub const BUILTIN_PROFILE: &str = "builtin";

/// Boot configs in the client's config/boot folder the player can pick.
pub fn boot_profiles(game: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(game.join("config").join("boot"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.to_ascii_lowercase().ends_with(".ini") && !n.eq_ignore_ascii_case(config::BOOT_GENERATED))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The boot config to start from: the chosen profile, else psaxi.ini, else built-in.
pub fn boot_template(game: &Path, profile: Option<&str>) -> Result<String, String> {
    let boot_dir = game.join("config").join("boot");
    let name = match profile.filter(|p| !p.trim().is_empty()) {
        Some(p) if p == BUILTIN_PROFILE => return Ok(BUILTIN_BOOT.to_string()),
        Some(p) if !p.contains(['/', '\\']) && !p.contains("..") => p.to_string(),
        Some(p) => return Err(format!("Invalid boot config name {p:?}")),
        None => config::BOOT_TEMPLATE.to_string(),
    };
    match fs::read_to_string(boot_dir.join(&name)) {
        Ok(t) => Ok(t),
        Err(_) if profile.is_none() => Ok(BUILTIN_BOOT.to_string()),
        Err(e) => Err(format!("Could not read config/boot/{name}: {e}")),
    }
}

/// A warning when the game data can't be found where the boot config expects it.
pub fn game_data_warning(game: &Path, template: &str) -> Option<String> {
    let ffxi = section_values(template, "sandbox.paths").into_iter().find(|(k, _)| k.eq_ignore_ascii_case("ffxi")).map(|(_, v)| v);
    let found = match ffxi.as_deref() {
        // Relative sandbox paths are resolved from Ashita's bootloader folder.
        Some(p) if !p.trim().is_empty() => {
            let p = p.trim().replace('\\', "/");
            let path = Path::new(&p);
            let base = if path.is_absolute() || p.contains(':') { PathBuf::from(&p) } else { game.join("bootloader").join(&p) };
            base.join("FFXiMain.dll").is_file() || game.join("SquareEnix/FINAL FANTASY XI/FFXiMain.dll").is_file() || p.contains(':')
        }
        _ => true, // installed game, found through the registry
    };
    (!found).then(|| "The FINAL FANTASY XI game files weren't found where this client's boot config expects them; the game may not start.".to_string())
}

/// Deletes credential files left behind by a previous run (e.g. a crash).
pub fn purge_run_dir(run_dir: &Path) {
    if let Ok(entries) = fs::read_dir(run_dir) {
        for e in entries.flatten() {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Returns the `key = value` pairs of an ini section, in file order.
pub fn section_values(template: &str, section: &str) -> Vec<(String, String)> {
    let header = format!("[{section}]");
    let mut inside = false;
    let mut out = Vec::new();
    for line in template.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed.eq_ignore_ascii_case(&header);
        } else if inside && !trimmed.starts_with(';') && !trimmed.starts_with('#') {
            if let Some((k, v)) = trimmed.split_once('=') {
                out.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    out
}

/// Reads `key = value` from the [ashita.boot] section.
fn boot_value(template: &str, key: &str) -> Option<String> {
    section_values(template, "ashita.boot")
        .into_iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// Sets `key = value` pairs in one section of the template, adding missing
/// keys at the end of the section (or a new section at the end of the file).
fn set_section(template: &str, section: &str, values: &[(&str, &str)]) -> String {
    let header = format!("[{section}]");
    let mut out = Vec::new();
    let mut inside = false;
    let mut seen_section = false;
    let mut done = vec![false; values.len()];

    let push_missing = |out: &mut Vec<String>, done: &mut Vec<bool>| {
        for (i, (k, v)) in values.iter().enumerate() {
            if !done[i] {
                out.push(format!("{k:<11} = {v}"));
                done[i] = true;
            }
        }
    };

    for line in template.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if inside {
                push_missing(&mut out, &mut done);
            }
            inside = trimmed.eq_ignore_ascii_case(&header);
            seen_section |= inside;
        } else if inside {
            if let Some((k, _)) = trimmed.split_once('=') {
                if let Some(i) = values.iter().position(|(key, _)| key.eq_ignore_ascii_case(k.trim())) {
                    out.push(format!("{:<11} = {}", values[i].0, values[i].1));
                    done[i] = true;
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    if !seen_section && !values.is_empty() {
        out.push(String::new());
        out.push(header);
    }
    if inside || !seen_section {
        push_missing(&mut out, &mut done);
    }
    out.join("\r\n") + "\r\n"
}

/// Sets `key = value` pairs in the [ashita.boot] section of the template.
fn build_boot_config(template: &str, values: &[(&str, &str)]) -> String {
    set_section(template, "ashita.boot", values)
}

/// Window position for Ashita's [ashita.window.startpos]: centered on the
/// screen in the windowed modes (1 = windowed, 2 = borderless window), Ashita's
/// default (-1) otherwise or when the window doesn't fit.
fn start_position(mode: &str, size: (i64, i64), screen: Option<(i64, i64)>) -> (i64, i64) {
    match (mode.trim(), screen) {
        ("1" | "2", Some((sw, sh))) if size.0 > 0 && size.1 > 0 && size.0 <= sw && size.1 <= sh => {
            ((sw - size.0) / 2, (sh - size.1) / 2)
        }
        _ => (-1, -1),
    }
}

/// Rewrites config/pivot/pivot.ini for this install: `root_path` points at
/// this game folder, and the given mod overlays are listed after the existing
/// ones (so server overlays like EraDATs win), in mod-table order.
/// Lower-numbered pivot overlays win when two contain the same DAT.
fn pivot_config(template: &str, dats_dir: &str, mod_overlays: &[&str]) -> String {
    let managed = mods::all_overlays();
    let mut overlays: Vec<String> = section_values(template, "overlays")
        .into_iter()
        .filter(|(k, _)| k.parse::<u32>().is_ok())
        .map(|(_, v)| v)
        .filter(|v| !managed.iter().any(|m| v.eq_ignore_ascii_case(m)))
        .collect();
    overlays.extend(mod_overlays.iter().map(|o| o.to_string()));
    let mut out = set_section(template, "settings", &[("root_path", dats_dir)]);
    // Replace the whole [overlays] section.
    let mut lines = Vec::new();
    let mut inside = false;
    let mut written = false;
    let write_overlays = |lines: &mut Vec<String>| {
        lines.push("[overlays]".to_string());
        for (i, name) in overlays.iter().enumerate() {
            lines.push(format!("{i}={name}"));
        }
    };
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            inside = t.eq_ignore_ascii_case("[overlays]");
            if inside {
                write_overlays(&mut lines);
                written = true;
                continue;
            }
        } else if inside {
            continue;
        }
        lines.push(line.to_string());
    }
    if !written {
        write_overlays(&mut lines);
    }
    out = lines.join("\r\n") + "\r\n";
    out
}

fn write_pivot_config(game: &Path, mod_overlays: &[&str]) -> Result<(), String> {
    let path = game.join("config").join("pivot").join("pivot.ini");
    let template = fs::read_to_string(&path).unwrap_or_else(|_| "[settings]\r\n[overlays]\r\n0=EraDATs\r\n".into());
    let dats = platform::game_path(&game.join("polplugins").join("DATs"));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&path, pivot_config(&template, &dats, mod_overlays)).map_err(|e| format!("Could not write config/pivot/pivot.ini: {e}"))
}

/// Limiter addon written to the client when a custom frame rate needs it.
const FPSCAP_TEMPLATE: &str = include_str!("../resources/fpscap.lua");

/// How a target frame rate is reached.
#[derive(Debug, PartialEq, Eq)]
pub struct FramePlan {
    /// FFXI frame divisor: the game limits itself to 60 / divisor FPS, 0 = uncapped.
    pub divisor: u8,
    /// Custom rate paced by the fpscap addon (divisor is then 0).
    pub limiter: Option<u16>,
}

/// FFXI's own limiter only does 60 / n FPS; anything else runs uncapped and
/// is paced by the fpscap addon.
pub fn frame_plan(rate: u16) -> FramePlan {
    match rate {
        0 => FramePlan { divisor: 0, limiter: None },
        r if r <= 60 && 60 % r == 0 => FramePlan { divisor: (60 / r) as u8, limiter: None },
        r => FramePlan { divisor: 0, limiter: Some(r) },
    }
}

/// Replaces the `/fps <divisor>` command in the Ashita startup script (other
/// /fps subcommands are left alone), or appends one after a short wait so the
/// fps addon has loaded. Loads the limiter addon right after it when needed.
fn build_script(template: &str, plan: &FramePlan) -> String {
    let is_divisor_cmd = |line: &str| {
        let mut parts = line.split_whitespace();
        parts.next().is_some_and(|c| c.eq_ignore_ascii_case("/fps"))
            && parts.next().is_some_and(|a| a.parse::<u32>().is_ok())
            && parts.next().is_none()
    };
    let fps_lines = || {
        let mut lines = vec![format!("/fps {}", plan.divisor)];
        if plan.limiter.is_some() {
            lines.push(format!("/addon load {}", config::FPSCAP_ADDON));
        }
        lines
    };

    let mut found = false;
    let mut out = Vec::new();
    for line in template.lines() {
        if !found && is_divisor_cmd(line.trim()) {
            found = true;
            out.extend(fps_lines());
        } else if !is_divisor_cmd(line.trim()) {
            out.push(line.to_string());
        }
    }
    if !found {
        out.push("/wait 3".into());
        out.extend(fps_lines());
    }
    out.join("\r\n") + "\r\n"
}

/// Deletes the credentials file once the new xiloader (more running than
/// `before`) has had time to read it. Returns when the file is gone.
pub fn cleanup_after_start(file: &Path, before: usize) {
    let start = Instant::now();
    while start.elapsed() < CLEANUP_DEADLINE {
        if platform::game_count() > before {
            thread::sleep(CLEANUP_GRACE);
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let _ = fs::remove_file(file);
}

pub struct LaunchRequest<'a> {
    pub game_dir: &'a str,
    pub run_dir: &'a Path,
    /// Launcher data folder (Linux keeps the game's Proton prefix there).
    pub data_dir: &'a Path,
    /// Linux: Proton/Wine to run the game with (None = best found).
    pub runner: Option<&'a str>,
    pub server: &'a str,
    pub username: &'a str,
    pub password: &'a str,
    pub otp: &'a str,
    /// Target frame rate, 0 = uncapped.
    pub frame_rate: u16,
    /// Player's FFXI settings for [ffxi.registry] (already validated).
    pub game_registry: &'a BTreeMap<String, String>,
    /// Optional mods the player turned on (loaded when installed).
    pub enabled_mods: &'a [String],
    /// Instance GUIDs of the controllers attached right now; None if they
    /// could not be listed (then the gamepad settings are used as they are).
    pub attached_controllers: Option<&'a [String]>,
    /// Boot config in config/boot to start from (None: psaxi.ini or built-in).
    pub boot_profile: Option<&'a str>,
    /// Log in with --server/--user/--pass instead of xiloader 2.2's --json file.
    pub legacy_login: bool,
}

/// Starts the game. Returns the credentials file to clean up and an optional
/// notice for the player.
pub fn launch(req: &LaunchRequest) -> Result<(PathBuf, Option<String>), String> {
    validate_game_dir(req.game_dir)?;
    let game = Path::new(req.game_dir);

    fs::create_dir_all(req.run_dir).map_err(|e| format!("Could not create {}: {e}", req.run_dir.display()))?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    // xiloader only accepts files ending in .json.
    let cred_file = req.run_dir.join(format!("launch-{}-{stamp}.json", std::process::id()));

    let mut payload = json!({
        "username": req.username,
        "password": req.password,
        "server": req.server,
        "hide": true,
    });
    if !req.otp.is_empty() {
        payload["otp"] = json!(req.otp);
    }
    fs::write(&cred_file, payload.to_string()).map_err(|e| format!("Could not write launch file: {e}"))?;

    let mut notice = None;
    let result = (|| {
        let boot_dir = game.join("config").join("boot");
        fs::create_dir_all(&boot_dir).map_err(|e| format!("Could not create config/boot: {e}"))?;
        let template = boot_template(game, req.boot_profile)?;
        notice = game_data_warning(game, &template);

        // Doubled backslashes match what Ashita's ini reader expects (the
        // Phoenix launcher did the same); Windows treats them as single ones.
        let mut json_path = platform::game_path(&cred_file).replace('\\', "\\\\");
        if json_path.contains(' ') {
            json_path = format!("\"{json_path}\"");
        }

        // Startup script: a copy of the client's script with the chosen frame rate.
        let script_name = boot_value(&template, "script").unwrap_or_else(|| "default.txt".into());
        let scripts_dir = game.join("scripts");
        let _ = fs::create_dir_all(&scripts_dir);
        // Other client flavors may not ship the script their boot config names.
        let script_template = fs::read_to_string(scripts_dir.join(&script_name)).unwrap_or_else(|_| BUILTIN_SCRIPT.to_string());
        let plan = frame_plan(req.frame_rate);
        let mut script = build_script(&script_template, &plan);
        // Ashita's Wine/Proton fixes, first thing on Linux.
        if cfg!(target_os = "linux") && game.join("plugins").join("winefix.dll").is_file() {
            script = format!("/load winefix\r\n{script}");
        }
        // Optional addons/plugins the player turned on (only when actually installed).
        for cmd in mods::active_commands(req.enabled_mods, game) {
            script.push_str(cmd);
            script.push_str("\r\n");
        }
        fs::write(scripts_dir.join(config::SCRIPT_GENERATED), script)
            .map_err(|e| format!("Could not write scripts/{}: {e}", config::SCRIPT_GENERATED))?;
        if let Some(fps) = plan.limiter {
            let addon_dir = game.join("addons").join(config::FPSCAP_ADDON);
            fs::create_dir_all(&addon_dir)
                .and_then(|_| {
                    fs::write(
                        addon_dir.join(format!("{}.lua", config::FPSCAP_ADDON)),
                        FPSCAP_TEMPLATE.replace("{{TARGET_FPS}}", &fps.to_string()),
                    )
                })
                .map_err(|e| format!("Could not install the frame rate limiter addon: {e}"))?;
        }

        // Older xiloader builds (other client flavors) only take command-line logins.
        let command = if req.legacy_login {
            let q = |v: &str| if v.contains(' ') { format!("\"{v}\"") } else { v.to_string() };
            format!("--server {} --user {} --pass {}", q(req.server), q(req.username), q(req.password))
        } else {
            format!("--json {json_path}")
        };
        let boot = build_boot_config(&template, &[("command", &command), ("script", config::SCRIPT_GENERATED)]);

        // Game settings, plus the game's screenshot folder inside this install.
        let shots = game.join("screenshots");
        let _ = fs::create_dir_all(&shots);
        let shots = platform::game_path(&shots);
        let padsin = req.game_registry.get("padsin000").map(|v| registry::full_padsin(v));
        let mut game_values: Vec<(&str, &str)> = req
            .game_registry
            .iter()
            .filter(|(k, _)| k.as_str() != "padsin000")
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        if let Some(p) = &padsin {
            game_values.push(("padsin000", p));
        }
        game_values.push((registry::SCREENSHOT_PATH_KEY, &shots));
        // Device defaults (Steam Deck) for settings the player hasn't changed.
        for (k, v) in platform::device_game_defaults() {
            if !req.game_registry.contains_key(*k) {
                game_values.push((k, v));
            }
        }

        // Gamepad: make sure the options are set and Ashita lets the game find controllers.
        let client_padmode = section_values(&template, registry::SECTION)
            .into_iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("padmode000"))
            .map(|(_, v)| v);
        let padmode = registry::effective_padmode(req.game_registry, client_padmode.as_deref());
        if let Some(mode) = &padmode {
            game_values.retain(|(k, _)| !k.eq_ignore_ascii_case("padmode000"));
            game_values.push(("padmode000", mode));
        }
        let boot = set_section(&boot, registry::SECTION, &game_values);
        let gamepad_on = padmode.as_deref().and_then(|m| m.split(',').next()).map(str::trim) == Some("1");
        let chosen = req.game_registry.get("padguid000").map(String::as_str);
        let input = match (padmode.as_deref(), req.attached_controllers) {
            // No usable controller: keep FFXI from re-scanning (it stutters every few seconds).
            (Some(_), Some(attached)) if gamepad_on && !registry::controller_available(chosen, attached) => {
                notice = Some(if attached.is_empty() || chosen.map_or(true, |c| c.trim() == "-1") {
                    "No controller connected, so controller support is off for this session (it causes stutter when nothing is plugged in). Connect it before pressing Play to use it."
                } else {
                    "Your selected controller isn't connected (asleep or unplugged?), so controller support is off for this session to avoid stutter. Connect it before pressing Play to use it."
                }.to_string());
                vec![("gamepad.disableenumeration", "1".to_string())]
            }
            (Some(mode), _) => registry::ashita_input(mode),
            (None, _) => Vec::new(),
        };
        let input: Vec<(&str, &str)> = input.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let boot = set_section(&boot, "ashita.input", &input);

        // Center windowed / borderless-window modes on the screen.
        let reg = |key: &str| {
            req.game_registry.get(key).cloned().or_else(|| {
                section_values(&template, registry::SECTION).into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
            })
        };
        let num = |key: &str| reg(key).and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(-1);
        let (x, y) = start_position(&reg("0034").unwrap_or_default(), (num("0001"), num("0002")), platform::screen_size());
        let (x, y) = (x.to_string(), y.to_string());
        let boot = set_section(&boot, "ashita.window.startpos", &[("x", x.as_str()), ("y", y.as_str())]);

        // Mod overlays (maps, HD textures): only the enabled, installed ones.
        write_pivot_config(game, &mods::active_overlays(req.enabled_mods, game))?;
        fs::write(boot_dir.join(config::BOOT_GENERATED), boot).map_err(|e| {
            format!("Could not write config/boot/{} (is the game folder read-only?): {e}", config::BOOT_GENERATED)
        })?;

        platform::start_ashita(game, req.data_dir, req.runner)
    })();

    match result {
        Ok(()) => Ok((cred_file, notice)),
        Err(e) => {
            let _ = fs::remove_file(&cred_file);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{boot_value, build_boot_config, build_script, frame_plan, pivot_config, section_values, set_section, start_position, FramePlan};

    #[test]
    fn replaces_keys_in_boot_section_only() {
        let t = "[ashita.launcher]\ncommand = keep\n\n[ashita.boot]\nfile = x\ncommand     = --server 1.2.3.4\nscript      = default.txt\n\n[ashita.fonts]\n";
        let out = build_boot_config(t, &[("command", "--json C:\\\\a.json"), ("script", "gen.txt")]);
        assert!(out.contains("command = keep"));
        assert!(out.contains("command     = --json C:\\\\a.json"));
        assert!(out.contains("script      = gen.txt"));
        assert!(!out.contains("--server"));
        assert!(!out.contains("default.txt"));
        assert_eq!(boot_value(t, "script").as_deref(), Some("default.txt"));
    }

    #[test]
    fn inserts_missing_keys() {
        let t = "[ashita.boot]\nfile = x\n[ashita.fonts]\n";
        let out = build_boot_config(t, &[("command", "--json a.json")]);
        let boot = out.split("[ashita.fonts]").next().unwrap();
        assert!(boot.contains("command     = --json a.json"));
    }

    #[test]
    fn script_swaps_only_fps_divisor() {
        let t = "/bind F12 /fps\n/wait 3\n/fps 2\n/fps show\n";
        let out = build_script(t, &frame_plan(60));
        assert!(out.contains("/bind F12 /fps\r\n"));
        assert!(out.contains("/fps 1\r\n"));
        assert!(out.contains("/fps show"));
        assert!(!out.contains("/fps 2"));
    }

    #[test]
    fn script_appends_fps_when_missing() {
        let out = build_script("/load addons\n", &frame_plan(0));
        assert!(out.ends_with("/wait 3\r\n/fps 0\r\n"));
    }

    #[test]
    fn sets_registry_section() {
        let t = "[ashita.boot]\nfile = x\n\n[ffxi.registry]\n0000 = 6\n0001 = 1920\n0042 = C:\\old\npadmode000 = -1\n";
        let out = set_section(t, "ffxi.registry", &[("0001", "2560"), ("padmode000", "1,1,1,1,0,1"), ("0042", "D:\\g\\screenshots")]);
        let reg: Vec<_> = section_values(&out, "ffxi.registry");
        assert!(reg.contains(&("0000".into(), "6".into())));
        assert!(reg.contains(&("0001".into(), "2560".into())));
        assert!(reg.contains(&("padmode000".into(), "1,1,1,1,0,1".into())));
        assert!(reg.contains(&("0042".into(), "D:\\g\\screenshots".into())));
        assert!(!out.contains("C:\\old"));
    }

    #[test]
    fn adds_missing_section() {
        let out = set_section("[ashita.boot]\nfile = x\n", "ffxi.registry", &[("0001", "1280")]);
        assert_eq!(section_values(&out, "ffxi.registry"), vec![("0001".to_string(), "1280".to_string())]);
    }

    #[test]
    fn pivot_overlays_follow_hd_toggle() {
        let t = "[settings]\r\nroot_path=X:\\old\\DATs\r\ndebug_log=false\r\n[overlays]\r\n0=EraDATs\r\n[cache]\r\nenabled=false\r\n";
        let on = pivot_config(t, "D:\\Game\\polplugins\\DATs", &["PSAXI-Maps", "PSAXI-HD"]);
        assert_eq!(
            section_values(&on, "overlays"),
            vec![("0".to_string(), "EraDATs".to_string()), ("1".to_string(), "PSAXI-Maps".to_string()), ("2".to_string(), "PSAXI-HD".to_string())]
        );
        assert!(section_values(&on, "settings").contains(&("root_path".to_string(), "D:\\Game\\polplugins\\DATs".to_string())));
        assert!(section_values(&on, "cache").contains(&("enabled".to_string(), "false".to_string())));
        let off = pivot_config(&on, "D:\\Game\\polplugins\\DATs", &[]);
        assert_eq!(section_values(&off, "overlays"), vec![("0".to_string(), "EraDATs".to_string())]);
        let again = pivot_config(&on, "D:\\Game\\polplugins\\DATs", &["PSAXI-HD"]);
        assert_eq!(section_values(&again, "overlays").len(), 2, "maps dropped, HD listed once");
    }

    #[test]
    fn centers_windowed_modes() {
        let ultrawide = Some((5120, 1440));
        assert_eq!(start_position("2", (2560, 1440), ultrawide), (1280, 0));
        assert_eq!(start_position("1", (1920, 1080), ultrawide), (1600, 180));
        assert_eq!(start_position("3", (2560, 1440), ultrawide), (-1, -1), "fullscreen modes untouched");
        assert_eq!(start_position("2", (6000, 1440), ultrawide), (-1, -1), "bigger than the screen");
        assert_eq!(start_position("2", (2560, 1440), None), (-1, -1));
    }

    #[test]
    fn frame_plans() {
        assert_eq!(frame_plan(30), FramePlan { divisor: 2, limiter: None });
        assert_eq!(frame_plan(60), FramePlan { divisor: 1, limiter: None });
        assert_eq!(frame_plan(20), FramePlan { divisor: 3, limiter: None });
        assert_eq!(frame_plan(0), FramePlan { divisor: 0, limiter: None });
        assert_eq!(frame_plan(144), FramePlan { divisor: 0, limiter: Some(144) });
        assert_eq!(frame_plan(45), FramePlan { divisor: 0, limiter: Some(45) });
    }

    #[test]
    fn script_loads_limiter_after_fps() {
        let out = build_script("/wait 3\n/fps 2\n/ambient 255 255 255\n", &frame_plan(144));
        assert!(out.contains("/fps 0\r\n/addon load fpscap\r\n/ambient"));
    }

    #[test]
    fn limiter_template_has_placeholder() {
        assert!(super::FPSCAP_TEMPLATE.contains("local DEFAULT_FPS = {{TARGET_FPS}};"));
    }
}
