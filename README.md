# Turnmere: bring an old iPhone 5S back from the grave

A custom OS setup that turns an old iPhone 5S into a music player with a click wheel. See the [web page](https://deepshah0308.github.io/turnmere/) for a quick look.

![Home, control center, Jellyfin, songs, now playing and the lock screen](docs/screens.png)

Turnmere is a music player for the iPhone 5S, written in Rust with [Slint](https://slint.dev). It runs on [Orchard Linux](https://github.com/OrchardLinux/orchard), which starts from your computer over the cable. It plays the songs on your [Jellyfin](https://jellyfin.org) server and songs you copy to the phone.

**iOS is not touched.** Everything runs in the phone's memory. Hold Power and Home until the phone restarts, and iOS is back as it was.

## Before you start

This is an early version. It is fun to use, but not a finished product:

- **Nothing stays after a restart.** You need a computer and the cable to start it again, and then you join the Wi-Fi, sign in to Jellyfin, pair your headphones and copy your songs again.
- **Watch the volume.** iOS protects the small speaker from too much sound, Linux does not. The player stays 6 dB below the loudest level. That is a guess, not a measured limit.
- **Bluetooth sound is new.** It was tried with one pair of headphones (Powerbeats Pro) and with a laptop that acts as a speaker.
- **Not tried yet:** wired headphones, and how long the battery lasts.
- **Not available:** camera, Touch ID, vibration, phone calls.
- It was tried on one phone, model A1530, from one computer with Linux Mint.

Restarting into another system uses a known weakness in the phone's start-up code (checkm8). Use it on a phone that is yours, make a backup first, and know that you do this at your own risk.

## What it does

- Songs, albums, artists and search, with a click wheel you turn with your thumb, or with a player that uses the whole screen (Settings, Music, Player style)
- A first start like on a new phone: theme, Wi-Fi, player, Jellyfin and headphones
- Bluetooth headphones and speakers, with one volume for the phone and the headphones, and their own volume apart from the speaker's. When they disconnect, the music stops
- Shuffle and repeat
- Jellyfin: sign in on the phone, songs start while they are still loading
- MP3, FLAC, OGG, M4A (AAC and Apple Lossless) and WAV. Jellyfin converts anything else to MP3
- Lock screen with playback buttons, control center, light and dark theme
- Sleep timer, timer, stopwatch and a charging clock

## Try it on your computer

You need 64-bit Linux. On Debian, Ubuntu or Mint:

```sh
sudo apt install curl pkg-config build-essential libasound2-dev libudev-dev libinput-dev libxkbcommon-dev libgbm-dev libfontconfig-dev
./setup.sh
./preview.sh ~/Music
```

`setup.sh` puts the compiler and a test program into `tools/` and changes nothing else. In the preview, H is the Home button, N is holding Home, and L is Power.

## Put it on the phone

You need an iPhone 5S, a USB-A to Lightning cable, and [Orchard Linux](https://github.com/OrchardLinux/orchard) installed on your computer, including its USB permissions.

1. Build the player. The first time takes a while.

   ```sh
   ./setup.sh --phone
   tools/build-phone.sh
   ```

2. Start Linux on the phone. The script tells you, also out loud, when to hold and when to let go of the buttons. It can take a few tries.

   ```sh
   phone/start-linux.sh
   ```

   This is for the models A1457, A1518, A1528 and A1530. For A1453 and A1533, which were not tried, use `DEVICE=n51 phone/start-linux.sh`.

3. Start the player. The music folder is optional.

   ```sh
   phone/install.sh ~/Music/some-songs
   ```

   The phone then asks for your Wi-Fi, your Jellyfin server and your headphones. You can also join the Wi-Fi from the computer, with `phone/join-wifi.sh`. Networks with a password (WPA2) and open ones work, company networks and WPA3-only ones do not.

To update the player later, build it again and run `phone/install.sh`. If a new version stops right away, the one before it comes back.

## Jellyfin

On the phone, open Settings, Jellyfin. Type the address of your server, your user name and your password.

- The player asks Jellyfin for all music your user may see. It does not matter where the server keeps the files.
- Without `http://` or `https://` in front, the player uses https. Type `http://` yourself for a server without it, and only in your own network, because then anyone in between can read your password.
- Your password is not saved. The phone keeps a key from the server, and Sign out deletes it on both sides.
- Servers with a self-signed certificate do not work.
- "This server has no music yet": in Jellyfin, check that a library of the type Music points to your songs, and scan it (Dashboard, Libraries).

## Bluetooth headphones

Turn on pairing mode on the headphones. On the phone, open Settings, Bluetooth, and tap their name. The music moves over by itself. To hear the phone again, tap Speaker in Music.

## Buttons

| Button | What it does |
| --- | --- |
| Turn the wheel | Moves through lists; on Now playing it changes the volume |
| Center | Selects; on Now playing it starts moving through the song |
| MENU | Goes back; hold it for the control center |
| Home | Opens the home screen, and the music goes on; hold it for Now playing |
| Power | Locks, and turns the screen off |
| Pull down from the top | Opens the control center |
| Slide on the space key | Moves the cursor |

## For developers

| Folder | What is in it |
| --- | --- |
| `ui/` | The screens. `store.slint` knows what plays and where you are, `main.slint` draws it |
| `src/` | The program around it: `main.rs` sound and time, `library.rs` songs, `jellyfin.rs` and `server.rs` the server, `wifi.rs` and `bluetooth.rs` the radios |
| `docs/` | The web page |
| `phone/` | Scripts for the phone |
| `tests/` | `run.sh` checks the rules of the screens, `gallery.py` draws every screen in both themes |

```sh
. tools/env.sh
cargo test                      # add -- --ignored to also try Jellyfin's public demo server
tests/run.sh
tests/gallery.py build/gallery
```

The builds use two processor cores, so your computer stays usable.

Good next steps: keeping the sign-in after a restart, and speaker protection.

## License

GNU GPL 3 or later, see [LICENSE](LICENSE). Fonts and other parts: [NOTICE.md](NOTICE.md).
