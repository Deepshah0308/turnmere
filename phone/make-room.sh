#!/bin/sh
# Makes iOS smaller, so that Turnmere gets its own storage. Linux has to run on the phone, see start-linux.sh.
#   phone/make-room.sh look     says how much is free and what is recommended, changes nothing
#   phone/make-room.sh          asks, saves what is yours, and takes the recommended size
#   phone/make-room.sh 4        the same with 4 GB
set -e
cd "$(dirname "$0")/.."
O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}
# older ones refuse less than 10 GB
v=$("$O" --version | cut -d' ' -f2)
[ "$(printf '0.4.86\n%s\n' "$v" | sort -V | head -1)" = 0.4.86 ] || { echo "Orchard $v is too old for this. Run: orchard update"; exit 1; }
if "$O" exec -- sfdisk -d /dev/asp0n1 | grep -q 'start=.*name="Turnmere"'; then echo "Turnmere already has its storage. Changing the size would erase it"; exit 1; fi
disk=$("$O" exec -- blockdev --getsize64 /dev/asp0n1)
ios=$(mktemp); trap 'rm -f "$ios"' EXIT
"$O" exec -- sh -c 'dd if=/dev/asp0n1p1 bs=4096 count=9850 2>/dev/null' > "$ios"
want=; [ "$1" = look ] || want=$1
gb=$(python3 phone/storage-advice.py "$disk" $want < "$ios")
[ "$1" = look ] && exit 0
echo; echo "iOS becomes $gb GB smaller. This is experimental: if it fails, the phone may need a full restore, which erases it."
echo "iOS has to show the right date and time (Settings, General, Date & Time). With a wrong clock the step is cut off in the middle."
echo "If you are asked to remove a system snapshot: iOS cannot become smaller with it, and it cannot be put back."
printf 'Type %s to go on: ' "$gb GB"; read -r answer; [ "$answer" = "$gb GB" ] || { echo "nothing was changed"; exit 1; }
"$O" exec -- test ! -e /run/turnmere/music || phone/save.sh
SHRINK=$gb exec phone/start-linux.sh
