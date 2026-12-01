//! Server patches: a .zip with `psaxi-patch.json` that replaces the game
//! database (e.g. a snapshot of a live server, made by tools/snapshot-live.sh)
//! and/or lays files over the server folder.
//!
//! The launcher only checks a dropped patch and copies it to
//! `server-data/patches/`; the supervisor applies queued patches on the next
//! server start, with the database running and nobody logged in. Dropping a
//! .zip into that folder by hand works the same way.
//!
//! Layout:
//!   psaxi-patch.json   {"format": "psaxi-offline-patch", "version": 1, "name", "description",
//!                       "database": "db/xidb.sql.gz", "replace_database": true}
//!   db/xidb.sql.gz     optional; a full mariadb-dump of the game database
//!   files/lsb/...      optional; copied over the server folder on every start
//!   files/web/...      (kept in server-data/overlay/, so server updates keep them)

use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::db;

pub const FORMAT: &str = "psaxi-offline-patch";
const MANIFEST: &str = "psaxi-patch.json";
/// Top-level folders of the server bundle a patch may lay files over.
const OVERLAY_ROOTS: &[&str] = &["lsb", "web"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub lsb_ref: String,
    /// Path of a .sql or .sql.gz inside the zip.
    #[serde(default)]
    pub database: Option<String>,
    /// Drop every table first (a full snapshot). Otherwise the SQL runs on top.
    #[serde(default)]
    pub replace_database: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchInfo {
    pub file: String,
    pub manifest: Manifest,
    pub files: usize,
    pub state: &'static str,
}

pub fn patches_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("patches")
}
pub fn overlay_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("overlay")
}
pub fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

fn open(path: &Path) -> Result<zip::ZipArchive<fs::File>, String> {
    let f = fs::File::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    zip::ZipArchive::new(f).map_err(|e| format!("{} is not a zip file: {e}", path.display()))
}

/// Overlay target of a `files/...` entry, relative to the server folder.
fn overlay_path(entry: &str) -> Option<PathBuf> {
    let rest = entry.strip_prefix("files/")?;
    let p = Path::new(rest);
    if p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let first = p.components().next()?.as_os_str().to_str()?;
    OVERLAY_ROOTS.contains(&first).then(|| p.to_path_buf())
}

/// Checks a patch: manifest, database entry, file paths.
pub fn inspect(path: &Path) -> Result<PatchInfo, String> {
    let mut z = open(path)?;
    let manifest: Manifest = {
        let mut e = z.by_name(MANIFEST).map_err(|_| format!("{} is not a PSAXI-Offline patch (no {MANIFEST}).", path.display()))?;
        let mut s = String::new();
        e.read_to_string(&mut s).map_err(|e| e.to_string())?;
        serde_json::from_str(&s).map_err(|e| format!("{MANIFEST}: {e}"))?
    };
    if manifest.format != FORMAT {
        return Err(format!("{MANIFEST}: unknown format {:?}", manifest.format));
    }
    if manifest.version != 1 {
        return Err(format!("This patch needs a newer PSAXI-Offline (patch format {}).", manifest.version));
    }
    if let Some(dbf) = &manifest.database {
        if !(dbf.ends_with(".sql") || dbf.ends_with(".sql.gz")) {
            return Err(format!("{MANIFEST}: database must be a .sql or .sql.gz file"));
        }
        z.by_name(dbf).map_err(|_| format!("The patch is missing {dbf}."))?;
    }
    let mut files = 0;
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(|e| e.to_string())?;
        let name = e.name().to_string();
        if name.starts_with("files/") && !e.is_dir() {
            if overlay_path(&name).is_none() {
                return Err(format!("The patch has a file outside lsb/ or web/: {name}"));
            }
            files += 1;
        }
    }
    if manifest.database.is_none() && files == 0 {
        return Err("The patch is empty.".into());
    }
    Ok(PatchInfo { file: path.display().to_string(), manifest, files, state: "pending" })
}

