#!/bin/sh
# Copies what is yours from the phone to backup/phone.tgz on this computer: songs, settings, sign-in, Wi-Fi and paired headphones.
# Songs saved from Jellyfin are left out: the phone can fetch them again. install-lasting.sh puts it back. Keep the file private: with the sign-in in it, others could use your music server.
set -e
cd "$(dirname "$0")/.."
O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}
umask 077; mkdir -p backup; new=backup/phone.new
"$O" exec -- sh -c 'cd /run/turnmere && { [ -f etc/wpa.conf ] || { [ -f /run/wpa.conf ] && (umask 077; cat /run/wpa.conf > etc/wpa.conf); }; } ; set --; for f in music/* music/.[!.]*; do [ "$f" = music/.jellyfin ] || [ ! -e "$f" ] || set -- "$@" "$f"; done; tar czf - "$@" var/lib/bluetooth $(ls etc/wpa.conf 2>/dev/null)' > "$new"
gzip -t "$new" && tar tzf "$new" >/dev/null
mv "$new" backup/phone.tgz
echo "saved: $(tar tzf backup/phone.tgz | grep -c '^music/.*[^/]$') files of music and settings, $(du -h backup/phone.tgz | cut -f1)"
