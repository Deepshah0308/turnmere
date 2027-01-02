#!/bin/sh
# Installs Turnmere on the phone's storage, next to iOS, so that songs and settings stay. The steps before this one are in the README:
# back up iOS, make iOS smaller, and start Linux with start-linux.sh. iOS stays on the phone.
#   phone/install-lasting.sh look     only says how much space there is, changes nothing
#   phone/install-lasting.sh          does it
set -e
cd "$(dirname "$0")/.."
O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}
P=target/aarch64-unknown-linux-gnu/release/turnmere
for f in begin.sh make-storage.sh; do "$O" push "phone/$f" "/run/$f" >/dev/null; done
[ "$1" = look ] && exec "$O" exec -- sh /run/make-storage.sh look
for f in "$P" build/phone/root.tgz build/boot/initramfs.cpio.gz build/boot/Image.gz; do [ -f "$f" ] || { echo "$f is missing. Run tools/build-phone.sh and tools/make-boot.sh first"; exit 1; }; done
"$O" exec -- sh -c '! [ -e /run/turnmere ]' || { echo "Turnmere already runs on the phone. Start the phone again with phone/start-linux.sh, then this"; exit 1; }
"$O" push build/phone/root.tgz /run/root.tgz
"$O" exec -- sh -ec '
    mkdir -p /run/tools; tar xzf /run/root.tgz -C /run/tools; mount --bind /dev /run/tools/dev
    sh /run/make-storage.sh; umount /run/tools/dev; sh /run/begin.sh attach
    tar xzf /run/root.tgz -C /run/turnmere; rm /run/root.tgz; mkdir -p /run/turnmere/boot'
if [ -f backup/phone.tgz ]; then
    "$O" push backup/phone.tgz /run/turnmere/boot/phone.tgz
    "$O" exec -- sh -ec 'cd /run/turnmere; tar xzf boot/phone.tgz; rm boot/phone.tgz'
fi
# what a restart without the computer needs: the kernel, the start system, and the radios'"'"' firmware, which Orchard adds at each start
"$O" push build/boot/Image.gz /run/turnmere/boot/Image.gz
"$O" push build/boot/initramfs.cpio.gz /run/turnmere/boot/initramfs.cpio.gz
"$O" exec -- sh -ec 'cd /run/turnmere/boot; gunzip -f Image.gz; cd /; find lib/firmware | cpio -o -H newc 2>/dev/null | gzip >> /run/turnmere/boot/initramfs.cpio.gz; sync'
exec phone/install.sh
