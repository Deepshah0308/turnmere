#!/bin/sh
# Opens the player in a window, one and a half times the phone's size: ./preview.sh [MUSIC-FOLDER]
# H = Home, N = hold Home, L = Power
cd "$(dirname "$0")" && . tools/env.sh && tools/gently.sh cargo build || exit 1
mkdir -p build
SLINT_SCALE_FACTOR=1.5 TURNMERE_SETTINGS=${TURNMERE_SETTINGS:-build/settings} exec target/debug/turnmere "${1:-music}"
