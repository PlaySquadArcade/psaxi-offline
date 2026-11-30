//! Native client for the LandSandBoat auth server (xi_connect, port 54231).
//!
//! Mirrors xiloader v2.2.0 (src/network.cpp VerifyAccount): a TLS 1.3
//! connection carrying one JSON request and one JSON reply.
//!   request: {username, password, otp, new_password, version: [x,y,z], command}
//!   reply:   {result: <code>, ...} or {error_message: "..."}

use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::Duration,
};

use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{ring, verify_tls12_signature, verify_tls13_signature_with_raw_key, CryptoProvider},
    pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime},
    ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::config;

const CMD_CREATE_ACCOUNT: u8 = 0x20;
const CMD_CHANGE_PASSWORD: u8 = 0x30;

const RES_CREATE_OK: i64 = 0x03;
const RES_CREATE_TAKEN: i64 = 0x04;
const RES_PASSWORD_OK: i64 = 0x06;
const RES_PASSWORD_FAILED: i64 = 0x07;
const RES_CREATE_DISABLED: i64 = 0x08;
const RES_CREATE_FAILED: i64 = 0x09;
const RES_ALREADY_LOGGED_IN: i64 = 0x0A;
const RES_VERSION_MISMATCH: i64 = 0x0B;

/// Accepts the server's self-signed certificate like xiloader does
/// (MBEDTLS_SSL_VERIFY_OPTIONAL), optionally pinned to a known fingerprint.
#[derive(Debug)]
struct ServerCert {
    provider: Arc<CryptoProvider>,
    pin: Option<String>,
}

impl ServerCertVerifier for ServerCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Some(pin) = &self.pin {
            let digest = Sha256::digest(end_entity.as_ref());
            let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            if !hex.eq_ignore_ascii_case(pin) {
                return Err(rustls::Error::General("server certificate does not match the pinned fingerprint".into()));
            }
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    /// LandSandBoat's generated certificate is X.509 v1, which webpki refuses
    /// to parse, so the handshake signature is checked against the
    /// certificate's public key directly.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let (_, parsed) = x509_parser::parse_x509_certificate(cert.as_ref())
            .map_err(|e| rustls::Error::General(format!("unreadable server certificate: {e}")))?;
        let spki = SubjectPublicKeyInfoDer::from(parsed.tbs_certificate.subject_pki.raw);
        verify_tls13_signature_with_raw_key(message, &spki, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_config() -> Result<Arc<ClientConfig>, String> {
    let provider = Arc::new(ring::default_provider());
    let verifier = ServerCert {
        provider: provider.clone(),
        pin: config::AUTH_CERT_SHA256.map(str::to_string),
    };
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// Sends one request to the auth server and returns its JSON reply.
fn request(server: &str, body: &Value) -> Result<Value, String> {
    let addr = (server, config::AUTH_PORT)
        .to_socket_addrs()
        .map_err(|e| format!("Could not resolve {server}: {e}"))?
        .next()
        .ok_or_else(|| format!("Could not resolve {server}"))?;

    let sock = TcpStream::connect_timeout(&addr, Duration::from_secs(6))
        .map_err(|e| format!("Could not reach the login server ({e}). Is the server online?"))?;
    sock.set_read_timeout(Some(Duration::from_secs(15))).ok();
    sock.set_write_timeout(Some(Duration::from_secs(15))).ok();

    let name = ServerName::try_from(server.to_string()).map_err(|e| e.to_string())?;
    let conn = ClientConnection::new(tls_config()?, name).map_err(|e| e.to_string())?;
    let mut tls = StreamOwned::new(conn, sock);

    tls.write_all(body.to_string().as_bytes())
        .and_then(|_| tls.flush())
        .map_err(|e| format!("Secure connection to the login server failed: {e}"))?;

    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match tls.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if serde_json::from_slice::<Value>(&buf).is_ok() {
                    break;
                }
            }
            // xi_connect may close without a TLS close_notify.
            Err(e) if e.kind() == ErrorKind::UnexpectedEof && !buf.is_empty() => break,
            Err(e) => return Err(format!("The login server did not reply: {e}")),
        }
    }

    serde_json::from_slice(&buf).map_err(|_| "The login server sent an invalid reply.".to_string())
}

