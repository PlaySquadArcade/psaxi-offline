#!/bin/sh
# Builds dist/psaxi-offline-server-linux-x64.tar.gz with docker (runs on any x86-64 Linux host
# or the ubuntu GitHub runner).
#
# usage: bundle/build-linux.sh [--psaxi DIR] [--lsb DIR] [--common DIR] [--work DIR]
#   --psaxi   PlaySquadArcade/psaxi checkout (default: ../psaxi next to this repo, or $PSAXI_DIR)
#   --lsb     LandSandBoat checkout; cloned at LSB_REF into the work dir when omitted
#   --common  an already built common part (folder containing server/), e.g. a CI artifact
#   --work    scratch folder (default: bundle/.work)
# env: BUNDLE_VERSION (default: UTC date, e.g. 2026.11.29.1804)
#      LSB_CACHE_DIR  host folder for ccache/CPM/build tree (default: docker volume psaxi-offline-lsb-cache)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
. "$here/versions.env"
PSAXI=${PSAXI_DIR:-$here/../../psaxi}; LSB=""; COMMON=""; WORK=$here/.work
while [ $# -gt 0 ]; do
    case $1 in
        --psaxi) PSAXI=$2; shift 2 ;; --lsb) LSB=$2; shift 2 ;;
        --common) COMMON=$2; shift 2 ;; --work) WORK=$2; shift 2 ;;
        *) echo "unknown option $1"; exit 2 ;;
    esac
done
export BUNDLE_VERSION=${BUNDLE_VERSION:-$(date -u +%Y.%-m.%-d.%H%M)}
mkdir -p "$WORK" "$here/../dist"; WORK=$(cd "$WORK" && pwd); DIST=$(cd "$here/../dist" && pwd)

if [ -z "$LSB" ]; then
    LSB=$WORK/lsb
    if [ ! -d "$LSB/.git" ]; then git clone --filter=blob:none "$LSB_REPO" "$LSB"; fi
    git -C "$LSB" fetch -q origin "$LSB_REF" 2>/dev/null || true
    git -C "$LSB" checkout -q --force "$LSB_REF"
fi
LSB=$(cd "$LSB" && pwd)

echo "== build image"
docker build -q -t psaxi-offline-lsb-build --build-arg GCC_VERSION="$GCC_VERSION" "$here/linux" >/dev/null
# Compiler cache: a docker volume locally, or a host folder ($LSB_CACHE_DIR) that CI caches.
if [ -n "${LSB_CACHE_DIR:-}" ]; then
    mkdir -p "$LSB_CACHE_DIR"; CACHE_MOUNT=$(cd "$LSB_CACHE_DIR" && pwd)
else
    CACHE_MOUNT=psaxi-offline-lsb-cache
    docker volume create "$CACHE_MOUNT" >/dev/null
    docker run --rm -v "$CACHE_MOUNT:/cache" alpine chown "$(id -u):$(id -g)" /cache
fi

echo "== compile LSB $LSB_REF"
docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -v "$LSB:/src" -v "$CACHE_MOUNT:/cache" \
    -v "$here/linux/compile.sh:/compile.sh:ro" psaxi-offline-lsb-build sh /compile.sh

if [ -z "$COMMON" ]; then
    docker build -q -t psaxi-offline-luajit -f "$here/common/Dockerfile.luajit" "$here/common" >/dev/null
    COMMON=$WORK/common
    "$here/common/build-common.sh" "$LSB" "$PSAXI" "$COMMON"
fi
COMMON=$(cd "$COMMON" && pwd)

echo "== downloads"
mkdir -p "$WORK/dl"
m=mariadb-$MARIADB_VERSION-linux-systemd-x86_64.tar.gz
n=node-v$NODE_VERSION-linux-x64.tar.xz
[ -f "$WORK/dl/$m" ] || curl -fL --retry 3 -o "$WORK/dl/$m" "https://archive.mariadb.org/mariadb-$MARIADB_VERSION/bintar-linux-systemd-x86_64/$m"
[ -f "$WORK/dl/$n" ] || curl -fL --retry 3 -o "$WORK/dl/$n" "https://nodejs.org/dist/v$NODE_VERSION/$n"

echo "== assemble"
rm -rf "$WORK/out"; mkdir -p "$WORK/out"
docker run --rm -u "$(id -u):$(id -g)" -v "$LSB:/lsb:ro" -v "$COMMON:/common:ro" -v "$WORK/dl:/dl:ro" \
    -v "$WORK/out:/out" -v "$here/linux/assemble.sh:/assemble.sh:ro" \
    -e BUNDLE_VERSION -e MARIADB_VERSION="$MARIADB_VERSION" -e NODE_VERSION="$NODE_VERSION" -e LSB_REF="$LSB_REF" \
    psaxi-offline-lsb-build bash /assemble.sh

out=$DIST/psaxi-offline-server-linux-x64.tar.gz
tar -C "$WORK/out" -czf "$out" server
echo "== $out ($(du -h "$out" | cut -f1))"
