#!/usr/bin/env python3
"""Reads the start of iOS's storage and says how much of it Turnmere can have. Used by make-room.sh.
   storage-advice.py DISK-BYTES [WANTED-GB] < first 40 MB of iOS's partition.   storage-advice.py test   checks itself"""
import struct, sys

KEEP = 3.5  # GB that stay free for iOS, or it gets slow and may refuse to become smaller
OWN = 0.4   # GB for Turnmere itself


def free(data):
    """GB free in an APFS container: its newest "space manager" says so."""
    newest = (-1, 0)
    for at in range(0, len(data) - 4095, 4096):
        _, step, kind = struct.unpack_from("<QQI", data, at + 8)
        if kind & 0xFFFF == 5 and struct.unpack_from("<I", data, at + 32)[0] == 4096:
            newest = max(newest, (step, struct.unpack_from("<Q", data, at + 72)[0] * 4096 / 1e9))
    if newest[0] < 0:
        raise SystemExit("cannot read how full iOS is")
    return newest[1]


def most(room):
    return max(0, int(room - KEEP))


def advice(disk, room):
    """Whole GB: what iOS can spare, and at most half of the phone."""
    return min(most(room), int(disk / 2))


def songs(gb):
    return f"about {int((gb - OWN) * 1000 / 9.6) // 50 * 50} MP3 songs (320 kbit/s) or {int((gb - OWN) * 1000 / 28) // 10 * 10} FLAC songs"


def main():
    if sys.argv[1] == "test":
        block = struct.pack("<QQQII", 0, 0, 7, 0x80000005, 0) + struct.pack("<I", 4096)
        block = block.ljust(72, b"\0") + struct.pack("<Q", 2_392_578)
        assert abs(free(bytes(4096) + block.ljust(4096, b"\0")) - 9.8) < 0.01
        assert [advice(d, r) for d, r in ((16, 9.8), (16, 3), (32, 25), (64, 20))] == [6, 0, 16, 16]
        return print("advice: PASS")
    disk, room = int(sys.argv[1]) / 1e9, free(sys.stdin.buffer.read())
    best = advice(disk, room)
    print(f"This phone: {disk:.0f} GB, {room:.1f} GB free in iOS", file=sys.stderr)
    if best < 2:
        raise SystemExit(f"Turnmere needs 2 GB and iOS should keep {KEEP} GB free. Delete some apps or photos in iOS first")
    print(f"Recommended for Turnmere: {best} GB, {songs(best)}", file=sys.stderr)
    want = int(sys.argv[2]) if len(sys.argv) > 2 else best
    if not 2 <= want <= most(room):
        raise SystemExit(f"{want} GB does not work here: choose 2 to {most(room)}")
    if want != best:
        print(f"You chose: {want} GB, {songs(want)}", file=sys.stderr)
    print(want)


main()
