# Builds the LandSandBoat binaries for the PSAXI-Offline Linux bundle.
# Ubuntu 24.04 keeps the glibc requirement at 2.39 (runs on SteamOS 3.6+, Fedora 40+, Debian 13, Ubuntu 24.04+).
# GCC 15 (LSB needs C++23 features upstream builds with) comes from the ubuntu-toolchain-r PPA;
# libstdc++/libgcc are linked statically so the target system's older libstdc++ doesn't matter.
FROM ubuntu:24.04
ARG GCC_VERSION=15
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends software-properties-common gpg-agent \
 && add-apt-repository -y ppa:ubuntu-toolchain-r/test \
 && apt-get update && apt-get install -y --no-install-recommends \
    g++-${GCC_VERSION} cmake ninja-build ccache git ca-certificates pkg-config patchelf file \
    binutils-dev libluajit-5.1-dev libmariadb-dev-compat libssl-dev libzmq3-dev \
    zlib1g-dev libzstd-dev xz-utils python3 python3-jinja2 python3-jsonschema python3-ruamel.yaml \
 && rm -rf /var/lib/apt/lists/*
# Ubuntu 24.04's libdwarf (20210528) predates the API cpptrace needs and ships no .pc file:
# build a current libdwarf (static, PIC) with the pkg-config file cpptrace looks for.
ARG LIBDWARF_VERSION=2.1.0
RUN git clone --depth 1 --branch v${LIBDWARF_VERSION} https://github.com/davea42/libdwarf-code /tmp/libdwarf \
 && cmake -G Ninja -S /tmp/libdwarf -B /tmp/libdwarf/build -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_C_COMPILER=gcc-${GCC_VERSION} -DCMAKE_CXX_COMPILER=g++-${GCC_VERSION} -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
      -DBUILD_SHARED=OFF -DBUILD_NON_SHARED=ON -DBUILD_DWARFDUMP=OFF -DBUILD_DWARFEXAMPLE=OFF \
 && cmake --build /tmp/libdwarf/build && cmake --install /tmp/libdwarf/build && rm -rf /tmp/libdwarf \
 && sed -i "s/^Libs: .*/Libs: -L\${libdir} -ldwarf -lzstd -lz/" /usr/local/lib/pkgconfig/libdwarf.pc
ENV CC=/usr/bin/gcc-${GCC_VERSION} CXX=/usr/bin/g++-${GCC_VERSION} CCACHE_DIR=/cache/ccache \
    CCACHE_MAXSIZE=3G CCACHE_COMPILERCHECK=content CCACHE_SLOPPINESS=pch_defines,time_macros