/// Copies a checked patch into the queue; it is applied on the next start.
pub fn queue(path: &Path, data_dir: &Path) -> Result<PatchInfo, String> {
    let mut info = inspect(path)?;
    let dir = patches_dir(data_dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let base = path.file_name().and_then(|n| n.to_str()).unwrap_or("patch.zip");
    let base = if base.to_ascii_lowercase().ends_with(".zip") { base.to_string() } else { format!("{base}.zip") };
    let dest = dir.join(&base);
    if dest != path {
        fs::copy(path, &dest).map_err(|e| format!("Could not copy the patch: {e}"))?;
    }
    info.file = dest.display().to_string();
    Ok(info)
}

/// Queued (pending) and applied patches, newest applied first.
pub fn list(data_dir: &Path) -> Vec<PatchInfo> {
    let mut out = Vec::new();
    for (dir, state) in [(patches_dir(data_dir), "pending"), (patches_dir(data_dir).join("applied"), "applied")] {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_zip(p)).collect();
        paths.sort();
        if state == "applied" {
            paths.reverse();
        }
        for p in paths {
            let mut info = match inspect(&p) {
                Ok(i) => i,
                Err(e) => PatchInfo {
                    file: p.display().to_string(),
                    manifest: Manifest { format: String::new(), version: 0, name: String::new(), description: e, created: String::new(), lsb_ref: String::new(), database: None, replace_database: false },
                    files: 0,
                    state: "invalid",
                },
            };
            if info.state != "invalid" {
                info.state = state;
            }
            out.push(info);
        }
    }
    out
}

fn is_zip(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// Applies every queued patch, oldest name first. Runs with the database up and
/// the game server not yet started. Each patch is moved to patches/applied/
/// (or patches/failed/) so it runs once.
pub fn apply_pending(data_dir: &Path, database: &db::Db, log: &dyn Fn(&str)) -> Result<usize, String> {
    let dir = patches_dir(data_dir);
    let Ok(rd) = fs::read_dir(&dir) else { return Ok(0) };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| is_zip(p)).collect();
    paths.sort();
    let mut applied = 0;
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_owned();
        match apply(&path, data_dir, database, log) {
            Ok(()) => {
                let done = dir.join("applied");
                let _ = fs::create_dir_all(&done);
                let _ = fs::rename(&path, done.join(&name));
                applied += 1;
            }
            Err(e) => {
                let failed = dir.join("failed");
                let _ = fs::create_dir_all(&failed);
                let _ = fs::rename(&path, failed.join(&name));
                return Err(format!("Patch {} failed: {e}", name.to_string_lossy()));
            }
        }
    }
    Ok(applied)
}

fn apply(path: &Path, data_dir: &Path, database: &db::Db, log: &dyn Fn(&str)) -> Result<(), String> {
    let info = inspect(path)?;
    let m = &info.manifest;
    log(&format!("patch {}: {}", path.display(), m.name));
    let mut z = open(path)?;
    if let Some(dbf) = &m.database {
        // Safety net: the current database, restorable by dropping the backup in as a patch.
        let backups = backups_dir(data_dir);
        fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
        let stamp = chrono_stamp();
        let backup = backups.join(format!("before-patch-{stamp}.sql.gz"));
        let has_tables = database
            .sql(None, &format!("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = '{}';", db::DATABASE))
            .map(|o| o.trim().parse::<u64>().unwrap_or(0) > 0)
            .unwrap_or(true);
        // A fresh install has nothing worth backing up.
        let dumped = if has_tables { database.dump(&backup) } else { Err("the database is empty".into()) };
        match dumped {
            Ok(()) => {
                log(&format!("backup {}", backup.display()));
                write_backup_patch(&backup, &backups.join(format!("restore-{stamp}.zip")))?;
            }
            Err(e) => log(&format!("backup skipped: {e}")),
        }
        if m.replace_database {
            database.sql(
                None,
                &format!(
                    "DROP DATABASE IF EXISTS `{d}`;\nCREATE DATABASE `{d}` CHARACTER SET utf8mb4 COLLATE utf8mb4_general_ci;\n",
                    d = db::DATABASE
                ),
            )?;
        }
        let entry = z.by_name(dbf).map_err(|e| e.to_string())?;
        let reader: Box<dyn Read> = if dbf.ends_with(".gz") { Box::new(flate2::read::GzDecoder::new(entry)) } else { Box::new(entry) };
        database.import_reader(reader, dbf)?;
        log("patch database imported");
    }
    // Files go to the overlay, which is laid over the server folder on every start.
    let overlay = overlay_dir(data_dir);
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let Some(rel) = overlay_path(e.name()) else { continue };
        let dest = overlay.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&dest).map_err(|e| format!("Could not write {}: {e}", dest.display()))?;
        std::io::copy(&mut e, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Copies server-data/overlay/ over the server folder (after updates too).
pub fn apply_overlay(data_dir: &Path, bundle_dir: &Path) -> Result<usize, String> {
    fn walk(src: &Path, dst: &Path, n: &mut usize) -> Result<(), String> {
        for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
            let (s, d) = (e.path(), dst.join(e.file_name()));
            if s.is_dir() {
                fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                walk(&s, &d, n)?;
            } else {
                fs::copy(&s, &d).map_err(|e| format!("Could not copy {} to {}: {e}", s.display(), d.display()))?;
                *n += 1;
            }
        }
        Ok(())
    }
    let overlay = overlay_dir(data_dir);
    let mut n = 0;
    for root in OVERLAY_ROOTS {
        let src = overlay.join(root);
        if src.is_dir() {
            walk(&src, &bundle_dir.join(root), &mut n)?;
        }
    }
    Ok(n)
}

