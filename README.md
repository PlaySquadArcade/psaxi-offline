# PSAXI-Offline

The whole [PSA XI](https://xi.playsquadarcade.com) Final Fantasy XI experience on your own PC, with no internet
needed. One launcher runs a local copy of the PSA XI server (LandSandBoat with all of PSA XI's settings,
modules and the web dashboard) and starts the game connected to it. It does solo play, dual boxing, and LAN
games with friends.

Windows and Linux (including Steam Deck), built with Tauri like the PSA XI launcher.

## Download

Grab the newest build from [**Releases**](https://github.com/PlaySquadArcade/psaxi-offline/releases/latest).
Every push to `main` builds and publishes a new one.

| File | What |
|---|---|
| `PSAXI-Offline-Portable-windows-x64.zip` | **Windows, all in one folder.** Unzip somewhere writable and run `PSAXI-Offline.exe`. |
| `PSAXI-Offline-Portable-linux-x64.tar.gz` | **Linux / Steam Deck, all in one folder.** Extract and run `PSAXI-Offline.AppImage`. |
| `PSAXI-Offline_<v>_x64-setup.exe` | Small Windows installer. Downloads the server once, on first Play. |
| `PSAXI-Offline_<v>_amd64.AppImage` | Small Linux launcher. Downloads the server once, on first Play. |

You also need an FFXI client. In **Settings**, either link a client folder you already have, or download PSA XI's
client into an empty folder. The client download address is configurable (default: the PSA XI update server). Any
Ashita v4 client folder works, so you can keep playing even if the PSA client server is gone.

## Using it

**Play tab**

- **Solo**: the server runs on this PC, for you only. Press Play: the server starts (about 30 s), your account is
  created on first use, and the game logs in. The server stops a minute after the last game window closes
  (Server settings > *Stop the server…*).
- **Host LAN game**: same, but other PCs on your network can join. They show up in your friends' *Find LAN games*
  list. Windows will ask to let the server through the firewall: allow it on private networks.
- **Join LAN game**: play on another PC's server. *Find LAN games* lists hosts on the network, or type the
  address. Your account is created on the host the first time you play.
- **Dual box**: tick it and enter a second account. Play starts both game windows, the second ~9 s after the first.

**Server tab**: start, stop and restart; per-process status; live logs; open the web dashboard; and
download or update the server files.

**Importing a server (snapshots and patches)**: drag a server patch `.zip` onto the launcher window, or use
*Import a server snapshot* on the Server tab (you can also drop the file into `server-data/patches/` by hand). It
applies on the next server start: the current database is backed up first, and a `restore-*.zip` is saved in
`server-data/backups/`. Dropping that file in restores the old database the same way. A patch holds
`psaxi-patch.json`, an optional `db/xidb.sql.gz` (the game database), and optional `files/lsb/...` or
`files/web/...` files laid over the server folder. Those files are kept across server updates.

Making a snapshot of the online server (run on the server host): `tools/snapshot-live.sh [out-dir]`. It dumps the live
database without locking it, so players stay online. The scrub runs in a throwaway MariaDB 11.4, the version the
launcher bundles: every account password becomes `password`, emails are cleared, and sessions, TOTP secrets, trust
tokens, IP records and audit and chat logs are wiped. The output is `snapshots/psaxi-live-<time>.zip`. It still has
every account name and character, so share it only with the people it's meant for; `snapshots/` is gitignored.

**Server settings tab** (applies on the next server start):

- The PSA XI changes as plain controls: EXP rates, skill-ups, crafting, fishing, movement speed, resting tick,
  outpost warps, starting gil, NM lottery, 1-hour ability recast, merit cap, AH fees, and the AH Market bot.
- Server name, GM powers for every character, the web dashboard on/off, auto-stop, account creation, and the LAN
  address to hand out.
- Each PSA XI module (`modules/psaxi/*.lua`) can be switched on or off.
- **Every** LandSandBoat setting (`settings/default/*.lua`), searchable, with its default and description.
- *PSA XI settings* / *Retail settings* buttons reset everything in one click.

**Settings tab**: the client folder, the client download address and its signing key, the boot config (for other
client flavors), the frame rate, graphics, sound, controller, and **Check for updates**. That toggle is **off by
default**. When it's off the launcher never goes online by itself; it only does when you press a download or check
button. When it's on, the launcher checks the release feed for launcher and server updates at start, and checks
the client source for game file updates before Play.

**Web dashboard** (Server tab > *Open dashboard*, `http://127.0.0.1:54380`): the PSA XI site running locally,
with characters, AH Market, bazaar, items, the 3D viewer and GM tools. Log in with your game account.

## How it works

```
PSAXI-Offline (window) ── starts ──► PSAXI-Offline --supervise (headless, keeps running)
                                       ├─ mariadbd         127.0.0.1:54306  (data/server-data/db)
                                       ├─ xi_connect       :54001 :54230 :54231
                                       ├─ xi_search        :54002
                                       ├─ xi_world         (ZMQ 127.0.0.1:54003)
                                       ├─ xi_map           :54230/udp
                                       ├─ node web         :54380  (PSA XI dashboard + AH Market)
                                       └─ LAN beacon       udp 54399 (Host mode)
Ashita + xiloader ── logs in to 127.0.0.1 (Solo) / the host's LAN IP (Host, Join)
```

- The **supervisor** is the launcher binary run headless. It outlives the window, so the window can close
  (Steam Deck Game Mode needs that), restarts crashed processes, stops cleanly, and answers `status`/`stop` on
  `127.0.0.1:54390`. Server processes die with it (Windows job object, Linux `PDEATHSIG`).
- **First start** creates the database (`mariadb-install-db`), a private DB login, and imports LandSandBoat's
  data plus the PSA XI tweaks. When the server bundle changes, the game data tables are re-imported and player
  tables are kept.
- **Settings** are written to `lsb/settings/psaxi_offline.lua`, which LandSandBoat loads after its defaults. Using
  a Lua file keeps booleans as booleans, which env vars can't. Modules are written to `lsb/modules/init.txt`. The
  zone IP, the 1-hour recast and GM levels are set in the database at each start.
- **Data** lives in `%LOCALAPPDATA%\com.playsquadarcade.offline` (Windows) or
  `~/.local/share/com.playsquadarcade.offline` (Linux). Portable copies keep everything in `data/` next to the
  program instead. Back up `server-data/db` to keep your characters.

## Repository

| Path | What |
|---|---|
| `launcher/` | The Tauri app (Rust + plain HTML/JS). Forked from `PlaySquadArcade/psaxi-launcher`; the server side is `launcher/src-tauri/src/server/`. |
| `bundle/` | Builds the server bundle: LandSandBoat (pinned in `bundle/versions.env`), portable MariaDB and Node, the PSA XI modules and dashboard, the DB import, and the settings schema. See `bundle/README.md`. |
| `.github/workflows/release.yml` | CI: builds everything for Windows and Linux and publishes the release + update feeds. |
| `tools/assemble-release.sh` | Builds the release assets (portable archives, `latest.json`, signed server feeds). |

The PSA XI modules and dashboard come from the private `PlaySquadArcade/psaxi` repo at build time.

### Release secrets

| Secret | Use |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Sign launcher updates and the server feeds (public key: `launcher/src-tauri/release-pubkey.txt`). |
| `PSAXI_DEPLOY_KEY` | Read-only deploy key for `PlaySquadArcade/psaxi`. |

### Develop

```sh
cd launcher && npm install && npm run dev       # needs Rust + the Tauri prerequisites
launcher/tools/check.sh [check|test|fmt]        # type-check / test in the Linux build container
bundle/build-linux.sh                           # build the Linux server bundle (Docker)
```

Point a dev launcher at a local bundle with Server > *Use a server folder…*.

## Licenses

LandSandBoat is GPL-3.0; this repo is GPL-3.0 too (`LICENSE`). FINAL FANTASY XI is © SQUARE ENIX. No game client
files are part of this repo or its releases.
