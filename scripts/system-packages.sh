#!/usr/bin/env bash
# Makes the packages for Debian, Fedora and Arch Linux (REQ-PLAT-006).
#
# scripts/package.sh calls this. It can also be run by itself afterwards. The
# program is not compiled again: all packages contain the same file as the
# archive for Linux.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=target/package
content=$out/rustapple-ii-$version-linux-x86_64
date=$(stat -c %Y "$content/rustapple-desktop")

for format in deb rpm archlinux; do
    podman run --rm --userns=keep-id --security-opt label=disable \
        -v "$PWD/$content:/content:ro" -v "$PWD/assets/package:/package:ro" \
        -v "$PWD/$out:/out" -w /content \
        -e VERSION="$version" -e SOURCE_DATE_EPOCH="$date" \
        docker.io/goreleaser/nfpm:latest \
        package -f /package/nfpm.yaml -p "$format" -t /out/
done

cd "$out"
sha256sum rustapple-ii[-_]"$version"[-_]*.{tar.gz,zip,deb,rpm,pkg.tar.zst} >SHA256SUMS
cat SHA256SUMS
