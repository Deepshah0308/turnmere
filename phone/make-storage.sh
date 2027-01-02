#!/bin/sh
# Gives Turnmere its own partition in the free space behind iOS, and formats that one. Runs on the phone, see install-lasting.sh.
# It never touches a partition that was there before, and stops if anything looks different from what it expects.
set -e
DISK=${DISK:-/dev/asp0n1}; HERE=$(dirname "$0"); FENCE=${FENCE:-/run/storage-fence}; PROGRAMS=${PROGRAMS-chroot /run/tools}
before=$(mktemp); after=$(mktemp); 
# also locks the disk again when something went wrong
trap 'r=$?; rm -f "$before"* "$after"*; [ $r = 0 ] || rm -f $FENCE-pause; exit $r' EXIT
parts() { grep '^/.*start=' "$1"; }
name() { sed -n 's|^\(/[^ ]*\) *:.*name="Turnmere".*|\1|p' "$1"; }
sfdisk -d "$DISK" > "$before"
grep -q '^label: gpt' "$before" || { echo "this is not the disk of an iPhone with iOS"; exit 1; }
parts "$before" | grep -qi '7C3457EF-0000-11AA-AA11-00306543ECAC' || { echo "iOS is not on this disk"; exit 1; }
[ -z "$(name "$before")" ] || { echo "Turnmere already has its storage: $(name "$before")"; exit 0; }
# free space behind the last partition, in MB
sector=$(sed -n 's/^sector-size: //p' "$before"); last=$(sed -n 's/^last-lba: //p' "$before")
end=$(parts "$before" | sed 's/.*start= *\([0-9]*\), size= *\([0-9]*\).*/\1 \2/' | awk '{ e = $1 + $2; if (e > m) m = e } END { print m }')
free=$(( (last + 1 - end) * sector / 1000000 ))
[ "$free" -ge "${LEAST:-1000}" ] || { echo "only $free MB are free: iOS has to become smaller first"; exit 1; }
[ "$1" = look ] && { echo "$free MB are free for Turnmere"; exit 0; }
# a whole number of MB, and no size: everything up to the end
start=$(( (end * sector + 1048575) / 1048576 * 1048576 / sector ))
sh "$HERE/begin.sh" unlock
echo "start=$start, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name=\"Turnmere\"" | sfdisk --append --no-reread --force "$DISK" >/dev/null
sfdisk -d "$DISK" > "$after"
ours=$(name "$after")
parts "$after" | grep -v 'name="Turnmere"' > "$after.old"; parts "$before" > "$before.old"
cmp -s "$before.old" "$after.old" || { echo "the other partitions changed: putting the table back"; sfdisk --no-reread --force "$DISK" < "$before" >/dev/null; exit 1; }
partprobe "$DISK" 2>/dev/null || blockdev --rereadpt "$DISK" || true
for i in $(seq 20); do [ -b "$ours" ] && break; sleep 0.5; done
[ -b "$ours" ] || { echo "the new partition does not show up; nothing was formatted"; exit 1; }
sh "$HERE/begin.sh" unlock
$PROGRAMS mkfs.ext4 -q -L Turnmere -m 1 "$ours"
echo "Turnmere has $free MB of its own: $ours"