fn body(command: u8, username: &str, password: &str, new_password: &str, otp: &str) -> Value {
    json!({
        "username": username,
        "password": password,
        "otp": otp,
        "new_password": new_password,
        "version": config::XILOADER_VERSION,
        "command": command,
    })
}

/// Returns the result code, or the server's error message as Err.
fn result_code(reply: &Value) -> Result<i64, String> {
    if let Some(msg) = reply.get("error_message").and_then(Value::as_str) {
        if !msg.is_empty() {
            return Err(msg.trim().to_string());
        }
    }
    reply
        .get("result")
        .and_then(Value::as_i64)
        .ok_or_else(|| "The login server sent a reply without a result.".to_string())
}

fn common_error(code: i64) -> String {
    match code {
        RES_ALREADY_LOGGED_IN => "That account is already logged in.".into(),
        RES_VERSION_MISMATCH => "This launcher's xiloader version is not supported by the server. Please update.".into(),
        other => format!("The login server sent an unexpected result (0x{other:02X})."),
    }
}

pub fn validate_credentials(username: &str, password: &str) -> Result<(), String> {
    let ulen = username.chars().count();
    if !(3..=15).contains(&ulen) {
        return Err("Username must be 3-15 characters.".into());
    }
    if !username.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Username may only contain letters and numbers.".into());
    }
    validate_password(password)
}

pub fn validate_password(password: &str) -> Result<(), String> {
    let plen = password.chars().count();
    if !(6..=32).contains(&plen) {
        return Err("Password must be 6-32 characters.".into());
    }
    Ok(())
}

pub fn create_account(server: &str, username: &str, password: &str) -> Result<String, String> {
    validate_credentials(username, password)?;
    let reply = request(server, &body(CMD_CREATE_ACCOUNT, username, password, "", ""))?;
    match result_code(&reply)? {
        RES_CREATE_OK => Ok("Account created! You can log in now.".into()),
        RES_CREATE_TAKEN => Err("That username is already taken.".into()),
        RES_CREATE_DISABLED => Err("Account creation is currently disabled on this server.".into()),
        RES_CREATE_FAILED => Err("The server could not create the account. Please try again later.".into()),
        other => Err(common_error(other)),
    }
}

/// Creates the account unless it exists. Ok(true): created, Ok(false): the
/// name was already taken (presumably by this player on this server).
pub fn ensure_account(server: &str, username: &str, password: &str) -> Result<bool, String> {
    validate_credentials(username, password)?;
    let reply = request(server, &body(CMD_CREATE_ACCOUNT, username, password, "", ""))?;
    match result_code(&reply)? {
        RES_CREATE_OK => Ok(true),
        RES_CREATE_TAKEN => Ok(false),
        RES_CREATE_DISABLED => Err("Account creation is turned off on this server. Ask the host to create your account, or turn it on in Server settings.".into()),
        RES_CREATE_FAILED => Err("The server could not create the account.".into()),
        other => Err(common_error(other)),
    }
}

pub fn change_password(
    server: &str,
    username: &str,
    password: &str,
    new_password: &str,
    otp: &str,
) -> Result<String, String> {
    validate_password(new_password)?;
    let reply = request(server, &body(CMD_CHANGE_PASSWORD, username, password, new_password, otp))?;
    match result_code(&reply)? {
        RES_PASSWORD_OK => Ok("Password changed.".into()),
        RES_PASSWORD_FAILED => {
            Err("Could not change the password. Check your username, current password and OTP code.".into())
        }
        other => Err(common_error(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_rules() {
        assert!(validate_credentials("abc", "secret1").is_ok());
        assert!(validate_credentials("ab", "secret1").is_err());
        assert!(validate_credentials("bad name", "secret1").is_err());
        assert!(validate_credentials("abc", "short").is_err());
    }

    /// Live check against the real server: a request with an unsupported
    /// xiloader version is rejected before any account lookup, so this has no
    /// side effects. Run with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_server_tls_roundtrip() {
        let mut b = body(CMD_CHANGE_PASSWORD, "probe", "probeprobe", "probeprobe", "");
        b["version"] = json!([0, 0, 0]);
        let reply = request(config::DEFAULT_SERVER, &b).expect("TLS round trip");
        let err = result_code(&reply).expect_err("server should reject version 0.0.0");
        println!("server replied: {err}");
        assert!(err.contains("xiloader"), "unexpected reply: {err}");
    }
}
