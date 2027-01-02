#!/bin/sh
# Runs on the phone at every start, in the first seconds, see tools/make-boot.sh. Shows the logo, and starts the player if it lives on the phone's storage.
#   begin.sh            at the start
#   begin.sh unlock     makes the disk writable, except for the partitions that are not ours; make-storage.sh needs it
#   begin.sh attach     the same, and shows our partition at /run/turnmere
# iOS's partition is set read-only and stays so. Only the partition with the name Turnmere may be written.
DISK=${DISK:-/dev/asp0n1}; R=${R:-/run/turnmere}; FENCE=${FENCE:-/run/storage-fence}
find_ours() { sfdisk -d "$DISK" 2>/dev/null | sed -n 's|^\(/[^ ]*\) *:.*name="Turnmere".*|\1|p'; }
unlock() {
    ours=$(find_ours)
    [ "$(echo "$ours" | wc -w)" -le 1 ] || { echo "more than one partition is called Turnmere"; return 1; }
    # Orchard sets every disk read-only again each second. Ask it to stop, then lock all partitions but ours
    touch $FENCE-pause
    for i in $(seq 50); do [ -e $FENCE-paused ] && break; sleep 0.1; done
    [ -e $FENCE-paused ] || { echo "the storage guard does not answer"; return 1; }
    for p in "$DISK"p*; do [ "$p" = "$ours" ] || [ ! -e "$p" ] || blockdev --setro "$p" || return 1; done
    for p in "$DISK"p*; do [ "$p" = "$ours" ] || [ ! -e "$p" ] || [ "$(blockdev --getro "$p")" = 1 ] || { echo "cannot protect $p"; return 1; }; done
    blockdev --setrw "$DISK" && { [ -z "$ours" ] || blockdev --setrw "$ours"; }
}
attach() {
    [ -n "$(find_ours)" ] || { echo "no storage for Turnmere on this phone"; return 1; }
    unlock && mkdir -p "$R" && mount -t ext4 -o noatime "$ours" "$R"
}
[ -n "$1" ] && { "$1"; exit; }

(
    for i in $(seq 100); do [ -c /dev/fb0 ] && break; sleep 0.1; done
    printf '\033[?25l' > /dev/tty0; zcat /usr/share/splash.gz > /dev/fb0
) 2>/dev/null &
for i in $(seq 30); do [ -n "$(find_ours)" ] && break; sleep 1; done
cp "$0" /run/begin.sh
attach || exit 0
# touch, sound and the radios come up in the first seconds
for i in $(seq 20); do [ -c /dev/input/event1 ] && [ -d /proc/asound/card0 ] && break; sleep 1; done
for f in start-player.sh keep-wifi.sh a7wifi turnmere.zone; do cp "$R/boot/$f" /run/; done
exec sh /run/start-player.sh >/run/start-player.log 2>&1
