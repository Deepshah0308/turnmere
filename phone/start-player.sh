#!/bin/sh
# Shows the player on the phone's screen. Everything is in memory, nothing on the phone's storage changes. Runs on the phone, see install.sh.
# If a new version stops within 8 seconds, the one before it comes back.
R=/run/turnmere
launch() {
    env -i TZ="$(cat /run/turnmere.zone 2>/dev/null)" HOME=/tmp PATH=/usr/bin:/bin XDG_RUNTIME_DIR=/tmp SLINT_BACKEND=linuxkms-software SLINT_SCALE_FACTOR=2 RUST_BACKTRACE=1 \
        setsid chroot $R /app/turnmere /music --phone >/run/player.log 2>&1 </dev/null &
    echo $! > /run/turnmere.pid
}
running() { kill -0 "$(cat /run/turnmere.pid)" 2>/dev/null; }
if [ "$1" = guard ]; then
    # a crash must not leave an empty screen: start the player again, and keep what it said
    echo $$ > /run/guard.pid
    while sleep 3; do running || { cp /run/player.log /run/crash.log; launch; }; done
fi
if [ -f /run/root.tgz ]; then mkdir -p $R; tar xzf /run/root.tgz -C $R || exit 1; rm /run/root.tgz; fi
mkdir -p $R/app $R/music $R/tmp $R/etc $R/run/udev/data $R/run/dbus $R/run/wpa $R/var/lib/bluetooth
# Wi-Fi without a network yet: one is chosen on the phone. Its control socket is shared with the player
if [ -d /sys/class/net/wlan0 ] || { [ -f /run/a7wifi ] && sh /run/a7wifi; }; then
    for i in $(seq 20); do [ -d /sys/class/net/wlan0 ] && break; sleep 1; done
    if ! pidof wpa_supplicant >/dev/null; then
        [ -f /run/wpa.conf ] || (umask 077; echo "ctrl_interface=/run/wpa" > /run/wpa.conf)
        wpa_supplicant -B -i wlan0 -c /run/wpa.conf >/run/wpa.log 2>&1
    fi
    grep -q " $R/run/wpa " /proc/mounts || mount --bind /run/wpa $R/run/wpa
fi
for d in dev sys proc; do mkdir -p $R/$d; grep -q " $R/$d " /proc/mounts || mount --bind /$d $R/$d; done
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
