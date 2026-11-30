#!/bin/sh
# Type-checks (and with "test", tests) the launcher in the Linux build image.
# Usage: tools/check.sh [check|test|clippy|fmt|windows]
cd "$(dirname "$0")/.." || exit 1
docker run --rm -v "$PWD:/src" -v psaxi-offline-cache:/cache -v psaxi-cargo-registry:/root/.cargo/registry --entrypoint sh psaxi-offline-linux-build -c "
mkdir -p /build/app && cp -a /src/. /build/app/ && cd /build/app/src-tauri && case '${1:-check}' in
  test) cargo test 2>&1 | tail -40 ;;
  fmt) cargo fmt && cp -a src/. /src/src-tauri/src/ ;;
  *) cargo check 2>&1 | grep -E '^(error|warning)|-->' -A6 | head -150; cargo check 2>&1 | tail -2 ;;
esac"
