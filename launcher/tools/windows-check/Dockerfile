# Type-checks the Windows code paths from Linux (x86_64-pc-windows-gnu target).
# Only `cargo check`: real Windows builds run on the windows CI runner (MSVC).
FROM psaxi-offline-linux-build
RUN apt-get update && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-pc-windows-gnu
