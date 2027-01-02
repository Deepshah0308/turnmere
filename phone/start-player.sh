#!/bin/sh
# Shows the player on the phone's screen. Runs on the phone, see install.sh. /run/turnmere is in memory, or the phone's own storage after install-lasting.sh.
# If a new version stops within 8 seconds, the one before it comes back.
R=/run/turnmere
launch() {
    env -i TZ="$(cat /run/turnmere.zone 2>/dev/null)" HOME=/tmp PATH=/usr/bin:/bin XDG_RUNTIME_DIR=/tmp SLINT_BACKEND=linuxkms-software SLINT_SCALE_FACTOR=2 RUST_BACKTRACE=1 \
        setsid chroot $R /app/turnmere /music --phone >/run/player.log 2>&1 </dev/null &
    echo $! > /run/turnmere.pid
}
lasting() { grep -q " $R ext4 " /proc/mounts; }
running() { kill -0 "$(cat /run/turnmere.pid)" 2>/dev/null; }
# the player asks for a restart: "again" comes back to Turnmere, anything else starts iOS
leave() {
    for p in /run/turnmere.pid /run/keep-wifi.pid; do kill "$(cat $p)" 2>/dev/null; done
    for p in bluealsa bluetoothd dbus-daemon wpa_supplicant; do killall $p 2>/dev/null; done
    [ "$1" = again ] && cp $R/boot/Image $R/boot/initramfs.cpio.gz /run/
    # the next start finds the Wi-Fi chip as this one leaves it, and its driver only takes it switched off properly
    w=/sys/module/apple_a7_wlan/parameters
    [ "$1" = again ] && [ "$(cat $w/session_active 2>/dev/null)" = Y ] && { ip link set wlan0 down; echo 1 > $w/stop || cat $w/status > $R/boot/wifi-stop.txt; }
    sleep 1; sync
    for d in run/wpa run dev sys proc; do umount $R/$d 2>/dev/null; done
    if lasting; then umount $R || mount -o remount,ro $R; fi
    # only comes back if it did not work
    if [ "$1" = again ]; then orchard-warm-restart /run/Image /run/initramfs.cpio.gz >/run/restart.log 2>&1; else reboot -f; fi
    if lasting; then mount -o remount,rw $R; else sh /run/begin.sh attach; fi
    exec sh "$0"
}
if [ "$1" = guard ]; then
    # a crash must not leave an empty screen: start the player again, and keep what it said
    echo $$ > /run/guard.pid
    while sleep 3; do
        [ -f /run/wpa/leave ] && { how=$(cat /run/wpa/leave); rm /run/wpa/leave; leave "$how"; }
        running || { cp /run/player.log /run/crash.log; launch; }
    done
fi
# no text on the screen between the logo and the player
dmesg -n 1; printf '\033[2J\033[?25l' > /dev/tty0
[ -f /usr/share/splash.gz ] && zcat /usr/share/splash.gz > /dev/fb0 2>/dev/null
if [ -f /run/root.tgz ]; then mkdir -p $R; tar xzf /run/root.tgz -C $R || exit 1; rm /run/root.tgz; fi
mkdir -p $R/app $R/music $R/tmp $R/etc $R/run $R/var/lib/bluetooth
conf=/run/wpa.conf; wpa=/run/wpa; mkdir -p $wpa
if lasting; then
    # what runs while the phone is on does not belong on the storage
    grep -q " $R/run " /proc/mounts || mount -t tmpfs tmpfs $R/run
    # the next start needs these, see begin.sh. Never half a file, even when the battery dies right now
    mkdir -p $R/boot
    for f in start-player.sh keep-wifi.sh a7wifi turnmere.zone; do cmp -s /run/$f $R/boot/$f || { cp /run/$f $R/boot/$f.new; sync; mv $R/boot/$f.new $R/boot/$f; }; done
    conf=$R/etc/wpa.conf
    [ -f $conf ] || (umask 077; cat /run/wpa.conf 2>/dev/null || echo "ctrl_interface=$wpa") > $conf
    chmod 600 $conf
