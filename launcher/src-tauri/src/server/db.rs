//! The bundled MariaDB: first-time setup, schema import/upgrade, and running
//! SQL through the bundled `mariadb` client.

use std::{
    fs,
    io::Read,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use super::proc;

pub const DATABASE: &str = "xidb";
pub const USER: &str = "xi";

/// Login the game server and dashboard use (generated on first setup).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub user: String,
    pub password: String,
}

pub struct Db {
    pub mariadb_dir: PathBuf,
    pub datadir: PathBuf,
    pub port: u16,
    pub log_dir: PathBuf,
}

fn find(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    for n in names {
        for sub in ["bin", "scripts", ""] {
            let p = proc::exe(&dir.join(sub), n);
            if p.is_file() {
                return Some(p);
            }
            let p = dir.join(sub).join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn random_password() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..3u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

impl Db {
    pub fn server_exe(&self) -> Result<PathBuf, String> {
        find(&self.mariadb_dir, &["mariadbd", "mysqld"]).ok_or_else(|| format!("mariadbd not found in {}", self.mariadb_dir.display()))
    }

    fn client_exe(&self) -> Result<PathBuf, String> {
        find(&self.mariadb_dir, &["mariadb", "mysql"]).ok_or_else(|| format!("The mariadb client was not found in {}", self.mariadb_dir.display()))
    }

    pub fn initialized(&self) -> bool {
        self.datadir.join("mysql").is_dir()
    }

    /// Creates an empty data directory (system tables, passwordless root
    /// that only listens on 127.0.0.1).
    pub fn install(&self) -> Result<(), String> {
        // mariadb-install-db creates the folder itself (on Windows it refuses an existing one).
        let _ = fs::remove_dir_all(&self.datadir);
        if let Some(parent) = self.datadir.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
        let tool = find(&self.mariadb_dir, &["mariadb-install-db", "mysql_install_db"])
            .ok_or_else(|| format!("mariadb-install-db not found in {}", self.mariadb_dir.display()))?;
        let mut cmd = if cfg!(windows) {
            let mut c = proc::child_command(&tool);
            c.arg(format!("--datadir={}", self.datadir.display())).arg(format!("--port={}", self.port));
            c
        } else {
            // A shell script; run it with sh so a lost exec bit doesn't matter.
            let mut c = proc::child_command(Path::new("/bin/sh"));
            c.arg(&tool)
                .arg("--no-defaults")
                .arg(format!("--basedir={}", self.mariadb_dir.display()))
                .arg(format!("--datadir={}", self.datadir.display()))
                .arg("--auth-root-authentication-method=normal")
                .arg("--skip-test-db")
                .arg("--skip-name-resolve");
            c
        };
        cmd.current_dir(&self.mariadb_dir);
        proc::log_to(&mut cmd, &self.log_dir.join("mariadb-install.log"))?;
        let status = cmd.status().map_err(|e| format!("Could not run {}: {e}", tool.display()))?;
        if !status.success() || !self.initialized() {
            let _ = fs::remove_dir_all(&self.datadir);
            return Err(format!("Database setup failed ({status}). See {}", self.log_dir.join("mariadb-install.log").display()));
        }
        Ok(())
    }

    /// Command that runs the database server.
    pub fn server_command(&self) -> Result<Command, String> {
        let exe = self.server_exe()?;
        let mut cmd = proc::child_command(&exe);
        cmd.arg("--no-defaults")
            .arg(format!("--basedir={}", self.mariadb_dir.display()))
            .arg(format!("--datadir={}", self.datadir.display()))
            .arg(format!("--port={}", self.port))
            // Name resolution stays on: it maps 127.0.0.1 to 'localhost',
            // which is the only host root exists for after mariadb-install-db.
            .arg("--bind-address=127.0.0.1")
            .arg("--character-set-server=utf8mb4")
            .arg("--collation-server=utf8mb4_general_ci")
            .arg("--innodb-buffer-pool-size=256M")
            .arg("--max-connections=300")
            .arg("--max-allowed-packet=256M")
            .arg(format!("--lc-messages-dir={}", self.mariadb_dir.join("share").display()))
            .arg(format!("--log-error={}", self.log_dir.join("mariadb.err").display()));
        #[cfg(unix)]
        if unsafe { libc::geteuid() } == 0 {
            // mariadbd refuses to run as root unless told to.
            cmd.arg("--user=root");
        }
        if cfg!(unix) {
            // Unix socket paths are limited to ~107 bytes: keep it short.
            cmd.arg(format!("--socket={}", socket_path(self.port).display()))
                .arg(format!("--pid-file={}", self.datadir.join("mariadbd.pid").display()));
        }
        cmd.current_dir(&self.mariadb_dir);
        Ok(cmd)
    }

    pub fn wait_ready(&self, timeout: Duration) -> bool {
        port_open(self.port, timeout)
    }

    fn client(&self, user: &str, password: Option<&str>, database: Option<&str>) -> Result<Command, String> {
        let mut cmd = proc::child_command(&self.client_exe()?);
        cmd.arg("--no-defaults")
            .arg("--protocol=TCP")
            .arg("-h127.0.0.1")
            .arg(format!("-P{}", self.port))
            .arg(format!("-u{user}"))
            .arg("--default-character-set=utf8mb4")
            .arg("--batch")
            .arg("--skip-column-names");
        if let Some(p) = password {
            cmd.arg(format!("-p{p}"));
        }
        if let Some(d) = database {
            cmd.arg(d);
        }
        Ok(cmd)
    }

    /// Runs SQL as root, feeding it on stdin. Returns stdout.
    pub fn run_sql(&self, database: Option<&str>, sql: &mut dyn Read) -> Result<String, String> {
        let mut cmd = self.client("root", None, database)?;
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("Could not run the mariadb client: {e}"))?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        let out = child.stdout.take();
        let err = child.stderr.take();
        let reader_out = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut o) = out {
                let _ = o.read_to_string(&mut s);
            }
            s
        });
        let reader_err = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut o) = err {
                let _ = o.read_to_string(&mut s);
            }
            s
        });
        let copy = std::io::copy(sql, &mut stdin);
        drop(stdin);
        let status = child.wait().map_err(|e| e.to_string())?;
        let stdout = reader_out.join().unwrap_or_default();
        let stderr = reader_err.join().unwrap_or_default();
        copy.map_err(|e| format!("SQL import interrupted: {e}. {stderr}"))?;
        if !status.success() {
            return Err(format!("SQL failed: {}", stderr.trim()));
        }
        Ok(stdout)
    }

    pub fn sql(&self, database: Option<&str>, sql: &str) -> Result<String, String> {
        self.run_sql(database, &mut sql.as_bytes())
    }

    /// Imports a .sql or .sql.gz file into the game database.
    pub fn import(&self, file: &Path) -> Result<(), String> {
        let f = fs::File::open(file).map_err(|e| format!("Could not open {}: {e}", file.display()))?;
        let f = std::io::BufReader::with_capacity(1 << 20, f);
        let reader: Box<dyn Read> = if file.extension().is_some_and(|e| e == "gz") {
            Box::new(flate2::read::GzDecoder::new(f))
        } else {
            Box::new(f)
        };
        self.import_reader(reader, &file.display().to_string())
    }

    /// Feeds SQL into the game database (bulk-load settings around it).
    pub fn import_reader(&self, mut reader: Box<dyn Read + '_>, label: &str) -> Result<(), String> {
        // Faster bulk load; the import files set their own session variables too.
        let mut prefix: &[u8] = b"SET FOREIGN_KEY_CHECKS=0; SET UNIQUE_CHECKS=0; SET autocommit=0;\n";
        let mut suffix: &[u8] = b"\nCOMMIT;\n";
        let mut chained = (&mut prefix).chain(reader.as_mut()).chain(&mut suffix);
        self.run_sql(Some(DATABASE), &mut chained).map(|_| ()).map_err(|e| format!("{label}: {e}"))
    }

    /// Dumps the game database to a .sql.gz file with the bundled mariadb-dump.
    pub fn dump(&self, out: &Path) -> Result<(), String> {
        let exe = find(&self.mariadb_dir, &["mariadb-dump", "mysqldump"]).ok_or("mariadb-dump is not in this server bundle")?;
        let mut cmd = proc::child_command(&exe);
        cmd.arg("--no-defaults")
            .arg("--protocol=TCP")
            .arg("-h127.0.0.1")
            .arg(format!("-P{}", self.port))
            .arg("-uroot")
            .args(["--single-transaction", "--quick", "--skip-lock-tables", "--no-tablespaces", "--routines", "--triggers", "--hex-blob"])
            .arg("--default-character-set=utf8mb4")
            .arg(DATABASE)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("Could not run mariadb-dump: {e}"))?;
        let mut stdout = child.stdout.take().ok_or("no stdout")?;
        let mut err = child.stderr.take();
        let reader_err = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = err.as_mut() {
                let _ = e.read_to_string(&mut s);
            }
            s
        });
        let file = fs::File::create(out).map_err(|e| format!("Could not write {}: {e}", out.display()))?;
        let mut gz = flate2::write::GzEncoder::new(std::io::BufWriter::new(file), flate2::Compression::default());
        let copied = std::io::copy(&mut stdout, &mut gz).and_then(|_| gz.finish().map(|_| ()));
        let status = child.wait().map_err(|e| e.to_string())?;
        let stderr = reader_err.join().unwrap_or_default();
        if let Err(e) = copied.map_err(|e| e.to_string()).and_then(|_| if status.success() { Ok(()) } else { Err(stderr.trim().to_string()) }) {
            let _ = fs::remove_file(out);
            return Err(format!("mariadb-dump failed: {e}"));
        }
        Ok(())
    }

    /// Creates the game database and its login (first setup), or returns the
    /// existing login.
    pub fn ensure_login(&self, creds_file: &Path) -> Result<Credentials, String> {
        if let Some(c) = fs::read_to_string(creds_file).ok().and_then(|s| serde_json::from_str::<Credentials>(&s).ok()) {
            return Ok(c);
        }
        let c = Credentials { user: USER.into(), password: random_password() };
        self.sql(
            None,
            &format!(
                "CREATE DATABASE IF NOT EXISTS `{DATABASE}` CHARACTER SET utf8mb4 COLLATE utf8mb4_general_ci;\n\
                 CREATE USER IF NOT EXISTS '{u}'@'localhost' IDENTIFIED BY '{p}';\n\
                 CREATE USER IF NOT EXISTS '{u}'@'127.0.0.1' IDENTIFIED BY '{p}';\n\
                 ALTER USER '{u}'@'localhost' IDENTIFIED BY '{p}';\n\
                 ALTER USER '{u}'@'127.0.0.1' IDENTIFIED BY '{p}';\n\
                 GRANT ALL PRIVILEGES ON `{DATABASE}`.* TO '{u}'@'localhost';\n\
                 GRANT ALL PRIVILEGES ON `{DATABASE}`.* TO '{u}'@'127.0.0.1';\n\
                 FLUSH PRIVILEGES;\n",
                u = c.user,
                p = c.password
            ),
        )?;
        let json = serde_json::to_string_pretty(&c).map_err(|e| e.to_string())?;
        write_private(creds_file, &json)?;
        Ok(c)
    }

    /// Clean shutdown through the client (`SHUTDOWN` statement).
    pub fn shutdown(&self) {
        let _ = self.sql(None, "SHUTDOWN;");
    }
}

/// Writes a file only the current user can read (Linux); Windows' per-user
/// AppData is already private.
pub fn write_private(path: &Path, contents: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        f.write_all(contents.as_bytes()).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    fs::write(path, contents).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

#[cfg(unix)]
fn socket_path(port: u16) -> PathBuf {
    std::env::temp_dir().join(format!("psaxi-offline-db-{port}.sock"))
}
#[cfg(not(unix))]
fn socket_path(port: u16) -> PathBuf {
    PathBuf::from(format!("psaxi-offline-db-{port}"))
}

/// True once something accepts TCP connections on 127.0.0.1:`port`.
pub fn port_open(port: u16, timeout: Duration) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = Instant::now() + timeout;
    loop {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Escapes a string for a single-quoted SQL literal.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            '\0' => {}
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn quotes_sql() {
        assert_eq!(quote("a'b\\c"), "'a''b\\\\c'");
    }
}
