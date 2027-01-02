#!/bin/sh
# Checks phone/make-storage.sh on invented disks in files, with the phone's sector size where sfdisk can do that. Needs no root and no phone.
cd "$(dirname "$0")/.." || exit 1
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; bad=0
mkdir "$T/bin"; real=$(command -v sfdisk || echo /usr/sbin/sfdisk)
size=512; option=; "$real" --help 2>&1 | grep -q -- --sector-size && { size=4096; option="--sector-size 4096"; }; mb=$((1048576 / size))
# files instead of disks: these stand in for what needs the phone. Every write is noted
printf '#!/bin/sh\nexec %s %s "$@"\n' "$real" "$option" > "$T/bin/sfdisk"
printf '#!/bin/sh\necho "$@" >> %s/log\n[ "$1" = --getro ] && echo 1\nexit 0\n' "$T" > "$T/bin/blockdev"
printf '#!/bin/sh\nexit 0\n' > "$T/bin/partprobe"
chmod +x "$T/bin/"*
new() { # size of the disk and of iOS in MB
    rm -rf "$T/d"; mkdir "$T/d"; D=$T/d/disk; truncate -s "$1M" "$D"; : > "$T/log"
    printf 'label: gpt\nfirst-lba: 40\nstart=40, size=%s, type=7C3457EF-0000-11AA-AA11-00306543ECAC, name="Container"\n' $(($2 * mb)) | "$T/bin/sfdisk" -q "$D"
}
run() { touch "$T/fence-paused"; FENCE=$T/fence PATH="$T/bin:$PATH" DISK=$D LEAST=${least:-1000} PROGRAMS="echo format" sh phone/make-storage.sh "$@" 2>&1; }
check() { if [ "$1" = 0 ]; then echo "storage: PASS $2"; else echo "storage: FAIL $2"; bad=1; fi; }
# the tables are at the two ends
sum() { { head -c 1048576 "$D"; tail -c 1048576 "$D"; } | sha256sum; }

new 16000 15990; a=$(sum); out=$(run); [ $? != 0 ] && [ "$a" = "$(sum)" ] && echo "$out" | grep -q "iOS has to become smaller"; check $? "a full disk is left alone"
new 16000 10000; a=$(sum); out=$(run look); [ "$a" = "$(sum)" ] && echo "$out" | grep -q "^629[0-9] MB"; check $? "looking changes nothing"
truncate -s 0 "$T/d/none"; D=$T/d/none; truncate -s 100M "$D"; a=$(sum); run >/dev/null; [ $? != 0 ] && [ "$a" = "$(sum)" ]; check $? "a disk without iOS is left alone"
# the script waits for real partition nodes, which a file has not: it must stop there, without formatting
new 16000 10000; before=$("$T/bin/sfdisk" -d "$D" | grep Container); out=$(run); r=$?
after=$("$T/bin/sfdisk" -d "$D"); echo "$after" | grep -qF "$before" && [ "$(echo "$after" | grep -c 'start=')" = 2 ] && [ $r != 0 ] && echo "$out" | grep -q "nothing was formatted" && ! echo "$out" | grep -q "^format"; check $? "iOS's entry stays as it was, and ours comes behind it"
start=$(echo "$after" | sed -n 's/.*start= *\([0-9]*\),.*name="Turnmere".*/\1/p'); [ $((start % mb)) = 0 ] && [ "$start" -ge $((40 + 10000 * mb)) ]; check $? "ours starts at a whole MB"
a=$(sum); out=$(run); [ $? = 0 ] && [ "$a" = "$(sum)" ] && echo "$out" | grep -q "already has"; check $? "a second time changes nothing"
exit $bad
