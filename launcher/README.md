# PSAXI-Offline launcher

Tauri 2 app (Rust + plain HTML/CSS/JS), forked from `PlaySquadArcade/psaxi-launcher`. See the repo's
top-level README for what it does.

| Part | Where |
|---|---|
| Local server: paths, settings → run config, Tauri commands | `src-tauri/src/server/mod.rs` |
| Headless supervisor (`--supervise <run.json>`): DB setup/import, process start order, restarts, auto-stop, control port | `src-tauri/src/server/supervisor.rs` |
| Bundled MariaDB (install-db, imports, SQL via the `mariadb` client) | `src-tauri/src/server/db.rs` |
| Server bundle install / update feed (signed, SHA-256 checked) | `src-tauri/src/server/bundle.rs` |
| LAN beacon + scan, local addresses | `src-tauri/src/server/lan.rs` |
| PSA XI preset (the live server's XI_* overrides) | `src-tauri/src/server/preset.rs` |
| Child processes (job object / PDEATHSIG, hidden windows) | `src-tauri/src/server/proc.rs` |
| Game launch (Ashita + xiloader), boot config fallback for other clients | `src-tauri/src/launch.rs`, `resources/` |
| UI: Play / Server / Accounts | `src/server.js` |
| UI: Server settings | `src/srvset.js` |
| UI: Settings, game settings, mods, updates | `src/main.js`, `src/game.js`, `src/mods.js`, `src/updates.js` |

Inherited from the PSA launcher (unchanged in spirit): client download/repair from a signed manifest
(`client_update.rs`), client mods (`mods.rs`), FFXI registry settings (`registry.rs`), Linux/Proton
(`linux/platform.rs`), and account create/change password over LSB's auth port (`auth.rs`).

```sh
npm install
npm run dev                 # hot reload
npm run build               # installer for this OS
tools/check.sh test         # Rust tests in the Linux build container (Docker)
```

Windows code paths can be type-checked from Linux:
`docker build -t psaxi-offline-windows-check tools/windows-check` (after building `tools/linux-build` as
`psaxi-offline-linux-build`), then `cargo check --target x86_64-pc-windows-gnu` inside it.
