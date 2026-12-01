#!/usr/bin/env bash
# Snapshots the live PSA XI database into a PSAXI-Offline patch: a .zip you drag
# onto the launcher's Server tab, or drop into <data>/server-data/patches/.
#
#   tools/snapshot-live.sh [out-dir] [extra-files-dir]
#
# - Reads the live database with a consistent dump (--single-transaction):
#   players stay online and nothing is locked or restarted.
# - Scrubs it in a throwaway MariaDB 11.4 container (the version PSAXI-Offline
#   bundles, so the import is tested before it ships):
#     every account password becomes "password" (bcrypt), emails are cleared,
#     sessions / trust tokens / TOTP secrets / IP records / audit logs are wiped.
# - extra-files-dir (optional) holds files laid over the server folder, e.g.
#   lsb/settings/xyz.lua or lsb/modules/...; kept across server updates.
#
# The output contains every character and account on the server: share it only
# with people who should have them. Never commit it (snapshots/ is gitignored).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$here/snapshots}
extra=${2:-}
live=${LIVE_DB_CONTAINER:-ffxi-database-1}
db=${LIVE_DB_NAME:-xidb}
image=mariadb:11.4
password=${SNAPSHOT_PASSWORD:-password}
mkdir -p "$out"
stamp=$(date -u +%Y%m%d-%H%M%S)
work=$(mktemp -d)
scratch=psaxi-snapshot-$$
trap 'docker rm -f "$scratch" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

echo "== dumping $db from $live (online, no locks)"
docker exec "$live" sh -c 'exec mariadb-dump -uroot -p"$MARIADB_ROOT_PASSWORD" --single-transaction --quick \
  --skip-lock-tables --no-tablespaces --routines --triggers --hex-blob --default-character-set=utf8mb4 '"$db" \
  > "$work/live.sql"
lsb_ref=$(docker inspect ghcr.io/landsandboat/server:latest --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' 2>/dev/null || true)

echo "== scrubbing in a throwaway $image"
docker run -d --name "$scratch" --tmpfs /var/lib/mysql -e MARIADB_ROOT_PASSWORD=scratch -e MARIADB_DATABASE=xidb \
  "$image" --character-set-server=utf8mb4 --collation-server=utf8mb4_general_ci --max-allowed-packet=256M >/dev/null
for _ in $(seq 60); do
  docker exec "$scratch" mariadb -uroot -pscratch -e 'SELECT 1' xidb >/dev/null 2>&1 && break
  sleep 1
done
docker exec -i "$scratch" mariadb -uroot -pscratch xidb < "$work/live.sql"
hash=$(python3 -c 'import bcrypt,sys; print(bcrypt.hashpw(sys.argv[1].encode(), bcrypt.gensalt(10)).decode())' "$password")
docker exec -i "$scratch" mariadb -uroot -pscratch xidb <<SQL
UPDATE accounts SET password = '$hash', current_email = '', registration_email = '';
UPDATE accounts_profile SET session_hash = UNHEX('00000000000000000000000000000000'), client_addr = '';
DELETE FROM accounts_sessions;
DELETE FROM accounts_totp;
DELETE FROM accounts_trust_tokens;
DELETE FROM account_ip_record;
DELETE FROM ip_exceptions;
DELETE FROM psaxi_sessions;
DELETE FROM psaxi_audit;
DELETE FROM audit_chat;
DELETE FROM audit_gm;
DELETE FROM audit_trade;
DELETE FROM audit_vendor;
DELETE FROM audit_bazaar;
DELETE FROM audit_dbox;
SQL
# Fail loudly if a password or secret survived.
left=$(docker exec "$scratch" mariadb -uroot -pscratch -N xidb -e "
  SELECT (SELECT COUNT(*) FROM accounts WHERE password <> '$hash' OR current_email <> '' OR registration_email <> '')
       + (SELECT COUNT(*) FROM accounts_totp) + (SELECT COUNT(*) FROM accounts_trust_tokens)
       + (SELECT COUNT(*) FROM psaxi_sessions) + (SELECT COUNT(*) FROM account_ip_record)")
[ "$left" = 0 ] || { echo "scrub check failed ($left rows left)" >&2; exit 1; }
summary=$(docker exec "$scratch" mariadb -uroot -pscratch -N xidb -e \
  "SELECT CONCAT((SELECT COUNT(*) FROM accounts), ' accounts, ', (SELECT COUNT(*) FROM chars WHERE accid <> 0), ' characters')")
mkdir -p "$work/zip/db"
docker exec "$scratch" mariadb-dump -uroot -pscratch --single-transaction --quick --skip-lock-tables \
  --no-tablespaces --routines --triggers --hex-blob --default-character-set=utf8mb4 xidb | gzip -9 > "$work/zip/db/xidb.sql.gz"

if [ -n "$extra" ]; then
  echo "== adding files from $extra"
  mkdir -p "$work/zip/files"
  cp -a "$extra"/. "$work/zip/files/"
fi

name="psaxi-live-$stamp"
python3 - "$work/zip" "$name" "$lsb_ref" "$summary" <<'PY'
import json, sys, datetime
root, name, lsb_ref, summary = sys.argv[1:]
json.dump({
    "format": "psaxi-offline-patch",
    "version": 1,
    "name": name,
    "description": f"Snapshot of the live PSA XI server ({summary}). All passwords are 'password'.",
    "created": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
    "lsb_ref": lsb_ref,
    "database": "db/xidb.sql.gz",
    "replace_database": True,
}, open(f"{root}/psaxi-patch.json", "w"), indent=2)
PY
zipfile="$out/$name.zip"
(cd "$work/zip" && python3 -m zipfile -c "$zipfile" psaxi-patch.json db $( [ -d files ] && echo files ))
chmod 600 "$zipfile"
echo "== $zipfile ($(du -h "$zipfile" | cut -f1)): $summary, all passwords = '$password'"