fi
mkdir -p $R/run/udev/data $R/run/dbus $R/run/wpa
# Wi-Fi without a network yet: one is chosen on the phone. Its control socket is shared with the player
if [ -d /sys/class/net/wlan0 ] || { [ -f /run/a7wifi ] && sh /run/a7wifi; }; then
    for i in $(seq 20); do [ -d /sys/class/net/wlan0 ] && break; sleep 1; done
    if ! pidof wpa_supplicant >/dev/null; then
        [ -f $conf ] || (umask 077; echo "ctrl_interface=$wpa" > $conf)
        (umask 077; wpa_supplicant -B -i wlan0 -c $conf >/run/wpa.log 2>&1)
    fi
fi
grep -q " $R/run/wpa " /proc/mounts || mount --bind $wpa $R/run/wpa
for d in dev sys proc; do mkdir -p $R/$d; grep -q " $R/$d " /proc/mounts || mount --bind /$d $R/$d; done
# the battery's gauge gives up for good when it starts before the charger: start it again
w1=/sys/bus/serial/drivers/w1-uart
[ -d /sys/class/power_supply/battery ] || for d in $w1/serial*; do [ -e "$d" ] && { echo "${d##*/}" > $w1/unbind; sleep 1; echo "${d##*/}" > $w1/bind; sleep 1; }; done
# no udev here: tell libinput by hand what the two inputs are
printf 'I:1\nE:ID_INPUT=1\nE:ID_INPUT_KEY=1\nG:seat\n' > $R/run/udev/data/c13:64
printf 'I:1\nE:ID_INPUT=1\nE:ID_INPUT_TOUCHSCREEN=1\nG:seat\n' > $R/run/udev/data/c13:65
: > $R/run/udev/control
# Bluetooth headphones: the message bus, the pairing, and the sound. They keep running when the player is replaced
side() { env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/tmp setsid chroot $R "$@" >>/run/bluetooth.log 2>&1 </dev/null & }
if [ -d /sys/class/bluetooth ] && [ -x $R/usr/bin/bluealsa ]; then
    modprobe uhid 2>/dev/null
    pidof dbus-daemon >/dev/null || { rm -f $R/run/dbus/*; side dbus-daemon --config-file=/etc/dbus-1/turnmere.conf --nofork --nopidfile; sleep 1; }
    pidof bluetoothd >/dev/null || { side /usr/libexec/bluetooth/bluetoothd -n; sleep 2; }
    pidof bluealsa >/dev/null || side bluealsa -p a2dp-source
fi
# the player finds servers by name
cp /etc/resolv.conf $R/etc/resolv.conf 2>/dev/null
# the speaker starts at its loudest, 204. 192 is 6 dB below that; Linux has no speaker protection here
chroot $R /usr/bin/amixer -q -c 0 cset numid=1 192 || { echo "cannot set the speaker level, nothing changed"; exit 1; }

stop() { [ -f /run/guard.pid ] && kill "$(cat /run/guard.pid)" 2>/dev/null; [ -f /run/turnmere.pid ] && kill "$(cat /run/turnmere.pid)" 2>/dev/null && sleep 1; }
start() { launch; sleep 8; running; }

stop
if [ -f /run/turnmere.new ]; then
    [ -f $R/app/turnmere ] && mv $R/app/turnmere $R/app/turnmere.before
    mv /run/turnmere.new $R/app/turnmere; chmod 755 $R/app/turnmere
fi
chmod +x /run/keep-wifi.sh; setsid /run/keep-wifi.sh >/dev/null 2>&1 </dev/null &
if start; then setsid sh "$0" guard >/dev/null 2>&1 </dev/null & echo "player is running"; exit 0; fi
echo "the player stopped:"; tail -5 /run/player.log
[ -f $R/app/turnmere.before ] || exit 1
echo "going back to the version before"; mv $R/app/turnmere.before $R/app/turnmere; start; exit 1
