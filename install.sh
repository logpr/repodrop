#!/bin/sh
set -eu

# Install the executable and all shell hooks for the current user.
if [ "${1:-}" = "--source" ]; then
    project=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
    cargo build --release --locked --manifest-path "$project/Cargo.toml"
    exec "$project/target/release/repodrop" install
fi
if [ "$#" -ne 0 ]; then
    echo "Usage: sh install.sh [--source]" >&2
    exit 1
fi
case "$(uname -s)" in
    Linux) system=unknown-linux-musl ;;
    Darwin) system=apple-darwin ;;
    *) echo 'Use install.ps1 on Windows. This installer supports Linux and macOS.' >&2; exit 1 ;;
esac
case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo 'Supported architectures: x86_64 and arm64.' >&2; exit 1 ;;
esac
command -v curl >/dev/null 2>&1 || { echo 'curl is required.' >&2; exit 1; }
asset="repodrop-$arch-$system"
base="https://github.com/itsvarp/repodrop/releases/latest/download"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
printf 'Downloading RepoDrop for %s...\n' "$arch-$system"
curl --fail --silent --show-error --location --proto '=https' "$base/$asset" -o "$tmp/$asset"
curl --fail --silent --show-error --location --proto '=https' "$base/$asset.sha256" -o "$tmp/checksum"
(
    cd "$tmp"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum --check checksum
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 --check checksum
    else
        echo 'sha256sum or shasum is required to verify the download.' >&2
        exit 1
    fi
)
chmod 755 "$tmp/$asset"
"$tmp/$asset" install
