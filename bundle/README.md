# PSAXI-Offline server bundle

Everything the launcher needs to run a PSA XI server on the player's own machine, with no
Docker and no system packages: LandSandBoat (pinned to the commit the live server runs),
a portable MariaDB, a portable Node, the PSA XI Lua modules and the PSA XI web dashboard.

Pins are in `versions.env`: `LSB_REF`, `MARIADB_VERSION` (11.4 LTS), `NODE_VERSION` (22 LTS),
`MESHES_IMAGE` and `GCC_VERSION`.

## Layout (the launcher's contract)

```
server/
  bundle.json            {version, platform (linux-x64|windows-x64), lsb_ref, psaxi_ref,
                          mariadb_version, node_version, built_at}
  lsb/                   run every binary with cwd = lsb/
    xi_connect xi_search xi_world xi_map xi_profile   (.exe on Windows)
    lib/*.so             Linux: bundled shared libs (RPATH $ORIGIN/lib); glibc >= 2.39 from the system
    *.dll                Windows: LSB's runtime DLLs + the MSVC CRT (app-local)
    scripts/ data/ res/  LSB runtime files (data/ zone YAML already NM-boosted by psaxi nm_boost.py)
    settings/default/    LSB defaults; override with XI_<FILE>_<KEY> env vars
    modules/             upstream modules + modules/psaxi/*.lua; init.txt is upstream's and
                         is REWRITTEN by the launcher (one line per enabled module)
    navmeshes/ ximeshes/ LandSandBoat meshes (mob pathing / line of sight; dashboard 3D maps)
    log/                 LSB writes its logs here (must be writable)
  mariadb/
    bin/ mariadbd mariadb mariadb-admin mariadb-dump my_print_defaults (+ resolveip on Linux,
         + mariadb-install-db.exe and DLLs on Windows)
    scripts/mariadb-install-db   (Linux; a sh script)
    share/               errmsg (english), charsets, bootstrap SQL
    lib/                 Linux: libcrypt.so.1 (missing on Arch/SteamOS)
  node/node[.exe]
  web/                   `node server/index.js` (dist/, data/, server/, node_modules/, package.json)
  db/
    player-schema.sql.gz player tables (dbtool's player_data), idempotent: CREATE TABLE IF NOT
                         EXISTS + INSERT IGNORE seeds, no DROP. Run on install AND every update.
    static.sql.gz        every other sql/*.sql in dbtool order, triggers.sql last. DROP+CREATE:
                         re-run on every bundle update (= dbtool update).
    psaxi.sql            PSA XI tweaks (SP recast 120s, starter gear EXP latents); run after static.
    schema_version.txt   LSB_REF
  schema/
    settings.json        every LSB setting: {file, key, env, default, type, comment, section[, raw]}
                         type table = can't be set by env (hide); raw = Shift-JIS bytes (read-only)
    modules.json         psaxi modules: {id, file, name, description, required, settings:[{env,
                         default, description, min, max}]}
    psaxi-defaults.json  {env: the live server's XI_* overrides, web_env: dashboard/AH Market
                         defaults, sp_ability_recast, init_modules: upstream init.txt lines to keep}
```

### Runtime sequence (see `test/run-bundle.sh`, which does exactly this)

1. **First run**: `mariadb-install-db` (Linux: `mariadb/scripts/mariadb-install-db --no-defaults
   --basedir=<mariadb> --datadir=<data>/db --auth-root-authentication-method=normal --skip-test-db
   --skip-name-resolve`; Windows: `mariadb-install-db.exe --datadir=<data>\db`). Keep the datadir
   outside `server/` so bundle updates don't touch it.
2. Start `mariadbd --no-defaults --basedir=<mariadb> --datadir=<data>/db --port=<p>
   --bind-address=127.0.0.1 --skip-name-resolve --character-set-server=utf8mb4
   --collation-server=utf8mb4_general_ci --lc-messages-dir=<mariadb>/share` (Linux also
   `--socket=<data>/mariadb.sock`). Wait for `mariadb-admin ping`. Stop with `mariadb-admin shutdown`.
