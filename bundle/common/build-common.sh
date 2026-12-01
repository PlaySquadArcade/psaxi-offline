#!/bin/sh
# Builds the platform-independent part of the server bundle into $OUT/server:
#   lsb/{scripts,data,settings/default,modules,res,navmeshes,ximeshes,log}, db/, web/, schema/
# Needs docker (web build with node, luajit for the settings schema, the meshes image)
# and python3 with PyYAML.
#
# usage: build-common.sh <lsb_dir> <psaxi_dir> <out_dir>
#   lsb_dir    LandSandBoat checkout at $LSB_REF
#   psaxi_dir  PlaySquadArcade/psaxi checkout (modules/, web/, docker-compose.yml)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
. "$here/../versions.env"
LSB=$(cd "$1" && pwd); PSAXI=$(cd "$2" && pwd); OUT=$3
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
S="$OUT/server"
rm -rf "$S"; mkdir -p "$S/lsb/settings" "$S/lsb/log" "$S/schema" "$S/db"

echo "== LSB enum codegen"
# CMake normally generates scripts/enum/*.codegen.lua (xi.zone, xi.job, xi.effect, ...) in the
# source tree; this part is built without CMake, so run the generator directly.
docker run --rm -v "$LSB:/lsb" -w /lsb -u "$(id -u):$(id -g)" -e HOME=/tmp -e PIP_DISABLE_PIP_VERSION_CHECK=1 \
    python:3.12-slim sh -c 'pip install -q --user jinja2 "jsonschema>=4.18" ruamel.yaml && python -m tools.codegen /tmp/codegen-build'
n=$(ls "$LSB"/scripts/enum/*.codegen.lua 2>/dev/null | wc -l)
[ "$n" -gt 0 ] && [ -f "$LSB/scripts/enum/zone.codegen.lua" ] || { echo "enum codegen produced no Lua files" >&2; exit 1; }
echo "$n generated enum files"

echo "== LSB runtime files"
cp -r "$LSB/scripts" "$LSB/data" "$LSB/modules" "$LSB/res" "$S/lsb/"
cp -r "$LSB/settings/default" "$S/lsb/settings/default"
cp "$LSB/LICENSE" "$S/lsb/LICENSE"
# PSA XI: NM drop/slot boost baked into the zone YAML (the live map runs it at every start).
python3 "$PSAXI/modules/map-patches/nm_boost.py" "$S/lsb/data"

echo "== PSA XI modules + schemas"
python3 "$here/gen_modules.py" "$PSAXI/modules/psaxi" "$S/lsb/modules/psaxi" "$S/schema/modules.json"
python3 "$here/psaxi_defaults.py" "$PSAXI" "$S/schema/psaxi-defaults.json"
docker run --rm -v "$LSB:/lsb:ro" -v "$here:/c:ro" -v "$S/schema:/o" -u "$(id -u):$(id -g)" \
    psaxi-offline-luajit python3 /c/gen_settings.py /lsb /o/settings.json

echo "== database"
recast=$(python3 -c "import json,sys; print(json.load(open(sys.argv[1]))['sp_ability_recast'])" "$S/schema/psaxi-defaults.json")
python3 "$here/make_db.py" "$LSB" "$S/db" "$LSB_REF" "$recast"

echo "== meshes ($MESHES_IMAGE)"
cid=$(docker create "$MESHES_IMAGE")
docker cp "$cid:/navmeshes" "$S/lsb/navmeshes"
docker cp "$cid:/ximeshes" "$S/lsb/ximeshes"
docker rm "$cid" >/dev/null

echo "== web dashboard"
# Same steps as psaxi web/Dockerfile; the result is pure JS and runs on any platform.
rm -rf "$OUT/web-src"; mkdir -p "$OUT/web-src"
(cd "$PSAXI/web" && tar --exclude node_modules --exclude dist --exclude data -cf - .) | tar -xf - -C "$OUT/web-src"
docker run --rm -v "$OUT/web-src:/app" -w /app -u "$(id -u):$(id -g)" -e HOME=/tmp -e npm_config_cache=/tmp/npm \
    "node:$NODE_VERSION-bookworm-slim" sh -ec '
      npm ci --no-audit --no-fund
      npx vite build
      node tools/fetch-resources.mjs /tmp/res
      mkdir -p data && node tools/build-item-data.mjs /tmp/res data
      rm -rf node_modules && npm ci --omit=dev --no-audit --no-fund'
mkdir -p "$S/web"
cp -r "$OUT/web-src/dist" "$OUT/web-src/data" "$OUT/web-src/server" "$OUT/web-src/node_modules" \
      "$OUT/web-src/package.json" "$OUT/web-src/package-lock.json" "$S/web/"
[ -f "$OUT/web-src/THIRD_PARTY_NOTICES.md" ] && cp "$OUT/web-src/THIRD_PARTY_NOTICES.md" "$S/web/"
cp "$LSB/data/enums/mod.yaml" "$S/web/data/mod.yaml"
rm -rf "$OUT/web-src"

psaxi_ref=$(git -C "$PSAXI" rev-parse HEAD 2>/dev/null || echo unknown)
echo "$psaxi_ref" > "$S/psaxi_ref.txt"
echo "== common part done: $(du -sh "$S" | cut -f1)"
