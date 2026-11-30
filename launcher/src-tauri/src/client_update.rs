//! Client (game folder) updates from the update server.
//!
//! Server layout (see update-server/ and tools/publish.py):
//!   client/manifest.json       file list: path, size, sha256 (+ keep flag), delete list
//!   client/manifest.json.sig   minisign signature (Tauri signer format) of manifest.json
//!   client/objects/<sha256>    file contents, stored by hash
//!
//! The manifest must be signed by the launcher's update key, and every
//! downloaded file must match its hash, so plain HTTP cannot be tampered with.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(test)]
use crate::config;

/// Launcher-owned folder inside the game folder (download temp files, hash cache).
const WORK_DIR: &str = ".psaxi-update";
const CACHE_FILE: &str = "hash-cache.json";
const VERSION_FILE: &str = "client-version.txt";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// Only written when missing (files players are expected to edit).
    #[serde(default)]
    pub keep: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    pub files: Vec<FileEntry>,
    /// Files earlier versions shipped that should be removed.
    #[serde(default)]
    pub delete: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub version: String,
    pub notes: String,
    pub files: usize,
    pub bytes: u64,
    pub deletes: usize,
    pub installed_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: &'static str, // "checking" | "downloading"
    /// What is being updated, e.g. "Game files" or "HD textures".
    pub label: &'static str,
    pub done_files: usize,
    pub total_files: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub file: String,
}

// ---------- signature ----------

pub fn decode_b64_text(s: &str) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|e| format!("bad base64: {e}"))?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// Verifies `data` against a Tauri-signer `.sig` (base64 of a minisign signature).
pub fn verify_signature(data: &[u8], sig_b64: &str, pubkey_b64: &str) -> Result<(), String> {
    let pk = PublicKey::decode(&decode_b64_text(pubkey_b64)?).map_err(|e| format!("bad update public key: {e}"))?;
    let sig = Signature::decode(&decode_b64_text(sig_b64)?).map_err(|e| format!("bad signature: {e}"))?;
    pk.verify(data, &sig, false).map_err(|_| "signature does not match".to_string())
}

// ---------- paths ----------

/// Maps a manifest path to a location inside the game folder, refusing
/// anything that could escape it.
fn target_path(game_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    let ok = !rel.is_empty()
        && !rel.contains('\\')
        && !rel.contains(':') // drive letters (Linux would treat "C:" as a folder name)
        && rel_path.components().all(|c| matches!(c, Component::Normal(_)));
    if !ok {
        return Err(format!("Refusing unsafe path in update manifest: {rel}"));
    }
    Ok(game_dir.join(rel_path))
}

// ---------- hashing with cache ----------

#[derive(Default, Serialize, Deserialize)]
struct HashCache(HashMap<String, (u64, u64, String)>); // path -> (size, mtime, sha256)

fn work_dir(game_dir: &Path) -> PathBuf {
    game_dir.join(WORK_DIR)
}

