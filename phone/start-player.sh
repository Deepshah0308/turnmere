#!/bin/sh
# Shows the player on the phone's screen. Everything is in memory, nothing on the phone's storage changes. Runs on the phone, see install.sh.
# If a new version stops within 8 seconds, the one before it comes back.
R=/run/turnmere
if [ -f /run/root.tgz ]; then mkdir -p $R; tar xzf /run/root.tgz -C $R || exit 1; rm /run/root.tgz; fi
mkdir -p $R/app $R/music $R/tmp $R/etc $R/run/udev/data
for d in dev sys proc; do mkdir -p $R/$d; grep -q " $R/$d " /proc/mounts || mount --bind /$d $R/$d; done
# no udev here: tell libinput by hand what the two inputs are
printf 'I:1\nE:ID_INPUT=1\nE:ID_INPUT_KEY=1\nG:seat\n' > $R/run/udev/data/c13:64
printf 'I:1\nE:ID_INPUT=1\nE:ID_INPUT_TOUCHSCREEN=1\nG:seat\n' > $R/run/udev/data/c13:65
: > $R/run/udev/control
# the player finds servers by name
cp /etc/resolv.conf $R/etc/resolv.conf 2>/dev/null
# the speaker starts at its loudest, 204. 192 is 6 dB below that; Linux has no speaker protection here
chroot $R /usr/bin/amixer -q -c 0 cset numid=1 192 || { echo "cannot set the speaker level, nothing changed"; exit 1; }

stop() { [ -f /run/turnmere.pid ] && kill "$(cat /run/turnmere.pid)" 2>/dev/null && sleep 1; }
start() {
    env -i TZ="$(cat /run/turnmere.zone 2>/dev/null)" HOME=/tmp PATH=/usr/bin:/bin XDG_RUNTIME_DIR=/tmp SLINT_BACKEND=linuxkms-software SLINT_SCALE_FACTOR=2 RUST_BACKTRACE=1 \
        setsid chroot $R /app/turnmere /music --phone >/run/player.log 2>&1 </dev/null &
    echo $! > /run/turnmere.pid
    sleep 8
    kill -0 "$(cat /run/turnmere.pid)" 2>/dev/null
}

stop
if [ -f /run/turnmere.new ]; then
    [ -f $R/app/turnmere ] && mv $R/app/turnmere $R/app/turnmere.before
    mv /run/turnmere.new $R/app/turnmere; chmod 755 $R/app/turnmere
fi
chmod +x /run/keep-wifi.sh; setsid /run/keep-wifi.sh >/dev/null 2>&1 </dev/null &
if start; then echo "player is running"; exit 0; fi
echo "the player stopped:"; tail -5 /run/player.log
[ -f $R/app/turnmere.before ] || exit 1
echo "going back to the version before"; mv $R/app/turnmere.before $R/app/turnmere; start; exit 1
