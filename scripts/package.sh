#!/usr/bin/env bash
# Builds the release packages for Linux and Windows (REQ-PLAT-005).
#
# This runs on a Linux computer with podman, cargo-xwin, cargo-about, llvm and
# zip. The results are in target/package. Releases are made with this script and
# not by continuous integration (REQ-MAINT-006).
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/package
sysroot=$(rustc --print sysroot)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
source_date=$(git log -1 --format=%ct)
linux=rustapple-ii-$version-linux-x86_64
windows=rustapple-ii-$version-windows-x86_64

rm -rf "$out"
mkdir -p "$out" target/linux target/windows

# Builds the Linux program with this computer's compiler on an older system. The
# paths inside the container say nothing about who built it.
build_linux() {
    podman build -q -t rustapple-build -f assets/package/Containerfile assets/package
    podman run --rm --userns=keep-id --security-opt label=disable \
        -v "$PWD:/rustapple:ro" -v "$PWD/target/linux:/target" \
        -v "$sysroot:/rust:ro" -v "$cargo_home/registry:/cargo/registry" \
        -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target -e PATH=/rust/bin:/usr/bin:/bin \
        -w /rustapple rustapple-build \
        cargo build --release --locked -p rustapple-desktop
}

# Builds the Windows program. RUSTFLAGS replaces the flags in .cargo/config.toml,
# so the static C runtime has to be repeated.
build_windows() {
    RUSTFLAGS="-C target-feature=+crt-static \
--remap-path-prefix=$PWD=/rustapple --remap-path-prefix=$cargo_home=/cargo \
--remap-path-prefix=$sysroot=/rust" \
        cargo xwin build --release --locked -p rustapple-desktop \
        --target x86_64-pc-windows-msvc --target-dir target/windows
}

# Collects the licenses of all dependencies.
list_licenses() {
    cargo about generate --locked --fail -c assets/package/about.toml \
        --manifest-path crates/rustapple-desktop/Cargo.toml \
        -o "$out/THIRD-PARTY-LICENSES.html" assets/package/about.hbs
    # cargo-about does not find Slint's own license, which is in a subfolder.
    local slint
    slint=$(cargo pkgid --locked -p slint | sed 's/.*[#@]//')
    cp "$cargo_home"/registry/src/*/"slint-$slint/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md" \
        "$out/LICENSE-SLINT.md"
}

# Runs one step and shows its output only if it fails.
step() {
    if ! "$1" >"$out/$1.log" 2>&1; then
        tail -40 "$out/$1.log"
        echo "$1 failed" >&2
        return 1
    fi
}

step list_licenses &
licenses=$!
step build_linux &
linux_build=$!
step build_windows
wait "$linux_build"
wait "$licenses"

for package in "$linux" "$windows"; do
    mkdir "$out/$package"
    cp LICENSE-MIT LICENSE-APACHE CHANGELOG.md "$out/THIRD-PARTY-LICENSES.html" \
        "$out/LICENSE-SLINT.md" "$out/$package"
done

cp target/linux/release/rustapple-desktop assets/package/README.txt "$out/$linux"
share=$out/$linux/share
install -Dm644 assets/rustapple-ii.desktop "$share/applications/rustapple-ii.desktop"
install -Dm644 assets/logo.svg "$share/icons/hicolor/scalable/apps/rustapple-ii.svg"

cp target/windows/x86_64-pc-windows-msvc/release/rustapple-desktop.exe "$out/$windows"
sed 's/$/\r/' assets/package/README.txt >"$out/$windows/README.txt"

# The commit's date makes two packages of the same commit comparable.
find "$out/$linux" "$out/$windows" -exec touch -d "@$source_date" {} +
cd "$out"
tar --sort=name --owner=0 --group=0 --numeric-owner -c "$linux" | gzip -9n >"$linux.tar.gz"
TZ=UTC zip -qrX9 "$windows.zip" "$windows"
sha256sum "$linux.tar.gz" "$windows.zip" >SHA256SUMS
cat SHA256SUMS
