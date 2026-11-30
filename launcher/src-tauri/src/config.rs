//! Server and client constants. Change these when the server moves or the
//! server starts requiring a newer xiloader.

/// Server the client connects to in Solo / Host mode (the local server).
/// Join mode uses the host's address from Settings.
pub const DEFAULT_SERVER: &str = "127.0.0.1";

/// LandSandBoat ports (settings/default/network.lua).
pub const AUTH_PORT: u16 = 54231;
pub const VIEW_PORT: u16 = 54001;
pub const PROFILE_PORT: u16 = 51220;

/// xiloader version sent to the auth server. Must match the xiloader.exe
/// shipped in the client's bootloader folder (the server rejects mismatches).
pub const XILOADER_VERSION: [u8; 3] = [2, 2, 0];

/// Optional SHA-256 (hex, no separators) of the auth server's TLS certificate.
/// When set, account requests refuse any other certificate. xiloader itself
/// accepts any certificate, so this is off by default.
pub const AUTH_CERT_SHA256: Option<&str> = None;

/// Default address the game client (and client mods) download from: the PSA XI
/// launcher update server. Players can point it at another client source in
/// Settings, or just link a client folder they already have.
pub const DEFAULT_CLIENT_SOURCE: &str = "http://147.189.168.120:8580";

/// Default release feed: launcher self-updates (latest.json) and the server
/// bundle (psaxi-offline-server-<platform>.json) of the public GitHub repo.
/// Only contacted when "Check for updates" is on, or when the player asks for
/// a download.
pub const DEFAULT_RELEASE_SOURCE: &str = "https://github.com/PlaySquadArcade/psaxi-offline/releases/latest/download";

/// Public half of the PSA XI client update signing key. Client manifests from
/// the client source must be signed with the matching private key (Settings can
/// override it for another client source).
pub const CLIENT_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMwODhEOENGOTRCQ0JDRTEKUldUaHZMeVV6OWlJTU8vNEx5NEdKYStYRFZqZlF2bzBrYUtPNVBQS3p5Qk5oVkY4bE1oZ0ZENzgK";

/// Windows Credential Manager service name for remembered passwords.
#[cfg(windows)]
pub const KEYRING_SERVICE: &str = "PSAXI-Offline";

/// Boot config shipped with the client, used as the template.
pub const BOOT_TEMPLATE: &str = "psaxi.ini";
/// Boot config the launcher writes next to the template on every launch.
pub const BOOT_GENERATED: &str = "psaxi-launcher.ini";
/// Startup script the launcher writes (a copy of the client's script with the
/// chosen frame rate) so the client's own default.txt is never modified.
pub const SCRIPT_GENERATED: &str = "psaxi-launcher.txt";

/// Custom frame rate range offered in Settings (0 = uncapped is also allowed).
pub const FPS_MIN: u16 = 15;
pub const FPS_MAX: u16 = 240;
/// Ashita addon the launcher installs to pace frames at custom rates.
pub const FPSCAP_ADDON: &str = "fpscap";

/// Files that must exist (relative to the game folder) for it to be valid.
/// Any Ashita v4 client works; the boot config and the game's own location
/// are checked separately (launch::validate_game_dir).
pub const REQUIRED_FILES: &[&str] = &["Ashita-cli.exe", "bootloader/xiloader.exe"];
