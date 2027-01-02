#!/usr/bin/env python3
"""Makes build/phone/: root.tgz, the small Debian the player runs in on the phone, and lib/, what the build links with.

Everything comes from Debian's own server and is checked against its package list.
"""
import hashlib, lzma, pathlib, re, shutil, subprocess, tarfile, urllib.request
from concurrent.futures import ThreadPoolExecutor

DEBIAN = "https://deb.debian.org/debian/"
WANTED = ["libxkbcommon0", "xkb-data", "libudev1", "libinput10", "libgbm1", "libstdc++6", "libfontconfig1", "libfreetype6", "libgcc-s1", "libc6", "alsa-utils",
          # Bluetooth headphones
          "bluez", "bluez-alsa-utils", "dbus-daemon",
          # to format Turnmere's own partition, see make-storage.sh
          "e2fsprogs"]
# only needed to install packages, not to run them
SKIP = {"debconf", "fonts-dejavu-core", "ttf-bitstream-vera", "fonts-freefont-ttf", "fonts-liberation", "dpkg", "install-info", "ucf", "sensible-utils",
        "udev", "default-dbus-system-bus", "dbus-system-bus", "init-system-helpers", "readline-common"}
# pkg-config name: library, version
LINKED = {"alsa": ("asound.so.2", "1.2.8"), "libudev": ("udev.so.1", "252"), "libinput": ("input.so.10", "1.22.1"),
          "xkbcommon": ("xkbcommon.so.0", "1.5.0"), "gbm": ("gbm.so.1", "22.3"), "fontconfig": ("fontconfig.so.1", "2.14.1")}
# the phone's buttons, which the player expects as F21 to F24: Home, Power, volume up and down
BUTTONS = {"XF86HomePage": "F21", "XF86PowerOff": "F22", "XF86AudioRaiseVolume": "F23", "XF86AudioLowerVolume": "F24"}

out = pathlib.Path(__file__).resolve().parent.parent / "build/phone"
root, debs, lib = out / "root", out / "debs", out / "lib"


def get(path):
    with urllib.request.urlopen(DEBIAN + path, timeout=60) as r:
        return r.read()


def choose():
    """The wanted packages and all they depend on."""
    packages, provides = {}, {}
    for text in lzma.decompress(get("dists/bookworm/main/binary-arm64/Packages.xz")).decode().split("\n\n"):
        f = dict(re.findall(r"^([A-Za-z0-9-]+): (.*)$", text, re.M))
        if "Package" in f:
            packages.setdefault(f["Package"], f)
            for p in f.get("Provides", "").split(","):
                provides.setdefault(p.strip().split(" ")[0], f["Package"])
    todo, chosen = list(WANTED), {}
    while todo:
        name = todo.pop()
        if name in SKIP or name in chosen:
            continue
        f = packages.get(name) or packages[provides[name]]
        if f["Package"] in chosen:
            continue
        chosen[f["Package"]] = f
        for d in (f.get("Depends", "") + "," + f.get("Pre-Depends", "")).split(","):
            first = re.split(r"[ (:]", d.strip().split("|")[0].strip())[0]
            if first:
                todo.append(first)
    return list(chosen.values())


def unpack(f):
    deb = debs / (f["Package"] + ".deb")
    if not deb.exists() or hashlib.sha256(deb.read_bytes()).hexdigest() != f["SHA256"]:
        data = get(f["Filename"])
        assert hashlib.sha256(data).hexdigest() == f["SHA256"], f["Package"] + " is damaged"
        deb.write_bytes(data)
    subprocess.run(["dpkg-deb", "-x", deb, root], check=True)


def main():
    shutil.rmtree(root, ignore_errors=True)
    for d in (root, debs, lib / "pc"):
        d.mkdir(parents=True, exist_ok=True)
    chosen = choose()
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(unpack, chosen))

    keys = root / "usr/share/X11/xkb/symbols/inet"
    text = keys.read_text()
    for key, symbol in BUTTONS.items():
        text = re.sub(rf"\b{key}\b", symbol, text)
    keys.write_text(text)

    for name, (file, version) in LINKED.items():
        short = file.split(".so")[0]
        found = next(p for d in ("usr/lib", "lib") for p in root.glob(f"{d}/aarch64-linux-gnu/lib{file}"))
        shutil.copy(found.resolve(), lib / f"lib{short}.so")
        (lib / f"pc/{name}.pc").write_text(f"Name: {name}\nDescription: {name}\nVersion: {version}\nLibs: -L${{pcfiledir}}/.. -l{short}\nCflags:\n")

    # Debian links this, its packages expect it
    (root / "var").mkdir(exist_ok=True)
    if not (root / "var/run").exists():
        (root / "var/run").symlink_to("../run")
    for d in ("app", "music", "tmp", "dev", "sys", "proc", "run", "etc"):
        (root / d).mkdir(exist_ok=True)
    (root / "etc/passwd").write_text("root:x:0:0:root:/tmp:/bin/sh\n")
    (root / "etc/group").write_text("root:x:0:\naudio:x:29:\nbluetooth:x:30:\n")
    # the name other devices see
    (root / "etc/bluetooth/main.conf").write_text("[General]\nName = Turnmere\n")
    # Bluetooth's programs talk over this bus. Only root runs here, and only root may use it
    (root / "etc/dbus-1/turnmere.conf").write_text("""<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>system</type>
  <listen>unix:path=/run/dbus/system_bus_socket</listen>
  <auth>EXTERNAL</auth>
  <policy context="default"><deny user="*"/><allow user="root"/><allow own="*"/><allow send_destination="*"/><allow receive_type="method_call"/><allow receive_type="method_return"/><allow receive_type="error"/><allow receive_type="signal"/></policy>
</busconfig>
""")
    keep = ("usr/share/doc", "usr/share/man", "usr/share/locale", "usr/share/sounds", "var", "usr/share/bug", "usr/share/lintian")
    with tarfile.open(out / "root.tgz", "w:gz") as tar:
        def small(info):
            info.uid = info.gid = 0
            path = info.name.removeprefix("./")
            # the licenses stay, the rest of the documentation does not
            return None if path.startswith(keep) and info.isfile() and not path.endswith("/copyright") else info
        tar.add(root, ".", filter=small)
    print(f"{len(chosen)} packages, {(out / 'root.tgz').stat().st_size >> 20} MB:", *sorted(f["Package"] for f in chosen))


main()
