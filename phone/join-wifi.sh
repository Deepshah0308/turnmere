#!/bin/sh
# Lets the phone join a Wi-Fi network (WPA2 with a password). Asks for the name and the password.
# Only a key made from the password goes to the phone, and only into its memory.
set -e
cd "$(dirname "$0")/.."
O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}
umask 077; conf=$(mktemp); trap 'rm -f "$conf"; stty echo 2>/dev/null || true' EXIT
printf 'Wi-Fi name: '; IFS= read -r name
printf 'Password: '; stty -echo; IFS= read -r word; stty echo; echo
NAME=$name WORD=$word python3 -I - > "$conf" <<'P'
import hashlib, os
name, word = os.environ["NAME"].encode(), os.environ["WORD"].encode()
assert 8 <= len(word) <= 63, "a Wi-Fi password has 8 to 63 letters"
key = hashlib.pbkdf2_hmac("sha1", word, name, 4096, 32).hex()
print(f"ctrl_interface=/run/wpa\nnetwork={{\n ssid={name.hex()}\n psk={key}\n scan_ssid=1\n}}")
P
"$O" push "$conf" /run/wpa.conf >/dev/null
"$O" push phone/a7-wifi-start /run/a7wifi
"$O" push phone/keep-wifi.sh /run/keep-wifi.sh
"$O" exec -- sh -c '
    chmod 600 /run/wpa.conf; chmod +x /run/keep-wifi.sh
    [ -d /sys/class/net/wlan0 ] || sh /run/a7wifi || exit 1
    for i in $(seq 20); do [ -d /sys/class/net/wlan0 ] && break; sleep 1; done
    killall wpa_supplicant 2>/dev/null; sleep 1
    wpa_supplicant -B -i wlan0 -c /run/wpa.conf >/run/wpa.log 2>&1
    for i in $(seq 30); do [ "$(cat /sys/class/net/wlan0/operstate)" = up ] && break; sleep 1; done
    udhcpc -i wlan0 -n -q -t 5 -s /run/keep-wifi.sh >/dev/null 2>&1 && echo "the phone is on Wi-Fi" || { echo "could not join"; exit 1; }'
