//! LAN play: the host announces itself with a small UDP broadcast every few
//! seconds; "Find LAN games" listens for those announcements.

use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

/// UDP port of the LAN announcements.
pub const BEACON_PORT: u16 = 54399;
const MAGIC: &str = "psaxi-offline";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Beacon {
    pub magic: String,
    pub name: String,
    pub version: String,
    /// Address players connect to (the host's LAN address).
    pub address: String,
    pub players: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanHost {
    pub name: String,
    pub version: String,
    pub address: String,
    pub players: usize,
}

pub fn beacon_bytes(name: &str, version: &str, address: &str, players: usize) -> Vec<u8> {
    serde_json::to_vec(&Beacon {
        magic: MAGIC.into(),
        name: name.into(),
        version: version.into(),
        address: address.into(),
        players,
    })
    .unwrap_or_default()
}

/// Sends one announcement to the LAN (global and the interface's subnet broadcast).
pub fn announce(socket: &UdpSocket, payload: &[u8], address: &str) {
    let _ = socket.send_to(payload, SocketAddr::from((Ipv4Addr::BROADCAST, BEACON_PORT)));
    if let Ok(IpAddr::V4(ip)) = address.parse::<IpAddr>() {
        // /24 subnet broadcast: some routers drop 255.255.255.255.
        let o = ip.octets();
        let _ = socket.send_to(payload, SocketAddr::from((Ipv4Addr::new(o[0], o[1], o[2], 255), BEACON_PORT)));
    }
}

pub fn beacon_socket() -> Option<UdpSocket> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.set_broadcast(true).ok()?;
    Some(s)
}

/// Listens for host announcements for `wait`.
pub fn scan(wait: Duration) -> Result<Vec<LanHost>, String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, BEACON_PORT))
        .map_err(|e| format!("Could not listen for LAN games on UDP port {BEACON_PORT}: {e}"))?;
    socket.set_read_timeout(Some(Duration::from_millis(250))).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + wait;
    let mut found: BTreeMap<String, LanHost> = BTreeMap::new();
    let mut buf = [0u8; 1024];
    while Instant::now() < deadline {
        let Ok((n, from)) = socket.recv_from(&mut buf) else { continue };
        let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n]) else { continue };
        if b.magic != MAGIC {
            continue;
        }
        // Trust what we saw the packet come from over what it claims.
        let address = if b.address.is_empty() || b.address == "0.0.0.0" { from.ip().to_string() } else { b.address.clone() };
        found.insert(address.clone(), LanHost { name: b.name, version: b.version, address, players: b.players });
    }
    Ok(found.into_values().collect())
}

/// This machine's IPv4 addresses that other LAN machines could reach, best first.
pub fn local_ips() -> Vec<String> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    if let Ok(list) = local_ip_address::list_afinet_netifas() {
        for (_, ip) in list {
            if let IpAddr::V4(v4) = ip {
                if !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified() && !out.contains(&v4) {
                    out.push(v4);
                }
            }
        }
    }
    // Private LAN ranges first (192.168, 10, 172.16-31), then anything else.
    out.sort_by_key(|ip| {
        let o = ip.octets();
        match o {
            [192, 168, ..] => 0,
            [10, ..] => 1,
            [172, b, ..] if (16..=31).contains(&b) => 2,
            [100, b, ..] if (64..=127).contains(&b) => 3, // CGNAT / Tailscale
            _ => 4,
        }
    });
    out.into_iter().map(|ip| ip.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_roundtrip() {
        let b = beacon_bytes("Sais's game", "1.0.0", "192.168.1.20", 2);
        let parsed: Beacon = serde_json::from_slice(&b).unwrap();
        assert_eq!(parsed.magic, MAGIC);
        assert_eq!(parsed.address, "192.168.1.20");
        assert_eq!(parsed.players, 2);
    }
}
