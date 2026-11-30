#!/bin/sh
# Runs inside the linux-build container. /src is the repo (read-only),
# /out receives the AppImage and its updater signature.
# "check" as the first argument only type-checks the Rust code.
set -eu

mkdir -p /build/app
rsync -a --delete --exclude node_modules --exclude .git --exclude 'src-tauri/target' /src/ /build/app/
cd /build/app

if [ "${1:-}" = "check" ]; then
    cd src-tauri
    cargo check --locked
    cargo test --locked
    exit 0
fi

npm ci --no-audit --no-fund
npx tauri build --bundles appimage

bundle="$CARGO_TARGET_DIR/release/bundle/appimage"
mkdir -p /out
rm -f /out/*.AppImage /out/*.AppImage.sig
cp "$bundle"/*.AppImage /out/
cp "$bundle"/*.AppImage.sig /out/ 2>/dev/null || echo "No updater signature (TAURI_SIGNING_PRIVATE_KEY not set)."
ls -l /out
