#!/bin/sh
# Smoke test of an extracted Linux bundle, doing what the launcher does at runtime:
# init MariaDB, import the DB, start LSB + dashboard, wait for the map's "ready to work".
# Runs on a bare distro (no LSB/MariaDB packages): see test-linux.sh.
#
# usage: run-bundle.sh <server_dir> <data_dir>
set -eu
S=$(cd "$1" && pwd); DATA=$2
mkdir -p "$DATA"; DATA=$(cd "$DATA" && pwd)
M=$S/mariadb; DB=$DATA/db; PORT=33306; PASS=xitestpass
export LC_ALL=C

echo "== mariadb init"
if [ ! -d "$DB/mysql" ]; then
    "$M/scripts/mariadb-install-db" --no-defaults --basedir="$M" --datadir="$DB" \
        --auth-root-authentication-method=normal --skip-test-db --skip-name-resolve > "$DATA/install-db.log" 2>&1 \
        || { cat "$DATA/install-db.log"; exit 1; }
fi
"$M/bin/mariadbd" --no-defaults --basedir="$M" --datadir="$DB" --port=$PORT --bind-address=127.0.0.1 \
    --socket="$DATA/mariadb.sock" --skip-name-resolve --character-set-server=utf8mb4 \
    --collation-server=utf8mb4_general_ci --lc-messages-dir="$M/share" --log-error="$DATA/mariadb.err" &
for i in $(seq 60); do "$M/bin/mariadb-admin" --no-defaults -h127.0.0.1 -P$PORT -uroot ping >/dev/null 2>&1 && break; sleep 1; done
sql() { "$M/bin/mariadb" --no-defaults -h127.0.0.1 -P$PORT "$@"; }
sql -uroot -e "CREATE DATABASE IF NOT EXISTS xidb; CREATE USER IF NOT EXISTS 'xi'@'127.0.0.1' IDENTIFIED BY '$PASS';
  GRANT ALL ON xidb.* TO 'xi'@'127.0.0.1'; FLUSH PRIVILEGES;"

echo "== import"
t0=$(date +%s)
gzip -dc "$S/db/player-schema.sql.gz" | sql -uxi -p$PASS xidb
gzip -dc "$S/db/static.sql.gz" | sql -uxi -p$PASS xidb
sql -uxi -p$PASS xidb < "$S/db/psaxi.sql"
sql -uxi -p$PASS xidb -e "UPDATE zone_settings SET zoneip = '127.0.0.1' WHERE zoneport <> 0;"
echo "imported in $(( $(date +%s) - t0 ))s"

echo "== modules/init.txt"
L=$S/lsb
{ "$S/node/node" -e 'for (const l of require(process.argv[1]).init_modules) console.log(l)' "$S/schema/psaxi-defaults.json"
  sed -n 's/.*"file": "\([^"]*\)".*/\1/p' "$S/schema/modules.json"; } > "$L/modules/init.txt"
cat "$L/modules/init.txt" | tr '\n' ' '; echo

export XI_NETWORK_SQL_HOST=127.0.0.1 XI_NETWORK_SQL_PORT=$PORT XI_NETWORK_SQL_LOGIN=xi \
       XI_NETWORK_SQL_PASSWORD=$PASS XI_NETWORK_SQL_DATABASE=xidb XI_NETWORK_ZMQ_IP=127.0.0.1
# PSA XI overrides (psaxi-defaults.json "env")
eval "$(sed -n '/"env"/,/}/s/^ *"\(XI_[A-Z0-9_]*\)": "\(.*\)",\{0,1\}$/export \1="\2"/p' "$S/schema/psaxi-defaults.json")"
env | grep -c '^XI_' | sed 's/^/XI_ vars: /'

echo "== LSB"
cd "$L"
pids=""
for b in xi_connect xi_search xi_world; do ./$b > "$DATA/$b.out" 2>&1 & pids="$pids $b:$!"; done
sleep 2
./xi_map > "$DATA/xi_map.out" 2>&1 &
MAP=$!
[ -x ./xi_profile ] && { ./xi_profile > "$DATA/xi_profile.out" 2>&1 & }

echo "== web"
cd "$S/web"
PORT=8088 PSAXI_DATA_DIR="$S/web/data/" PSAXI_XIMESH_DIR="$L/ximeshes" MARIADB_USER=xi MARIADB_PASSWORD=$PASS \
  MARIADB_DATABASE=xidb FFXI_PUBLIC_IP=127.0.0.1 "$S/node/node" server/index.js > "$DATA/web.out" 2>&1 &

for i in $(seq 240); do
    if grep -q "ready to work" "$DATA/xi_map.out" 2>/dev/null; then break; fi
    if ! kill -0 $MAP 2>/dev/null; then echo "xi_map exited:"; tail -30 "$DATA/xi_map.out"; exit 1; fi
    sleep 1
done
grep "ready to work" "$DATA/xi_map.out" || { echo "map not ready"; tail -40 "$DATA/xi_map.out"; exit 1; }
echo "map ready after ${i}s"
for e in $pids; do b=${e%%:*}; kill -0 ${e#*:} 2>/dev/null && echo "$b running" || { echo "$b DIED"; tail -20 "$DATA/$b.out"; }; done
grep -iE "error|critical" "$DATA"/xi_*.out | grep -viE "navmesh|0 errors" | head -20 || true
echo "env applied: $(grep -c "Applying ENV VAR" "$DATA/xi_map.out")"; grep -iE "psaxi" "$DATA/xi_map.out" | grep -iE "error|fail" | head -5
echo "modules loaded: $(grep -ciE "Loading module|module.*psaxi" "$DATA/xi_map.out")"
sleep 3
if command -v curl >/dev/null; then curl -fsS http://127.0.0.1:8088/api/health && echo " web ok"; else
  "$S/node/node" -e "fetch('http://127.0.0.1:8088/api/health').then(r=>r.text()).then(t=>console.log(t,'web ok'))"; fi
# Port check (what players connect to)
"$S/node/node" -e "
const net=require('net');for(const p of [54001,54230,54231,54002]){const s=net.connect(p,'127.0.0.1',()=>{console.log('tcp',p,'open');s.end()});s.on('error',e=>console.log('tcp',p,e.code))}"
sleep 1
echo SMOKE-OK
