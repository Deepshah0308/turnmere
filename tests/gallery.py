#!/usr/bin/env python3
"""Draws every screen, dark and light, with invented songs: tests/gallery.py FOLDER
Look at FOLDER/all-dark.png and FOLDER/all-light.png after changing a screen. FOLDER/readme.png is docs/screens.png."""
import os, pathlib, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

here = pathlib.Path(__file__).resolve().parent
out = pathlib.Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
tide, marigold, river, bus = (f'@image-url("{here}/art/{n}.svg")' for n in ("low-tide", "marigold", "glass-river", "night-bus-home"))

NEAR = """Deck.wifi-name = "Home"; Deck.networks = [{ name: "Home", bars: 3, lock: 1, known: true, joined: true }, { name: "Harbour Cafe", bars: 2, lock: 1 },
 { name: "Library", bars: 1, lock: 0 }, { name: "Office", bars: 3, lock: 2 }, { name: "A network with a really long name indeed", bars: 2, lock: 1, known: true }];"""
TOUCH = "Options.chosen[Options.style] = 1; "
# names as real headphones have them: the longer ones have to fit too
EARS = """Deck.outputs = [{ name: "This phone", line: "M3 17V4Q3 2 5 2H15Q17 2 17 4V17Q17 19 15 19H5Q3 19 3 17ZM8 16H12" }, { name: "Powerbeats Pro", line: "M3 13V10A7 7 0 0 1 17 10V13M3 12H6V18H4Q3 18 3 17ZM17 12H14V18H16Q17 18 17 17Z" }, { name: "A headset with a really long product name", line: "M3 13V10A7 7 0 0 1 17 10V13M3 12H6V18H4Q3 18 3 17ZM17 12H14V18H16Q17 18 17 17Z" }]; """
AIR = 'Deck.stations = [{ name: "Harbour FM", detail: "Norway · jazz", loved: true }, { name: "A station with a really long name indeed", detail: "A country with a long name · experimental" }, { name: "Night Line", detail: "Ireland · talk" }]; Deck.own-stations = 1; Deck.on-air = { name: "Harbour FM", artist: "Norway · jazz", top: #204050, bottom: #10141c, accent: #80e4ce }; '
ROOM = 'Deck.room-free = "2.9 GB"; Deck.room-total = "4.1 GB"; Deck.room-used = 0.3; Deck.songs-size = "212 songs, 1.1 GB"; '
# name: page, what it is about, anything else to set
screens = {
    "home": ("home", 0, ""), "home-empty": ("home", 0, "Deck.current = -1;"),
    "lock": ("lock", 0, ""), "lock-empty": ("lock", 0, "Deck.current = -1;"),
    "center": ("quick", 0, "Deck.sleep-left = 900;"), "center-empty": ("quick", 0, "Deck.current = -1; Deck.wifi = 0; Deck.bluetooth = -1;"),
    "settings": ("settings", 0, ""), "display": ("category", 3, ""), "music-settings": ("category", 4, ""), "system": ("category", 7, ""), "wheel": ("category", 8, ""),
    "wifi": ("wifi", 0, NEAR), "wifi-off": ("wifi", 0, "Deck.wifi = 0;"), "wifi-search": ("wifi", 0, ""),
    "password": ("password", 0, 'Deck.wanted = "Harbour Cafe"; Deck.wifi-word = "abcdefgh"; Deck.field = 3; Deck.radio-text = "Could not join. Is the password right?";'),
    "bluetooth": ("bluetooth", 0, 'Deck.devices = [{ name: "Studio headphones", address: "1", paired: true, connected: true }, { name: "Kitchen speaker", address: "2", paired: true }, { name: "A headset with a really long product name", address: "3" }]; Deck.busy = "3";'),
    "bluetooth-search": ("bluetooth", 0, ""),
    **{f"setup-{i}": ("welcome", 0, f"Deck.setup = true; Deck.setup-step = {i};" + (" Deck.wifi = 1;" if i == 2 else "")) for i in range(7)},
    "setup-joined": ("welcome", 0, 'Deck.setup = true; Deck.setup-step = 2; Deck.wifi-name = "Harbour Cafe";'),
    "storage": ("storage", 0, ROOM + "Deck.lasting = true;"), "storage-shared": ("storage", 0, ROOM + 'Deck.share-at = "http://192.168.100.100:8080"; Deck.share-code = "482913";'), "storage-no-wifi": ("storage", 0, ROOM + "Deck.wifi = 0;"),
    "restart": ("note", "Options.restart", "Deck.lasting = true; Deck.returns = true;"), "restart-ios": ("note", "Options.restart", ""), "power-off": ("note", "Options.off", ""), "leaving": ("home", 0, "Deck.leaving = true;"),
    "choice": ("choice", "Options.timeout", ""), "note": ("note", "Options.reset", ""), "about": ("note", 12, ""), "speakers": ("speakers", 0, ""), "speakers-long": ("speakers", 0, EARS + "Deck.output = 2;"), "settings-ears": ("settings", 0, EARS + "Deck.output = 2; " + NEAR),
    "touch-music-ears": ("music", 0, TOUCH + EARS + "Deck.output = 1;"), "touch-music-long": ("music", 0, TOUCH + EARS + "Deck.output = 2;"),
    "server": ("server", 0, 'Deck.server = "music.example.org"; Deck.user = "ann"; Deck.secret = "abcdefgh"; Deck.field = 2;'),
    "server-wrong": ("server", 0, 'Deck.server = "https://a-very-long-address.example.org/jellyfin"; Deck.user = "ann"; Deck.layer = 2; Deck.server-text = "Wrong user name or password";'),
    "server-in": ("server", 0, 'Deck.server-state = 2; Deck.server-text = "Signed in to music.example.org as ann.\\n\\n412 songs.";'),
    "clocks": ("clocks", 0, ""), "minutes": ("minutes", 0, ""), "timer": ("timer", 0, "Deck.timer-on = true; Deck.timer-left = 287;"),
    "stopwatch": ("stopwatch", 0, "Deck.watch-time = 4125;"), "elapsed": ("elapsed", 0, ""), "clock": ("clock", 0, "Deck.charging = true;"),
    "music": ("music", 0, ""), "songs": ("songs", 0, ""), "songs-empty": ("songs", 0, "Deck.songs = []; Deck.by-title = []; Deck.current = -1;"),
    "albums": ("albums", 0, ""), "album": ("album", 0, ""), "artists": ("artists", 0, ""), "artist": ("artist", 0, ""),
    "search": ("search", 0, 'Deck.query = "tide"; Deck.found = [1, 0];'), "search-empty": ("search", 0, ""),
    "now": ("now", 0, ""), "now-long": ("now", 0, "Deck.current = 3;"), "now-empty": ("now", 0, "Deck.current = -1; Deck.playing = false; Deck.position = 0;"),
    **{f"touch-{p}": (p, 0, TOUCH) for p in ("music", "songs", "albums", "album", "artists", "artist", "now")},
    **{n: ("keep", 0, TOUCH + ROOM + f"Deck.keeps = [{{ total: 3, saved: {s}, waiting: {w} }}];" + m) for n, s, w, m in (("keep", 0, 0, ""), ("keep-busy", 1, 2, "Deck.keep-trouble = \"Can't reach the server. Trying again…\";"), ("keep-part", 1, 0, 'Deck.keep-trouble = "There is not enough room on the phone.";'), ("keep-done", 3, 0, ""))},
    "album-keep": ("album", 0, "Deck.keeps = [{ total: 3, saved: 1 }]; Deck.rows[13] = 4;"), "touch-album-keep": ("album", 0, TOUCH + "Deck.keeps = [{ total: 3 }];"), "touch-album-kept": ("album", 0, TOUCH + "Deck.keeps = [{ total: 3, saved: 3 }];"),
    "server-keep": ("server", 0, 'Deck.keep-all = { total: 412, saved: 30 }; Deck.server-state = 2; Deck.server-text = "Signed in to music.example.org as ann.\\n\\n412 songs.";'),
    "radio": ("radio", 0, AIR), "radio-empty": ("radio", 0, 'Deck.radio-note = "Looking for stations…";'), "tune": ("tune", 0, AIR + 'Deck.tune-query = "jazz"; Deck.found-stations = Deck.stations;'), "tune-none": ("tune", 0, 'Deck.tune-query = "qwx"; Deck.radio-note = "Can\'t reach the list of stations. Is the Wi-Fi on?";'),
    "touch-live": ("now", 0, TOUCH + AIR + "Deck.live = true; Deck.loved-now = true;"), "now-live": ("now", 0, AIR + "Deck.live = true;"), "now-loved": ("now", 0, "Deck.loved-now = true;"),
    "loved": ("loved", 0, "Deck.loved = [0, 4, 5];"), "touch-loved": ("loved", 0, TOUCH + "Deck.loved = [0, 4, 5];"), "touch-loved-empty": ("loved", 0, TOUCH),
    "alarm": ("alarm", 0, 'Deck.alarm-on = true; Deck.alarm-days = 1; Deck.alarm-name = "An album with a really long name";'), "alarm-off": ("alarm", 0, "Deck.charging = true;"), "wake": ("wake", 0, AIR + "Deck.loved = [0, 4];"), "lock-alarm": ("lock", 0, "Deck.alarm-on = true;"),
    "ringing": ("home", 0, "Deck.ringing = true;"), "lock-light": ("lock", 0, "Deck.torch = true; Deck.lamp = true; Deck.alarm-on = true;"), "center-light": ("quick", 0, "Deck.torch = true;"), "hindi": ("hindi", 0, AIR + "Deck.found-stations = Deck.stations;"), "hindi-empty": ("hindi", 0, 'Deck.radio-note = "Looking for stations…";'),
    "games": ("games", 0, ""), "brick": ("game", 0, ""), "snake": ("game", 1, ""),
    "touch-songs-empty": ("songs", 0, TOUCH + "Deck.songs = []; Deck.by-title = []; Deck.current = -1;"),
    "touch-now-ears": ("now", 0, TOUCH + 'Deck.outputs = [{ name: "This phone" }, { name: "Studio headphones" }]; Deck.output = 1; Deck.volume = 70;'),
    "touch-now-long": ("now", 0, TOUCH + "Deck.current = 3;"),
}
wheel = ("music", "songs", "albums", "album", "artists", "artist", "now", "search", "loved")
songs = """
 Deck.albums = [{ name: "Low Tide", artist: "The Marlows", cover: %s, songs: [0, 1, 2], top: #204050, bottom: #10141c, accent: #80e4ce },
  { name: "An album with a really long name", artist: "Somebody and the Long Names Orchestra", cover: %s, songs: [3], top: #503820, bottom: #1c1410, accent: #ffd080 },
  { name: "Glass River", artist: "Ana Reyes", cover: %s, songs: [4], top: #204050, bottom: #10141c, accent: #80e4ce },
  { name: "Night Bus Home", artist: "Kid Transit", cover: %s, songs: [5], top: #302050, bottom: #10101c, accent: #b0a0ff }];
 Deck.songs = [{ title: "Harbour Light", artist: "The Marlows", album: 0, seconds: 215 }, { title: "Low Tide", artist: "The Marlows", album: 0, seconds: 180 }, { title: "Salt", artist: "The Marlows", album: 0, seconds: 180 },
  { title: "The song with a title that goes on and on", artist: "Somebody and the Long Names Orchestra", album: 1, seconds: 3725 }, { title: "Glass River", artist: "Ana Reyes", album: 2, seconds: 200 }, { title: "Night Bus", artist: "Kid Transit", album: 3, seconds: 200 }];
 Deck.artists = [{ name: "Ana Reyes", detail: "1 song", cover: %s, songs: [4] }, { name: "The Marlows", detail: "3 songs", cover: %s, songs: [0, 1, 2] }];
 Deck.by-title = [4, 0, 1, 5, 2, 3]; Deck.battery = 87; Deck.wifi = 2; Deck.bluetooth = 1; Deck.current = 0; Deck.playing = true; Deck.position = 64;""" % (tide, marigold, river, bus, river, tide)