fn load_cache(game_dir: &Path) -> HashCache {
    fs::read_to_string(work_dir(game_dir).join(CACHE_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_cache(game_dir: &Path, cache: &HashCache) {
    let dir = work_dir(game_dir);
    if fs::create_dir_all(&dir).is_ok() {
        if let Ok(json) = serde_json::to_string(cache) {
            let _ = fs::write(dir.join(CACHE_FILE), json);
        }
    }
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut reader = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn mtime(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// True when the local file already matches the manifest entry.
fn is_current(game_dir: &Path, entry: &FileEntry, cache: &mut HashCache, repair: bool) -> Result<bool, String> {
    let path = target_path(game_dir, &entry.path)?;
    let Ok(meta) = fs::metadata(&path) else {
        return Ok(false);
    };
    if entry.keep {
        return Ok(true); // player-editable file: present is enough
    }
    if meta.len() != entry.size {
        return Ok(false);
    }
    let mt = mtime(&meta);
    if !repair {
        if let Some((size, m, sha)) = cache.0.get(&entry.path) {
            if *size == meta.len() && *m == mt {
                return Ok(sha.eq_ignore_ascii_case(&entry.sha256));
            }
        }
    }
    let sha = sha256_file(&path).map_err(|e| format!("Could not read {}: {e}", entry.path))?;
    cache.0.insert(entry.path.clone(), (meta.len(), mt, sha.clone()));
    Ok(sha.eq_ignore_ascii_case(&entry.sha256))
}

// ---------- network ----------

fn client_url(base: &str, rest: &str) -> String {
    format!("{}/client/{rest}", base.trim_end_matches('/'))
}

async fn get_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let resp = http.get(url).send().await.map_err(|e| format!("Could not reach the update server: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update server returned {} for {url}", resp.status()));
    }
    resp.bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string())
}

/// Manifest location: the base client, or an optional package (e.g. HD textures).
fn manifest_rel(package: Option<&str>) -> Result<String, String> {
    match package {
        None => Ok("manifest.json".into()),
        Some(p) if !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
            Ok(format!("packages/{p}/manifest.json"))
        }
        Some(p) => Err(format!("Invalid package name {p:?}")),
    }
}

fn version_file(package: Option<&str>) -> String {
    match package {
        None => VERSION_FILE.into(),
        Some(p) => format!("package-{p}-version.txt"),
    }
}

pub async fn fetch_manifest(http: &reqwest::Client, base: &str, pubkey: &str, package: Option<&str>) -> Result<Manifest, String> {
    let rel = manifest_rel(package)?;
    // A publish replaces manifest and signature back to back; retry once if we
    // caught them mid-swap.
    let mut last_err = String::new();
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        }
        let data = get_bytes(http, &client_url(base, &rel)).await?;
        let sig = get_bytes(http, &client_url(base, &format!("{rel}.sig"))).await?;
        match verify_signature(&data, &String::from_utf8_lossy(&sig), pubkey) {
            Ok(()) => return serde_json::from_slice(&data).map_err(|e| format!("Client update manifest is invalid: {e}")),
            Err(e) => last_err = e,
        }
    }
    Err(format!("Client update rejected: {last_err}. Not installing anything."))
}

pub fn installed_version(game_dir: &Path, package: Option<&str>) -> Option<String> {
    fs::read_to_string(work_dir(game_dir).join(version_file(package))).ok().map(|s| s.trim().to_string())
}

/// Forgets that a package is installed (its files were removed).
pub fn clear_installed(game_dir: &Path, package: Option<&str>) {
    let _ = fs::remove_file(work_dir(game_dir).join(version_file(package)));
}

/// Files that need downloading, plus how much to delete.
pub fn plan(
    game_dir: &Path,
    manifest: &Manifest,
    package: Option<&str>,
    label: &'static str,
    repair: bool,
    mut progress: impl FnMut(Progress),
) -> Result<(Vec<FileEntry>, Plan), String> {
    let mut cache = load_cache(game_dir);
    let total = manifest.files.len();
    let mut needed = Vec::new();
    for (i, entry) in manifest.files.iter().enumerate() {
        if i % 25 == 0 {
            progress(Progress {
                phase: "checking",
                label,
                done_files: i,
                total_files: total,
                done_bytes: 0,
                total_bytes: 0,
                file: entry.path.clone(),
            });
        }
        if !is_current(game_dir, entry, &mut cache, repair)? {
            needed.push(entry.clone());
        }
    }
    save_cache(game_dir, &cache);
    let deletes = manifest
        .delete
        .iter()
        .filter(|p| target_path(game_dir, p).map(|t| t.exists()).unwrap_or(false))
        .count();
    let summary = Plan {
        version: manifest.version.clone(),
        notes: manifest.notes.clone(),
        files: needed.len(),
        bytes: needed.iter().map(|f| f.size).sum(),
        deletes,
        installed_version: installed_version(game_dir, package),
    };
    Ok((needed, summary))
}

