#!/bin/sh
# Makes build/boot/: what the phone starts with. Orchard's own start system, plus Turnmere's logo instead of text,
# plus phone/begin.sh, which starts the player by itself once it is installed on the phone's storage.
# Needs Orchard, ffmpeg and cpio. start-linux.sh runs this when something is missing.
set -e
cd "$(dirname "$0")/.."
. tools/env.sh
O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}
B=$PWD/build/boot; rm -rf "$B/add"; mkdir -p "$B/add/usr/share" "$B/add/usr/libexec"

# the logo: once as the whole screen, and small for the moment before Linux runs
SLINT_SCALE_FACTOR=2 tools/slint-viewer --edition 1.19 --component Splash --screenshot "$B/splash.png" ui/splash.slint
shot() { ffmpeg -v error -y -i "$B/splash.png" -vf "$1" -f rawvideo -pix_fmt "$2" -; }
shot scale=640:1136 bgra > "$B/splash.raw"
[ "$(stat -c %s "$B/splash.raw")" = $((640 * 1136 * 4)) ] || { echo "the logo has the wrong size"; exit 1; }
gzip -9nc "$B/splash.raw" > "$B/add/usr/share/splash.gz"
{ printf m1n1_logo_256128; shot crop=256:256:192:440 rgba; shot crop=256:256:192:440,scale=128:128 rgba; } > "$B/logo.bin"

# Orchard's part, and where it got its pieces from
"$O" build hardware-check --device n53 >"$B/build.log" 2>&1 || { tail -5 "$B/build.log"; exit 1; }
made=$(ls -td "$HOME"/.cache/orchard/recipes/*/examples/hardware-check/out/apple-4k | head -n 1)
kernel=$(sed -n 's/^kernel = "\(.*\)"$/\1/p' "$made/run.toml")
loader=$(sed -n "s/.*--loader \([^ ]*\) .*/\1/p" "$made/commands.sh" | head -n 1)
gzip -dc "$made/initramfs.cpio.gz" | (cd "$B" && cpio -i --quiet --to-stdout init) > "$B/init.before"
# its messages go to a file, the logo goes on the screen, and the player starts beside the connection to the computer
awk '/^exec <\/dev\/console/ { print "exec </dev/null >/run/boot.log 2>&1\nsh /usr/libexec/turnmere-begin &"; n++; next } { print } END { exit n != 1 }' "$B/init.before" > "$B/add/init" ||
    { echo "Orchard's start script has changed: tools/make-boot.sh needs a look"; exit 1; }
cp phone/begin.sh "$B/add/usr/libexec/turnmere-begin"; chmod 755 "$B/add/init"
(cd "$B/add" && find . -type f | sed 's|^\./||' | sort | cpio -o -H newc -R 0:0 --quiet | gzip -9n) > "$B/add.cpio.gz"
cat "$made/initramfs.cpio.gz" "$B/add.cpio.gz" > "$B/initramfs.cpio.gz"
cp "$kernel" "$B/Image.gz"; for d in n51 n53; do cp "$(dirname "$kernel")/dtbs/s5l8960x-$d.dtb" "$B/$d.dtb"; done; cp "$loader" "$B/m1n1.bin"
cat "$B/m1n1.bin" "$B/logo.bin" > "$B/m1n1-logo.bin"
echo "build/boot is ready"