def draw(job):
    name, light = job
    page, subject, more = screens[name]
    step = 0 if page == "home" else 13 if page in wheel else 2
    file = out / f"{name}-{light}.slint"
    file.write_text(f"""import {{ Turnmere, Deck, Options }} from "{here.parent}/ui/main.slint";
import {{ Page }} from "{here.parent}/ui/store.slint";
export component Shot inherits Turnmere {{ init => {{
 Options.chosen[Options.theme] = {light}; Options.chosen[Options.format] = {light}; Deck.half-text = "{'AM' if light else ''}";{songs}
 Deck.trail[{step}] = Page.{page}; Deck.subjects[{step}] = {subject}; Deck.rows[{step}] = {int(page in wheel)}; Deck.depth = {step}; {more}
}} }}""")
    r = subprocess.run([here.parent / "tools/slint-viewer", "--edition", "1.19", "--screenshot", file.with_suffix(".png"), file],
                       capture_output=True, text=True, timeout=60, env={"SLINT_SCALE_FACTOR": "1", **os.environ})
    assert file.with_suffix(".png").exists() and "\nerror" not in r.stderr, name + "\n" + r.stderr
    file.unlink()


def join(names, across, to):
    """Puts pictures side by side, with a small gap. Needs ffmpeg."""
    command = ["ffmpeg", "-v", "error", "-y"]
    for n in names:
        command += ["-i", out / f"{n}.png"]
    places = "|".join(f"{i % across * 336}_{i // across * 584}" for i in range(len(names)))
    subprocess.run(command + ["-filter_complex", f"xstack=inputs={len(names)}:layout={places}:fill=0x8899aa", "-frames:v", "1", to], check=True)


with ThreadPoolExecutor(3) as pool:
    list(pool.map(draw, [(n, light) for n in screens for light in (0, 1)]))
for light, theme in enumerate(("dark", "light")):
    join([f"{n}-{light}" for n in screens], 9, out / f"all-{theme}.png")
join([f"{n}-0" for n in ("home", "center", "server", "songs", "now", "lock")], 6, out / "readme.png")
print("drawn:", len(screens) * 2)