/// A backup wrapped as a patch, so restoring is the same drag and drop.
fn write_backup_patch(sql_gz: &Path, dest: &Path) -> Result<(), String> {
    use std::io::Write;
    let f = fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut w = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let manifest = Manifest {
        format: FORMAT.into(),
        version: 1,
        name: format!("restore-{}", dest.file_stem().and_then(|s| s.to_str()).unwrap_or("backup").trim_start_matches("restore-")),
        description: "Database as it was before a patch was applied.".into(),
        created: chrono_stamp(),
        lsb_ref: String::new(),
        database: Some("db/xidb.sql.gz".into()),
        replace_database: true,
    };
    w.start_file(MANIFEST, opts).map_err(|e| e.to_string())?;
    w.write_all(serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?.as_bytes()).map_err(|e| e.to_string())?;
    w.start_file("db/xidb.sql.gz", opts).map_err(|e| e.to_string())?;
    let mut src = fs::File::open(sql_gz).map_err(|e| e.to_string())?;
    std::io::copy(&mut src, &mut w).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())?;
    let _ = fs::remove_file(sql_gz);
    Ok(())
}

/// UTC timestamp for file names (YYYYmmdd-HHMMSS) without a date crate.
fn chrono_stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = (secs / 86400, secs % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_paths_are_contained() {
        assert_eq!(overlay_path("files/lsb/settings/x.lua"), Some(PathBuf::from("lsb/settings/x.lua")));
        assert_eq!(overlay_path("files/web/data/a.json"), Some(PathBuf::from("web/data/a.json")));
        assert_eq!(overlay_path("files/lsb/../../evil"), None);
        assert_eq!(overlay_path("files/mariadb/bin/x"), None);
        assert_eq!(overlay_path("files//etc/passwd"), None);
        assert_eq!(overlay_path("db/x.sql"), None);
    }

    #[test]
    fn stamp_format() {
        let s = chrono_stamp();
        assert_eq!(s.len(), 15);
        assert!(s.starts_with("20"));
    }

    #[test]
    fn checks_patch_zip() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("psaxi-patch-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("p.zip");
        let mut w = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        w.start_file(MANIFEST, o).unwrap();
        w.write_all(br#"{"format":"psaxi-offline-patch","version":1,"name":"t","database":"db/xidb.sql","replace_database":true}"#).unwrap();
        w.start_file("db/xidb.sql", o).unwrap();
        w.write_all(b"SELECT 1;").unwrap();
        w.start_file("files/lsb/settings/a.lua", o).unwrap();
        w.write_all(b"--").unwrap();
        w.finish().unwrap();
        let info = inspect(&p).unwrap();
        assert!(info.manifest.replace_database);
        assert_eq!(info.files, 1);
        let q = queue(&p, &dir).unwrap();
        assert!(Path::new(&q.file).is_file());
        assert_eq!(list(&dir).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
