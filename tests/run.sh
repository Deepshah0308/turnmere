#!/bin/sh
# Checks that the screens compile and the player rules hold. Runs every check, also after a failure.
cd "$(dirname "$0")/.." || exit 1
v="tools/slint-viewer --edition 1.19"; bad=0
out=$(mktemp --suffix=.png); log=$(mktemp); trap 'rm -f "$out" "$log"' EXIT
$v --check ui/main.slint >"$log" 2>&1 && echo "screens: PASS" || { grep -A5 '^error' "$log"; echo "screens: FAIL"; bad=1; }
for t in music shell; do
    $v --screenshot "$out" "tests/$t.slint" >"$log" 2>&1
    grep -E 'PASS|FAIL|^error:' "$log" | sed "s/^/$t: /"
    grep -q PASS "$log" || { echo "$t: FAIL"; bad=1; }
done
exit $bad
