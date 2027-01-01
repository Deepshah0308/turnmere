#!/bin/sh
# Builds the player for the phone: target/aarch64-unknown-linux-gnu/release/turnmere
cd "$(dirname "$0")/.." || exit 1
. tools/env.sh
L=$PWD/build/phone/lib
[ -d "$L/pc" ] || { echo "first run: python3 phone/make-root.py"; exit 1; }
unset PKG_CONFIG_PATH
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_LIBDIR="$L/pc"
export RUSTFLAGS="-L $L -C link-arg=-Wl,--allow-shlib-undefined"
exec tools/gently.sh cargo zigbuild --release --target aarch64-unknown-linux-gnu.2.36 "$@"
