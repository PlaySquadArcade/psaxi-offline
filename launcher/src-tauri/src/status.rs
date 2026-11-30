use std::{
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::config;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    /// Round-trip connect time to the login server, None when unreachable.
    pub login_ms: Option<u64>,
    pub lobby: bool,
    pub profile: bool,
}

fn probe(server: &str, port: u16) -> Option<u64> {
    let addr = (server, port).to_socket_addrs().ok()?.next()?;
    let start = Instant::now();
    TcpStream::connect_timeout(&addr, Duration::from_millis(2500)).ok()?;
    Some(start.elapsed().as_millis() as u64)
}

/// Probes the lobby (54001) rather than the login port (54231): both are served
/// by xi_connect, but a bare connect to the TLS login port is logged as a failed
/// handshake on every check, which floods the server log.
pub fn check(server: &str) -> ServerStatus {
    let (lobby, profile) = std::thread::scope(|s| {
        let b = s.spawn(|| probe(server, config::VIEW_PORT));
        let c = s.spawn(|| probe(server, config::PROFILE_PORT));
        (b.join().ok().flatten(), c.join().ok().flatten())
    });
    ServerStatus { login_ms: lobby, lobby: lobby.is_some(), profile: profile.is_some() }
}