/// Downloads and installs the needed files, then applies deletions.
pub async fn apply(
    http: &reqwest::Client,
    base: &str,
    game_dir: &Path,
    manifest: &Manifest,
    package: Option<&str>,
    label: &'static str,
    needed: &[FileEntry],
    mut progress: impl FnMut(Progress),
) -> Result<(), String> {
    let tmp_dir = work_dir(game_dir).join("tmp");
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("Could not create {}: {e}", tmp_dir.display()))?;
    let mut cache = load_cache(game_dir);
    let total_bytes: u64 = needed.iter().map(|f| f.size).sum();
    let mut done_bytes = 0u64;

    for (i, entry) in needed.iter().enumerate() {
        let target = target_path(game_dir, &entry.path)?;
        let url = client_url(base, &format!("objects/{}", entry.sha256.to_ascii_lowercase()));
        // New files are written straight to their final path (no rename). Files
        // that already exist are downloaded under their real name into a temp
        // folder and moved over the old copy only once verified. Mass renames,
        // especially ones that change file extensions, look like ransomware to
        // behaviour-based antivirus.
        let replacing = target.exists();
        let part_dir = tmp_dir.join(&entry.sha256[..16.min(entry.sha256.len())]);
        let file_name = target.file_name().ok_or_else(|| format!("Invalid file name: {}", entry.path))?;
        let dest = if replacing {
            fs::create_dir_all(&part_dir).map_err(|e| format!("Could not create {}: {e}", part_dir.display()))?;
            part_dir.join(file_name)
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
            }
            target.clone()
        };

        let mut resp = http.get(&url).send().await.map_err(|e| format!("Download failed for {}: {e}", entry.path))?;
        if !resp.status().is_success() {
            return Err(format!("Update server returned {} for {}", resp.status(), entry.path));
        }
        let mut file = File::create(&dest).map_err(|e| format!("Could not write {}: {e}", dest.display()))?;
        let mut hasher = Sha256::new();
        let mut written = 0u64;
        let streamed: Result<(), String> = async {
            while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Download failed for {}: {e}", entry.path))? {
                hasher.update(&chunk);
                file.write_all(&chunk).map_err(|e| format!("Could not write {}: {e}", dest.display()))?;
                written += chunk.len() as u64;
                progress(Progress {
                    phase: "downloading",
                    label,
                    done_files: i,
                    total_files: needed.len(),
                    done_bytes: done_bytes + written,
                    total_bytes,
                    file: entry.path.clone(),
                });
            }
            Ok(())
        }
        .await;
        drop(file);
        if let Err(e) = streamed {
            let _ = fs::remove_file(&dest); // never leave a partial file behind
            return Err(e);
        }

        let sha = hex(&hasher.finalize());
        if written != entry.size || !sha.eq_ignore_ascii_case(&entry.sha256) {
            let _ = fs::remove_file(&dest);
            return Err(format!("{} failed verification (corrupt or tampered download). Nothing was replaced.", entry.path));
        }
        if replacing {
            fs::rename(&dest, &target).map_err(|e| {
                let _ = fs::remove_file(&dest);
                format!("Could not replace {} ({e}). Close the game and try again.", entry.path)
            })?;
            let _ = fs::remove_dir(&part_dir);
        }
        if let Ok(meta) = fs::metadata(&target) {
            cache.0.insert(entry.path.clone(), (meta.len(), mtime(&meta), sha));
        }
        done_bytes += entry.size;
    }

    for rel in &manifest.delete {
        if let Ok(path) = target_path(game_dir, rel) {
            if path.is_file() {
                let _ = fs::remove_file(&path);
            }
            cache.0.remove(rel);
        }
    }
    save_cache(game_dir, &cache);
    let _ = fs::write(work_dir(game_dir).join(version_file(package)), &manifest.version);
    let _ = fs::remove_dir_all(&tmp_dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Signed with the real update key by `tauri signer sign` (data = {"hello":1}\n).
    const DATA: &[u8] = b"{\"hello\":1}\n";
    const SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUaHZMeVV6OWlJTUdodzc3NG5YOXJyTUIvV2x5K2VnK1F0Y1ZHd3pOeTA4RnVDUGFVZ1FHUjJVMjVHQXkwcW0wWEIrNHF1RGJEV2xMZ1FXLzZubUZ1d1ZodFMzcU0wT1FjPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzkyMjU1NTkwCWZpbGU6dGVzdC5qc29uCnkyVmRqNlhKTHJIMUZTWkM0WU40Rk0rMkcyOXFybjN4QzdZQ2piKytOYWZwdGh3ZTNjYlNaQUdFNTRNUGpJbXAvT2xxRC91R0oxWVdtNUloZlpEY0NnPT0K";

    #[test]
    fn verifies_signatures() {
        assert!(verify_signature(DATA, SIG, config::CLIENT_PUBKEY).is_ok());
        assert!(verify_signature(b"{\"hello\":2}\n", SIG, config::CLIENT_PUBKEY).is_err());
    }

    /// Checks a built file against its .sig with the embedded key.
    /// PSAXI_TEST_FILE=<path> cargo test verifies_file_signature -- --ignored
    #[test]
    #[ignore]
    fn verifies_file_signature() {
        let path = std::env::var("PSAXI_TEST_FILE").expect("PSAXI_TEST_FILE");
        let data = fs::read(&path).unwrap();
        let sig = fs::read_to_string(format!("{path}.sig")).unwrap();
        verify_signature(&data, &sig, config::CLIENT_PUBKEY).expect("signature verifies");
        println!("signature OK for {path}");
    }

    #[test]
    fn package_manifest_paths() {
        assert_eq!(manifest_rel(None).unwrap(), "manifest.json");
        assert_eq!(manifest_rel(Some("hd")).unwrap(), "packages/hd/manifest.json");
        assert!(manifest_rel(Some("../x")).is_err());
        assert_eq!(version_file(Some("hd")), "package-hd-version.txt");
    }

    #[test]
    fn rejects_unsafe_paths() {
        let g = Path::new("C:\\game");
        assert!(target_path(g, "Ashita-cli.exe").is_ok());
        assert!(target_path(g, "addons/fps/fps.lua").is_ok());
        for bad in ["../x.dll", "a/../../x", "/etc/passwd", "C:/Windows/x.dll", "a\\b", "", "./a"] {
            assert!(target_path(g, bad).is_err(), "{bad}");
        }
    }

    /// End-to-end against a staged update (tools/publish.py client --out DIR,
    /// served over HTTP). Set PSAXI_TEST_BASE=http://127.0.0.1:PORT.
    #[test]
    #[ignore]
    fn installs_from_server() {
        let base = std::env::var("PSAXI_TEST_BASE").expect("PSAXI_TEST_BASE");
        let _ = rustls::crypto::ring::default_provider().install_default();
        let dir = std::env::temp_dir().join(format!("psaxi-e2e-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let http = reqwest::Client::new();
            let m = fetch_manifest(&http, &base, config::CLIENT_PUBKEY, None).await.expect("manifest");
            let (needed, p) = plan(&dir, &m, None, "Game files", false, |_| {}).unwrap();
            println!("fresh install: {} files, {} bytes", p.files, p.bytes);
            assert_eq!(needed.len(), m.files.len());
            apply(&http, &base, &dir, &m, None, "Game files", &needed, |_| {}).await.expect("apply");
            let (again, _) = plan(&dir, &m, None, "Game files", true, |_| {}).unwrap();
            assert!(again.is_empty(), "everything installed and verified");
            // A damaged file is detected and repaired.
            fs::write(dir.join("Ashita-cli.exe"), b"broken").unwrap();
            let (broken, _) = plan(&dir, &m, None, "Game files", false, |_| {}).unwrap();
            assert_eq!(broken.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["Ashita-cli.exe"]);
            apply(&http, &base, &dir, &m, None, "Game files", &broken, |_| {}).await.expect("repair");
            assert_eq!(installed_version(&dir, None).as_deref(), Some(m.version.as_str()));
            println!("repaired; version {}", m.version);
        });
        let _ = fs::remove_dir_all(&dir);
    }

    /// Fetches the live manifest (gzip) and checks its signature; downloads nothing else.
    /// PSAXI_TEST_BASE=http://147.189.168.120:8580 cargo test fetches_live_manifest -- --ignored --nocapture
    #[test]
    #[ignore]
    fn fetches_live_manifest() {
        let base = std::env::var("PSAXI_TEST_BASE").expect("PSAXI_TEST_BASE");
        let _ = rustls::crypto::ring::default_provider().install_default();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let http = reqwest::Client::new();
            let resp = http.get(client_url(&base, "manifest.json")).send().await.unwrap();
            println!("content-encoding seen by reqwest: {:?} (removed when decoded)", resp.headers().get("content-encoding"));
            let m = fetch_manifest(&http, &base, config::CLIENT_PUBKEY, None).await.expect("signed manifest");
            println!("live manifest {} with {} files verified", m.version, m.files.len());
        });
    }

    /// Installs the "hd" package from a staged server (publish.py --package hd --out).
    /// PSAXI_TEST_BASE=http://127.0.0.1:PORT cargo test installs_hd_package -- --ignored --nocapture
    #[test]
    #[ignore]
    fn installs_hd_package() {
        let base = std::env::var("PSAXI_TEST_BASE").expect("PSAXI_TEST_BASE");
        let _ = rustls::crypto::ring::default_provider().install_default();
        let dir = std::env::temp_dir().join(format!("psaxi-hd-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let http = reqwest::Client::new();
            let m = fetch_manifest(&http, &base, config::CLIENT_PUBKEY, Some("hd")).await.expect("signed hd manifest");
            let (needed, _) = plan(&dir, &m, Some("hd"), "HD textures", false, |_| {}).unwrap();
            apply(&http, &base, &dir, &m, Some("hd"), "HD textures", &needed, |_| {}).await.expect("apply");
            for f in &m.files {
                assert!(dir.join(&f.path).is_file(), "{} installed", f.path);
                assert!(f.path.starts_with("polplugins/DATs/PSAXI-HD/"));
            }
            assert_eq!(installed_version(&dir, Some("hd")).as_deref(), Some(m.version.as_str()));
            assert_eq!(installed_version(&dir, None), None, "base version untouched");
            println!("hd package {} installed: {} files", m.version, m.files.len());
        });
        let _ = fs::remove_dir_all(&dir);
    }

    /// Installs one live file via apply(): exercises gzip transfer + hash check.
    /// PSAXI_TEST_BASE=http://147.189.168.120:8580 PSAXI_TEST_PKG=hd cargo test installs_one_live_file -- --ignored --nocapture
    #[test]
    #[ignore]
    fn installs_one_live_file() {
        let base = std::env::var("PSAXI_TEST_BASE").expect("PSAXI_TEST_BASE");
        let pkg = std::env::var("PSAXI_TEST_PKG").ok();
        let _ = rustls::crypto::ring::default_provider().install_default();
        let dir = std::env::temp_dir().join(format!("psaxi-one-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let http = reqwest::Client::builder().gzip(true).build().unwrap();
            let m = fetch_manifest(&http, &base, config::CLIENT_PUBKEY, pkg.as_deref()).await.expect("manifest");
            let one = m.files.iter().find(|f| f.size > 1_000_000).unwrap().clone();
            let resp = http.head(client_url(&base, &format!("objects/{}", one.sha256))).header("accept-encoding", "gzip").send().await.unwrap();
            println!("{} ({} bytes): server content-encoding {:?}, content-length {:?}", one.path, one.size,
                resp.headers().get("content-encoding"), resp.headers().get("content-length"));
            let single = Manifest { version: m.version.clone(), notes: String::new(), files: vec![one.clone()], delete: vec![] };
            apply(&http, &base, &dir, &single, pkg.as_deref(), "test", &[one.clone()], |_| {}).await.expect("apply verifies hash");
            assert_eq!(fs::metadata(dir.join(&one.path)).unwrap().len(), one.size);
            println!("installed and verified");
        });
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plans_and_applies_keep_and_changes() {
        let dir = std::env::temp_dir().join(format!("psaxi-upd-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("same.txt"), b"abc").unwrap();
        fs::write(dir.join("scripts/default.txt"), b"player edits").unwrap();
        fs::write(dir.join("old.txt"), b"x").unwrap();
        let sha_abc = hex(&Sha256::digest(b"abc"));
        let m = Manifest {
            version: "1".into(),
            notes: String::new(),
            files: vec![
                FileEntry { path: "same.txt".into(), size: 3, sha256: sha_abc.clone(), keep: false },
                FileEntry { path: "scripts/default.txt".into(), size: 9, sha256: "00".repeat(32), keep: true },
                FileEntry { path: "new/new.txt".into(), size: 3, sha256: sha_abc, keep: false },
            ],
            delete: vec!["old.txt".into()],
        };
        let (needed, plan) = plan(&dir, &m, None, "Game files", false, |_| {}).unwrap();
        assert_eq!(needed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["new/new.txt"]);
        assert_eq!(plan.deletes, 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