3. Create the database + a user; import `player-schema` → `static` → `psaxi.sql` by piping them into
   the **`mariadb` CLI** (some files use `DELIMITER`, which only the CLI understands). ~20 s.
   On a bundle update (bundle.json version changed), back up and run the same three again.
4. `UPDATE zone_settings SET zoneip = '<ip clients use>' WHERE zoneport <> 0;` (127.0.0.1 or LAN IP).
5. Write `lsb/modules/init.txt`: `init_modules` from psaxi-defaults.json + the `file` of each
   enabled module (`web_bridge` is required by the dashboard).
6. Start `xi_connect`, `xi_search`, `xi_world`, then `xi_map` (and `xi_profile`), cwd `lsb/`, with
   `XI_NETWORK_SQL_HOST/PORT/LOGIN/PASSWORD/DATABASE`, `XI_NETWORK_ZMQ_IP=127.0.0.1`, the
   psaxi-defaults `env`, player overrides, and the `PSAXI_<MODULE>_<CONST>` module tunables.
   The map is up when it logs `ready to work`.
7. Dashboard: cwd `web/`, `node/node server/index.js` with `PORT`, `PSAXI_DATA_DIR=<web>/data/`
   (absolute, trailing slash; the built-in default breaks on Windows paths), `PSAXI_XIMESH_DIR`,
   `PSAXI_CLIENT_DIR` (optional, game folder for 3D models), `MARIADB_USER/PASSWORD/DATABASE`,
   `XI_NETWORK_SQL_HOST/PORT`, `FFXI_PUBLIC_IP`, plus psaxi-defaults `web_env`.

## Building

### Linux (`build-linux.sh`, docker)

```sh
bundle/build-linux.sh --psaxi ~/ffxi        # -> dist/psaxi-offline-server-linux-x64.tar.gz
```

- Compiles LSB in `linux/Dockerfile` (Ubuntu 24.04 + GCC 15 from ubuntu-toolchain-r, libdwarf 2.1.0
  from source), `-static-libstdc++ -static-libgcc`, so the only system requirement is glibc 2.39.
  ccache/CPM/build tree live in the docker volume `psaxi-offline-lsb-cache` (or `$LSB_CACHE_DIR`).
- `common/build-common.sh` builds the platform-independent part (LSB runtime files, NM boost,
  modules + schemas, DB files, meshes from `MESHES_IMAGE`, web dashboard built in `node:<ver>`).
  `--common DIR` reuses one already built (CI artifact).
- `linux/assemble.sh` adds binaries + their shared-lib closure, stripped MariaDB, Node, bundle.json.

### Windows (`build-windows.ps1`)

Runs on windows-2025 in CI (MSVC via TheMrMilchmann/setup-msvc-dev, sccache, like LSB's own CI).
Needs the common part from Linux: `.\bundle\build-windows.ps1 -Common <dir with server\>`.

### CI (`.github/workflows/server.yml`)

Reusable (`workflow_call`) and manual. `common` (ubuntu) → `build-linux` + `build-windows`, artifacts
`server-linux-x64` and `server-windows-x64`. psaxi is private: the `PSAXI_DEPLOY_KEY` secret is a
read-only deploy key of PlaySquadArcade/psaxi; input `psaxi_ref` (default `main`).

### Smoke test

```sh
bundle/test/test-linux.sh dist/psaxi-offline-server-linux-x64.tar.gz [image]   # default debian:13-slim
```

Extracts the bundle into a bare container (also try `archlinux:latest` for SteamOS-like deps),
runs `test/run-bundle.sh` and prints `SMOKE-OK` when the map is ready, the dashboard answers and
the login ports are open.

## Updating pins

- LSB: change `LSB_REF` to the commit the live server image runs
  (`docker image inspect ghcr.io/landsandboat/server:latest` → `org.opencontainers.image.revision`).
  New migrations in `tools/migrations` that alter **player** tables are not applied by the bundle
  (the launcher has no Python); check `git diff <old>..<new> -- tools/migrations` when bumping.
- psaxi modules: if a tunable constant in `common/gen_modules.py` `TUNABLES` is renamed, the build
  fails with a clear message.
