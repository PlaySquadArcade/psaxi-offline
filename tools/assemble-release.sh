#!/usr/bin/env bash
# Assembles a PSAXI-Offline GitHub release from the CI artifacts.
# Usage: tools/assemble-release.sh <artifacts dir> <output dir>
#   <artifacts>/launcher-windows/  PSAXI-Offline_<v>_x64-setup.exe(.sig), PSAXI-Offline.exe
#   <artifacts>/launcher-linux/    PSAXI-Offline_<v>_amd64.AppImage(.sig)
#   <artifacts>/server-windows-x64/psaxi-offline-server-windows-x64.zip
#   <artifacts>/server-linux-x64/  psaxi-offline-server-linux-x64.tar.gz
# Env: TAURI_SIGNING_PRIVATE_KEY(+_PASSWORD), BUNDLE_VERSION, PSAXI_REF, REPO, NOTES (optional)
# Output: <out>/assets/* (upload these), <out>/notes.md, <out>/release.env (TAG, TITLE)
set -euo pipefail

art=$(realpath "$1")
out=$(realpath -m "$2")
root=$(cd "$(dirname "$0")/.." && pwd)
repo=${REPO:-PlaySquadArcade/psaxi-offline}
rm -rf "$out" && mkdir -p "$out/assets" "$out/work"
assets=$out/assets

lv=$(node -p "require('$root/launcher/src-tauri/tauri.conf.json').version")
bv=${BUNDLE_VERSION:?BUNDLE_VERSION is required}
tag="v$lv-server.$bv"
base="https://github.com/$repo/releases/download/$tag"
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)

sign() { # <file> -> <file>.sig (minisign, Tauri format)
    npx -y @tauri-apps/cli@2 signer sign "$1" >/dev/null
    test -s "$1.sig"
}

# ---- launcher ----
setup=$(ls "$art"/launcher-windows/*_x64-setup.exe)
appimage=$(ls "$art"/launcher-linux/*.AppImage)
cp "$setup" "$setup.sig" "$appimage" "$appimage.sig" "$assets/"
ASSETS="$assets" node - "$lv" "$base" "$(basename "$setup")" "$(basename "$appimage")" "$now" "${NOTES:-}" > "$assets/latest.json" <<'JS'
const fs = require("fs");
const [v, base, setup, appimage, now, notes] = process.argv.slice(2);
const dir = process.env.ASSETS;
const sig = (f) => fs.readFileSync(`${dir}/${f}.sig`, "utf8").trim();
process.stdout.write(JSON.stringify({
  version: v,
  notes: notes || `PSAXI-Offline ${v}`,
  pub_date: now,
  platforms: {
    "windows-x86_64": { signature: sig(setup), url: `${base}/${setup}` },
    "linux-x86_64": { signature: sig(appimage), url: `${base}/${appimage}` },
  },
}, null, 2));
JS
test -s "$assets/latest.json"

# ---- server bundles + their signed feeds ----
for plat in windows-x64 linux-x64; do
    f=$(ls "$art/server-$plat"/psaxi-offline-server-$plat.* | head -1)
    name=$(basename "$f")
    cp "$f" "$assets/"
    size=$(stat -c %s "$f")
    sha=$(sha256sum "$f" | cut -d' ' -f1)
    feed="$assets/psaxi-offline-server-$plat.json"
    node -e 'process.stdout.write(JSON.stringify({version: process.argv[1], file: process.argv[2], size: Number(process.argv[3]), sha256: process.argv[4], notes: process.argv[5]}, null, 2))' \
        "$bv" "$name" "$size" "$sha" "Server $bv (PSA XI ${PSAXI_REF:0:8})" > "$feed"
    sign "$feed"
done

# ---- portable downloads (launcher + server, nothing to install) ----
readme() {
    cat <<TXT
PSAXI-Offline $lv (server $bv) - portable

Everything stays in this folder: settings, the game database and logs go to data/.
Keep the folder somewhere you can write to (not Program Files).

1. Start $1
2. Settings: link your FFXI client folder (PSA XI's or any Ashita v4 client),
   or download the client into an empty folder.
3. Play. The PSA XI server starts on this PC and stops a minute after the game closes.

Host LAN game / Join LAN game: pick it on the Play tab. More: https://github.com/$repo
TXT
}

w=$out/work/windows/PSAXI-Offline
mkdir -p "$w"
cp "$art/launcher-windows/PSAXI-Offline.exe" "$w/"
echo "This launcher keeps its data in this folder (portable mode)." > "$w/portable.txt"
readme PSAXI-Offline.exe | sed 's/$/\r/' > "$w/README.txt"
(cd "$w" && unzip -q "$assets/psaxi-offline-server-windows-x64.zip")
test -f "$w/server/bundle.json"
(cd "$out/work/windows" && zip -qr -9 "$assets/PSAXI-Offline-Portable-windows-x64.zip" PSAXI-Offline)

l=$out/work/linux/PSAXI-Offline
mkdir -p "$l"
cp "$appimage" "$l/PSAXI-Offline.AppImage"
chmod +x "$l/PSAXI-Offline.AppImage"
echo "This launcher keeps its data in this folder (portable mode)." > "$l/portable.txt"
readme PSAXI-Offline.AppImage > "$l/README.txt"
tar -xzf "$assets/psaxi-offline-server-linux-x64.tar.gz" -C "$l"
test -f "$l/server/bundle.json"
tar -C "$out/work/linux" -czf "$assets/PSAXI-Offline-Portable-linux-x64.tar.gz" PSAXI-Offline

rm -rf "$out/work"

cat > "$out/notes.md" <<MD
${NOTES:-Automatic build of \`main\`.}

**Launcher** $lv · **Server** $bv (PSA XI \`${PSAXI_REF:0:12}\`)

| Download | What |
|---|---|
| \`PSAXI-Offline-Portable-windows-x64.zip\` | **Windows, everything in one folder** (launcher + server). Unzip and run \`PSAXI-Offline.exe\`. |
| \`PSAXI-Offline-Portable-linux-x64.tar.gz\` | **Linux / Steam Deck, everything in one folder.** Extract and run \`PSAXI-Offline.AppImage\`. |
| \`$(basename "$setup")\` | Windows installer (small; downloads the server on first Play). |
| \`$(basename "$appimage")\` | Linux AppImage (small; downloads the server on first Play). |
| \`psaxi-offline-server-*\` | Server bundles, used by the launcher's download and update check. |

You need an FFXI client: link one you already have (PSA XI's or another Ashita v4 client), or let the launcher download PSA XI's.
MD

printf 'TAG=%q\nTITLE=%q\n' "$tag" "PSAXI-Offline $lv (server $bv)" > "$out/release.env"
ls -l "$assets"
