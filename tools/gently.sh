#!/bin/sh
# Runs a command on at most 2 processor cores and at low priority, so the computer stays cool and usable
if systemd-run --user --scope --quiet true 2>/dev/null; then exec systemd-run --user --scope --quiet -p CPUQuota=200% -p MemoryHigh=4G nice -n 19 "$@"; fi
exec nice -n 19 "$@"
