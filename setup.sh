#!/bin/sh
# Gets what is needed to build and test, into tools/ only. Safe to run again.
#   ./setup.sh           for the computer
#   ./setup.sh --phone   also for the phone: the cross compiler and the phone's libraries
set -e
cd "$(dirname "$0")"
[ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || echo "note: this was only tried on 64-bit Linux"
T=$PWD/tools/rust; export RUSTUP_HOME="$T/rustup" CARGO_HOME="$T/cargo"
if [ ! -x "$T/cargo/bin/cargo" ]; then
    mkdir -p "$T"
    curl --proto '=https' -fsSL https://sh.rustup.rs -o "$T/rustup.sh"
    sh "$T/rustup.sh" -y --no-modify-path --profile minimal --default-toolchain 1.101
fi
if [ ! -x tools/slint-viewer ]; then
    tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
    curl --proto '=https' -fsSL https://github.com/slint-ui/slint/releases/download/v1.19.1/slint-viewer-linux.tar.gz -o "$tmp/v.tgz"
    echo "ae41f8e0b61c7f746d78f7240de9dd110bc9e86606cf43dcebfebd6e6ed8af1e  $tmp/v.tgz" | sha256sum -c --quiet
    tar xzf "$tmp/v.tgz" -C "$tmp"; cp "$(find "$tmp" -type f -name slint-viewer)" tools/
fi
. tools/env.sh
for p in alsa libudev libinput xkbcommon gbm fontconfig; do pkg-config --exists $p || missing="$missing $p"; done
[ -z "$missing" ] || echo "missing:$missing. On Debian, Ubuntu and Mint: sudo apt install pkg-config libasound2-dev libudev-dev libinput-dev libxkbcommon-dev libgbm-dev libfontconfig-dev"
if [ "$1" = --phone ]; then
    "$T/cargo/bin/rustup" target add aarch64-unknown-linux-gnu
    [ -x "$T/zig/bin/cargo-zigbuild" ] || { python3 -m venv "$T/zig"; "$T/zig/bin/pip" install -q ziglang==0.17.1 cargo-zigbuild==0.25.1; }
    [ -f build/phone/root.tgz ] || python3 phone/make-root.py
fi
[ -z "$missing" ] && echo "ready" || echo "ready, except for the missing packages above"
