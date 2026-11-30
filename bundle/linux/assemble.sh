#!/bin/bash
# Runs inside psaxi-offline-lsb-build. Turns the compiled LSB binaries + the common part
# into a portable Linux bundle:
#   /lsb     LSB checkout with xi_* built in its root
#   /common  output of common/build-common.sh (contains server/)
#   /dl      mariadb bintar + node tarball
#   /out     receives server/ (the assembled bundle)
set -euo pipefail
: "${MARIADB_VERSION:?}" "${NODE_VERSION:?}" "${BUNDLE_VERSION:?}" "${LSB_REF:?}"
S=/out/server
rm -rf "$S"; cp -a /common/server "$S"

# glibc and the loader come from the target system; everything else a binary needs is
# bundled next to it. libstdc++/libgcc are linked statically into the LSB binaries.
SYSTEM_LIBS='^(linux-vdso|ld-linux-x86-64|libc|libm|libdl|libpthread|librt|libutil|libresolv|libanl)\.so'
bundle_deps() { # <libdir> <binary...>: copies the dependency closure into libdir
    local dir=$1; shift
    mkdir -p "$dir"
    ldd "$@" 2>/dev/null | awk '/=>/ {print $1, $3}' | sort -u | while read -r name path; do
        [[ $name =~ $SYSTEM_LIBS ]] && continue
        [ -f "$dir/$name" ] && continue
        cp -L "$path" "$dir/$name"
        chmod 755 "$dir/$name"
    done
    for so in "$dir"/*.so*; do patchelf --set-rpath '$ORIGIN' "$so"; done
}

echo "== LSB binaries"
for b in xi_connect xi_search xi_world xi_map xi_profile; do
    [ -f "/lsb/$b" ] || { [ "$b" = xi_profile ] && continue; echo "missing /lsb/$b"; exit 1; }
    cp "/lsb/$b" "$S/lsb/$b"; strip --strip-unneeded "$S/lsb/$b"
done
bundle_deps "$S/lsb/lib" "$S"/lsb/xi_*
for b in "$S"/lsb/xi_*; do patchelf --set-rpath '$ORIGIN/lib' "$b"; done

echo "== MariaDB $MARIADB_VERSION"
M=$S/mariadb; mkdir -p "$M/bin" "$M/scripts" "$M/share" "$M/lib/plugin"
tmp=$(mktemp -d); tar -xzf "/dl/mariadb-$MARIADB_VERSION-linux-systemd-x86_64.tar.gz" -C "$tmp"
src=$(echo "$tmp"/mariadb-*)
for b in mariadbd mariadb mariadb-admin mariadb-dump my_print_defaults resolveip; do
    cp "$src/bin/$b" "$M/bin/"; strip --strip-unneeded "$M/bin/$b"
done
cp "$src/scripts/mariadb-install-db" "$M/scripts/"
cp -r "$src/share/charsets" "$src/share/english" "$M/share/"
cp "$src"/share/{mariadb_test_db,fill_help_tables,maria_add_gis_sp_bootstrap,mariadb_performance_tables,mariadb_sys_schema,mariadb_system_tables,mariadb_system_tables_data}.sql "$M/share/"
cp "$src/COPYING" "$M/COPYING" 2>/dev/null || true
# libcrypt.so.1 isn't installed by default on Arch/SteamOS (libxcrypt ships .so.2), so it is
# bundled; libsystemd/libcap are on every systemd distro and stay system libs.
mkdir -p "$M/lib"
cp -L /lib/x86_64-linux-gnu/libcrypt.so.1 "$M/lib/"
for b in "$M"/bin/*; do patchelf --set-rpath '$ORIGIN/../lib' "$b"; done
rm -rf "$tmp"

echo "== Node $NODE_VERSION"
mkdir -p "$S/node"
tar -xJf "/dl/node-v$NODE_VERSION-linux-x64.tar.xz" -C "$S/node" --strip-components=2 "node-v$NODE_VERSION-linux-x64/bin/node"
tar -xJf "/dl/node-v$NODE_VERSION-linux-x64.tar.xz" -O "node-v$NODE_VERSION-linux-x64/LICENSE" > "$S/node/LICENSE"

psaxi_ref=$(cat "$S/psaxi_ref.txt"); rm -f "$S/psaxi_ref.txt"
cat > "$S/bundle.json" <<JSON
{
  "version": "$BUNDLE_VERSION",
  "platform": "linux-x64",
  "lsb_ref": "$LSB_REF",
  "psaxi_ref": "$psaxi_ref",
  "mariadb_version": "$MARIADB_VERSION",
  "node_version": "$NODE_VERSION",
  "built_at": "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
}
JSON
echo "== glibc needed: $(objdump -T "$S"/lsb/xi_* "$S"/lsb/lib/*.so* "$M"/bin/* "$S/node/node" 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)"
du -sh "$S"/* | sort -h
