//! The server bundle (LandSandBoat + MariaDB + dashboard): where it is, what
//! version, and downloading/installing a release of it.
//!
//! Release feed: `<release source>/psaxi-offline-server-<platform>.json`
//! (+ `.sig`, signed with the launcher's update key) describing the archive:
//! `{"version", "file", "size", "sha256"}`.

use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::client_update;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BundleInfo {
    pub version: String,
    pub platform: String,
    #[serde(alias = "lsb_ref")]
    pub lsb_ref: String,
    #[serde(alias = "psaxi_ref")]
    pub psaxi_ref: String,
    #[serde(alias = "mariadb_version")]
    pub mariadb_version: String,
    #[serde(alias = "node_version")]
    pub node_version: String,
    #[serde(alias = "built_at")]
    pub built_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseInfo {
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

pub const PLATFORM: &str = if cfg!(windows) { "windows-x64" } else { "linux-x64" };

pub fn read_info(dir: &Path) -> Option<BundleInfo> {
    serde_json::from_str(&fs::read_to_string(dir.join("bundle.json")).ok()?).ok()
}

/// Checks the parts the supervisor needs.
pub fn validate(dir: &Path) -> Result<BundleInfo, String> {
    let info = read_info(dir).ok_or_else(|| format!("No server found in {} (bundle.json is missing).", dir.display()))?;
    if !info.platform.is_empty() && info.platform != PLATFORM {
        return Err(format!("That server bundle is for {}, but this computer needs {PLATFORM}.", info.platform));
    }
    let lsb = dir.join("lsb");
    for n in ["xi_connect", "xi_search", "xi_world", "xi_map"] {
        if !super::proc::exe(&lsb, n).is_file() {
            return Err(format!("The server bundle is incomplete: lsb/{n} is missing."));
        }
    }
    if !dir.join("mariadb").is_dir() {
        return Err("The server bundle is incomplete: mariadb/ is missing.".into());
    }
    Ok(info)
}

fn feed_name() -> String {
    format!("psaxi-offline-server-{PLATFORM}.json")
}

fn join_url(base: &str, file: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), file)
}

async fn get_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let resp = http.get(url).send().await.map_err(|e| format!("Could not reach {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url} returned {}", resp.status()));
    }
    resp.bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string())
}

/// The newest server release on the feed (signature checked).
pub async fn latest(http: &reqwest::Client, source: &str, pubkey: &str) -> Result<ReleaseInfo, String> {
    let url = join_url(source, &feed_name());
    let data = get_bytes(http, &url).await?;
    let sig = get_bytes(http, &format!("{url}.sig")).await?;
    client_update::verify_signature(&data, &String::from_utf8_lossy(&sig), pubkey)
        .map_err(|e| format!("Server release rejected ({e}). Not installing anything."))?;
    let info: ReleaseInfo = serde_json::from_slice(&data).map_err(|e| format!("Server release info is invalid: {e}"))?;
    if info.file.contains(['/', '\\']) || info.file.contains("..") || info.sha256.len() != 64 {
        return Err("Server release info is invalid.".into());
    }
    Ok(info)
}

