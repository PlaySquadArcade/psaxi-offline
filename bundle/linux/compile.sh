#!/bin/sh
# Runs inside psaxi-offline-lsb-build. /src = LSB checkout (read-write: LSB builds
# its executables into the source root), /cache = ccache + CPM + build tree.
set -eu
cd /src
export CPM_SOURCE_CACHE=/cache/cpm
cmake -G Ninja -S /src -B /cache/build --fresh \
    -DCMAKE_BUILD_TYPE=Release \
    -DCACHE_OPTION=ccache \
    -DCMAKE_EXE_LINKER_FLAGS="-static-libstdc++ -static-libgcc" \
    -DCMAKE_SHARED_LINKER_FLAGS="-static-libstdc++ -static-libgcc" \
    -DTRACY_ENABLE=OFF -DPCH_ENABLE=ON -DWARNINGS_AS_ERRORS=FALSE
cmake --build /cache/build -j"$(nproc)"
ccache -s | head -5 || true
ls -l /src/xi_*
