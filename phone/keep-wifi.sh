#!/bin/sh
# Switching Wi-Fi off drops the phone's route; this asks for an address again once it is back. Run on the phone.
if [ "$1" = bound ] || [ "$1" = renew ]; then
    # called by udhcpc; the phone's own script leaves the route out the second time
    ip addr replace "$ip/${mask:-24}" dev "$interface"
    for r in $router; do ip route replace default via "$r" dev "$interface"; break; done
    for d in $dns; do echo "nameserver $d"; done > /etc/resolv.conf; cp /etc/resolv.conf /run/turnmere/etc/resolv.conf 2>/dev/null
    exit
fi
[ -n "$1" ] && exit 0
[ -f /run/keep-wifi.pid ] && kill "$(cat /run/keep-wifi.pid)" 2>/dev/null
echo $$ > /run/keep-wifi.pid
while sleep 3; do
    # the player joined another network, where the old address is wrong
    [ -f /run/wpa/renew ] && rm /run/wpa/renew && ip addr flush dev wlan0
    [ "$(cat /sys/class/net/wlan0/operstate)" = up ] && ! ip route | grep -q '^default.*wlan0' && udhcpc -i wlan0 -n -q -t 5 -s /run/keep-wifi.sh >/dev/null 2>&1
done