/// Downloads the archive to `dest`, checking size and SHA-256.
pub async fn download(
    http: &reqwest::Client,
    source: &str,
    release: &ReleaseInfo,
    dest: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    let url = join_url(source, &release.file);
    let mut resp = http.get(&url).send().await.map_err(|e| format!("Could not download the server: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url} returned {}", resp.status()));
    }
    let mut file = fs::File::create(dest).map_err(|e| format!("Could not write {}: {e}", dest.display()))?;
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Download interrupted: {e}"))? {
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| format!("Could not write {}: {e} (disk full?)", dest.display()))?;
        done += chunk.len() as u64;
        progress(done, release.size);
    }
    file.flush().map_err(|e| e.to_string())?;
    let hash = hex(&hasher.finalize());
    if done != release.size || !hash.eq_ignore_ascii_case(&release.sha256) {
        let _ = fs::remove_file(dest);
        return Err("The downloaded server archive is damaged (checksum mismatch). Try again.".into());
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Archive member path with the leading `server/` folder removed; None for
/// anything unsafe or outside it.
fn member_path(name: &Path) -> Option<PathBuf> {
    let mut parts = name.components().filter(|c| !matches!(c, Component::CurDir));
    match parts.next() {
        Some(Component::Normal(first)) if first == "server" => {}
        _ => return None,
    }
    let mut out = PathBuf::new();
    for c in parts {
        match c {
            Component::Normal(p) => out.push(p),
            _ => return None,
        }
    }
    Some(out)
}

/// Extracts a server archive (.zip or .tar.gz with a top-level `server/`
/// folder) and swaps it in for `target`. Data (database, logs, settings)
/// lives elsewhere, so nothing in `target` needs keeping.
pub fn install_archive(archive: &Path, target: &Path, mut progress: impl FnMut(u64, u64)) -> Result<BundleInfo, String> {
    let parent = target.parent().ok_or("bad server folder")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let staging = parent.join("server.new");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

    let name = archive.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".zip") {
        let f = fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("Not a valid server archive: {e}"))?;
        let total = zip.len() as u64;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let Some(rel) = entry.enclosed_name().and_then(|p| member_path(&p)) else { continue };
            let out = staging.join(&rel);
            if entry.is_dir() {
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = out.parent() {
                    fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                let mut w = fs::File::create(&out).map_err(|e| format!("Could not write {}: {e}", out.display()))?;
                std::io::copy(&mut entry, &mut w).map_err(|e| format!("Could not extract {}: {e}", rel.display()))?;
                #[cfg(unix)]
                if let Some(mode) = entry.unix_mode() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777));
                }
            }
            progress(i as u64 + 1, total);
        }
    } else {
        let f = fs::File::open(archive).map_err(|e| e.to_string())?;
        let size = f.metadata().map(|m| m.len()).unwrap_or(0);
        let read = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let counted = CountingReader { inner: f, read: read.clone() };
        let gz = flate2::read::GzDecoder::new(counted);
        let mut tar = tar::Archive::new(gz);
        tar.set_preserve_permissions(true);
        let entries = tar.entries().map_err(|e| format!("Not a valid server archive: {e}"))?;
        for entry in entries {
            let mut entry = entry.map_err(|e| format!("Server archive is damaged: {e}"))?;
            let path = entry.path().map_err(|e| e.to_string())?.into_owned();
            let Some(rel) = member_path(&path) else { continue };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let kind = entry.header().entry_type();
            if !(kind.is_file() || kind.is_dir() || kind.is_symlink()) {
                continue;
            }
            if kind.is_symlink() {
                // Only links that stay inside the bundle (e.g. libfoo.so -> libfoo.so.1).
                let ok = entry.link_name().ok().flatten().is_some_and(|l| l.components().all(|c| matches!(c, Component::Normal(_))));
                if !ok {
                    continue;
                }
            }
            let out = staging.join(&rel);
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            entry.unpack(&out).map_err(|e| format!("Could not extract {}: {e}", rel.display()))?;
            progress(read.load(std::sync::atomic::Ordering::Relaxed), size);
        }
    }

    let info = validate(&staging)?;
    let old = parent.join("server.old");
    let _ = fs::remove_dir_all(&old);
    if target.exists() {
        fs::rename(target, &old).map_err(|e| format!("Could not replace the old server (is it still running?): {e}"))?;
    }
    if let Err(e) = fs::rename(&staging, target) {
        let _ = fs::rename(&old, target);
        return Err(format!("Could not install the server: {e}"));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(info)
}

/// Counts the compressed bytes read, for progress.
struct CountingReader<R> {
    inner: R,
    read: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PSAXI_TEST_ARCHIVE=<server archive> cargo test -- --ignored installs_real_archive
    #[test]
    #[ignore]
    fn installs_real_archive() {
        let archive = std::env::var("PSAXI_TEST_ARCHIVE").expect("PSAXI_TEST_ARCHIVE");
        let dir = std::env::temp_dir().join("psaxi-install-test");
        let _ = fs::remove_dir_all(&dir);
        let target = dir.join("server");
        let mut calls = 0;
        let info = install_archive(Path::new(&archive), &target, |_, _| calls += 1).expect("install");
        assert_eq!(info.platform, PLATFORM);
        assert!(calls > 0);
        // Reinstall over an existing copy.
        install_archive(Path::new(&archive), &target, |_, _| {}).expect("reinstall");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(target.join("lsb/xi_map")).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0, "xi_map lost its exec bit");
        }
        assert!(!dir.join("server.new").exists() && !dir.join("server.old").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// PSAXI_TEST_FEED=<psaxi-offline-server-*.json> (with .sig next to it)
    #[test]
    #[ignore]
    fn verifies_signed_feed() {
        let feed = std::env::var("PSAXI_TEST_FEED").expect("PSAXI_TEST_FEED");
        let data = fs::read(&feed).unwrap();
        let sig = fs::read_to_string(format!("{feed}.sig")).unwrap();
        client_update::verify_signature(&data, &sig, super::super::RELEASE_PUBKEY).expect("signature");
        assert!(client_update::verify_signature(b"tampered", &sig, super::super::RELEASE_PUBKEY).is_err());
    }

    #[test]
    fn member_paths() {
        assert_eq!(member_path(Path::new("server/lsb/xi_map")), Some(PathBuf::from("lsb/xi_map")));
        assert_eq!(member_path(Path::new("./server/bundle.json")), Some(PathBuf::from("bundle.json")));
        assert_eq!(member_path(Path::new("other/x")), None);
        assert_eq!(member_path(Path::new("server/../x")), None);
    }
}
