#!/bin/bash
# Starts Linux on an iPhone 5S over the cable, into its memory only. iOS stays as it is and comes back with a restart.
# The computer sees the phone restart on USB and says out loud when to let go of Power.
S=$(mktemp -d); O=${ORCHARD:-$(command -v orchard || echo "$HOME/.local/bin/orchard")}; USB=${USB:-/sys/bus/usb/devices}; ST=${ST:-$S/status}
rm -f "$ST"; wait_ms=1500
mode() { local d; for d in "$USB"/*/idVendor; do [ "$(cat "$d" 2>/dev/null)" = 05ac ] && { cat "${d%idVendor}idProduct" 2>/dev/null; return; }; done; echo none; }
say() { [ -n "$QUIET" ] || { spd-say -C 2>/dev/null; spd-say -r 20 "$1" 2>/dev/null || pw-play /usr/share/sounds/freedesktop/stereo/bell.oga; } & }
big() { clear; printf '\n\n\e[%sm%*s\n   %-60s\n%*s\e[0m\n\n' "$1" 63 '' "$2" 63 ''; printf '   %s\n' "${@:3}"; }
now() { echo $(( ${EPOCHREALTIME/./} / 1000 )); }
try=0
while :; do
  while m=$(mode); [ "$m" = none ]; do sleep .05; done
  big '1;30;46' "HOLD POWER + HOME" "Keep holding both, also when the screen goes black." "The computer will say when to let go of Power." "" "(To stop: close this window.)"
  say "Hold power and home"
  while m=$(mode); [ "$m" != none ] && [ "$m" != 1227 ]; do sleep .03; done
  t=$(now); try=$((try + 1))
  if [ "$m" = none ]; then
    big '1;30;43' "KEEP HOLDING BOTH" "The phone is restarting."
    while [ $(( $(now) - t )) -lt $wait_ms ]; do sleep .02; done
    big '1;37;41' "LET GO OF POWER    (keep holding HOME)" "Do not move your Home thumb."
    say "Let go of power. Keep home."
    while m=$(mode); [ "$m" = none ] && [ $(( $(now) - t )) -lt 45000 ]; do sleep .05; done
  fi
  echo "try $try wait=$wait_ms result=$m after=$(( $(now) - t ))" >> "$ST"
  case $m in
    1227) big '1;30;42' "GOT IT! Let go of everything." "Starting Linux..."; say "Got it. Let go of everything."
      [ -n "$DRY" ] && exit 0
      sleep 2; busy=; [ -n "$again" ] && busy=--busy-cpu
      "$O" run hardware-check --device "${DEVICE:-n53}" --wait 20 $busy; r=$?; echo "try $try run=$r $busy" >> "$ST"
      [ $r = 0 ] && break
      again=1; echo; read -rp "   Linux did not start this time. Press Enter to try again. ";;
    1281) wait_ms=$(( wait_ms < 4500 ? wait_ms + 500 : 4500 )); big '1;30;47' "Cable picture: a bit too early" "Next time the computer waits longer. Get ready."; say "Almost. Once more."; sleep ${PAUSE:-5};;
    *) wait_ms=$(( wait_ms > 1000 ? wait_ms - 500 : 1000 )); big '1;30;47' "iOS is starting: a bit too late, or Home slipped" "Next time the computer speaks sooner." "Wait until the phone shows its lock screen."; say "Not yet. Once more."; sleep ${PAUSE:-12};;
  esac
done
echo "done" >> "$ST"; echo; echo "   Linux is running. Next: phone/join-wifi.sh and phone/install.sh"
