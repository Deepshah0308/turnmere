#!/bin/sh
# Puts the player on the phone and starts it. The phone has to run Linux already, see start-linux.sh.
#   phone/install.sh                  the player; what is on the phone stays
#   phone/install.sh MUSIC-FOLDER     also copies the songs in that folder, into the phone's memory
set -e
cd "$(dirname "$0")/.."
O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}
P=target/aarch64-unknown-linux-gnu/release/turnmere
[ -f "$P" ] || { echo "build it first: tools/build-phone.sh"; exit 1; }
"$O" exec -- test -x /run/turnmere/usr/bin/bluealsa || "$O" push build/phone/root.tgz /run/root.tgz
"$O" push "$P" /run/turnmere.new
for f in start-player.sh keep-wifi.sh; do "$O" push "phone/$f" "/run/$f"; done
"$O" push phone/a7-wifi-start /run/a7wifi
# the phone does not know where it is: give it this computer's time zone
zone=$(mktemp); trap 'rm -rf "$zone" "$songs"' EXIT
tail -n 1 /etc/localtime > "$zone"; "$O" push "$zone" /run/turnmere.zone
if [ -n "$1" ]; then
    size=$(du -sm "$1" | cut -f1)
    [ "$size" -le 400 ] || { echo "$1 has $size MB. The phone has about 1 GB of memory for everything, so 400 is the most"; exit 1; }
    songs=$(mktemp); tar cf "$songs" --owner=0 --group=0 -C "$1" .
    "$O" push "$songs" /run/songs.tar
    "$O" exec -- sh -c 'mkdir -p /run/turnmere/music && tar xf /run/songs.tar -C /run/turnmere/music && rm /run/songs.tar'
fi
"$O" exec -- sh /run/start-player.sh
