#!/bin/sh
# usage: test-linux.sh <bundle.tar.gz> [image]  -- runs run-bundle.sh in a bare container
set -eu
here=$(cd "$(dirname "$0")" && pwd)
tarball=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); image=${2:-debian:13-slim}
docker run --rm -v "$tarball:/bundle.tar.gz:ro" -v "$here/run-bundle.sh:/run-bundle.sh:ro" "$image" sh -c '
  mkdir -p /opt/psaxi && tar -xzf /bundle.tar.gz -C /opt/psaxi
  # a non-root user, like a player (mariadbd refuses to run as root without --user)
  if command -v useradd >/dev/null; then useradd -m player; else adduser -D player; fi
  chown -R player /opt/psaxi
  su player -s /bin/sh -c "sh /run-bundle.sh /opt/psaxi/server /home/player/data"'
