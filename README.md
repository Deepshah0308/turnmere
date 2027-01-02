# Turnmere: bring an old iPhone 5S back from the grave

A custom OS setup that turns an old iPhone 5S into a music player with a click wheel. See the [web page](https://deepshah0308.github.io/turnmere/) for a quick look, and [how it was made](https://deepshah0308.github.io/turnmere/blog.html).

![Home, control center, Jellyfin, songs, now playing and the lock screen](docs/screens.png)

Turnmere is a music player for the iPhone 5S, written in Rust with [Slint](https://slint.dev). It runs on [Orchard Linux](https://github.com/OrchardLinux/orchard), which starts from your computer over the cable. It plays the songs on your [Jellyfin](https://jellyfin.org) server and songs you copy to the phone.

**iOS stays.** At first everything runs in the phone's memory: hold Power and Home until the phone restarts, and iOS is back as it was. If you like it, you can give Turnmere its own part of the storage, next to iOS.

## Before you start

This is an early version. It is fun to use, but not a finished product:

- **Starting it always needs a computer and the cable.** Nobody can change that: the phone only accepts another system through the cable. Once it runs, you can unplug it.
- **In memory, nothing stays after a restart.** Then you join the Wi-Fi, sign in to Jellyfin, pair your headphones and copy your songs again. The [lasting install](#keep-it-on-the-phone) changes that. It is **new, and tested on one phone** (16 GB, iOS 12.4.8): songs, settings and Wi-Fi stayed, and Restart in Settings came back without the computer. After the phone was fully off, it still needs the computer and the cable.
- **It cannot switch the phone off.** Linux has no way to do that on the iPhone 5S. Restart into iOS and switch it off there.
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
- Add songs from the browser of any computer or phone in your Wi-Fi
- Jellyfin: sign in on the phone, songs start while they are still loading
- Save albums from Jellyfin on the phone, to play them without Wi-Fi
- Favourites: a heart on what plays. Jellyfin gets it too
- Internet radio, without an account, with a page for Hindi and Bollywood stations
- An alarm that wakes you with your songs, an album or a station
- MP3, FLAC, OGG, M4A (AAC and Apple Lossless) and WAV. Jellyfin converts anything else to MP3
- Lock screen with playback buttons, control center, light and dark theme
- Sleep timer, timer, stopwatch, a charging clock and a flashlight
- Wakes with Home, Power, a tap, when you pick it up, or with the charger. Swipe up to open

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

## Add music from a browser

On the phone, open Settings, System, Storage, and turn on Add music. Open the address it shows in a browser in the same Wi-Fi, and type the code. Drop songs or a folder with albums on the page. You can delete songs there too.

It only runs while the switch is on, and each time has a new code. The connection is not encrypted, so use it in your own Wi-Fi, not in a café.

## Keep it on the phone

This gives Turnmere its own part of the storage, so that songs, settings, sign-in and headphones stay. iOS stays too, with less space.

**This step is new and can go wrong.** In the worst case you have to restore the phone with iTunes or Finder, which erases it. Make a full backup of iOS first, and keep a copy on a second disk.

1. Keep what is on the phone now, if Turnmere is running: `phone/save.sh`
2. In iOS, open Settings, General, Date & Time, and check that the date is right. With a wrong clock Orchard takes the next step for stuck and restarts the phone in the middle of it.
3. Make iOS smaller. The script looks at how full your phone is and recommends a size. `look` changes nothing, and a number of GB at the end overrules it. The tool behind it is Orchard's, and is marked as experimental.

   ```sh
   phone/make-room.sh look
   phone/make-room.sh
   ```

   | iPhone 5S | Recommended, if iOS has room | MP3 songs (320 kbit/s) | FLAC songs |
   | --- | --- | --- | --- |
   | 16 GB | 6 GB | about 550 | about 200 |
   | 32 GB | 16 GB | about 1600 | about 550 |
   | 64 GB | 32 GB | about 3250 | about 1100 |

   This needs Orchard 0.4.86 or later (`orchard update`). When it asks which iOS is on the phone, choose 12 to 14. It may ask to remove a system snapshot: iOS 12 cannot become smaller with it, and only a full restore brings it back. On our 16 GB iPhone 5S with iOS 12.4.8, making room for 6 GB took two and a half minutes. Other sizes are not tested.

   If the phone only goes back to iOS, nothing was changed, and you can try again. Start iOS once and check that it works.
4. Start Linux with `phone/start-linux.sh`. Then see how much space there is, and install:

   ```sh
   phone/install-lasting.sh look
   phone/install-lasting.sh
   ```

From then on `phone/start-linux.sh` is all you need after the phone was off. iOS's part is locked while Turnmere runs. Only the part with the name Turnmere is written to.

## Alarm and radio

- The alarm is in Clock. It sounds from the phone itself, also when headphones are connected, and gets louder in a minute. If the music you chose does not play within 12 seconds, a tone does. Power or a volume button snoozes, Home stops it.
- The alarm only works while the phone is on and runs Turnmere. Leave it on its charger, and try it once before you rely on it.
- The stations come from the free list of [radio-browser.info](https://www.radio-browser.info). The player plays MP3 and AAC stations, also those that come in pieces (HLS), such as All India Radio. It does not play AAC+.
- The flashlight is in the control center and on the lock screen. It is the light beside the camera, and so far only works on the iPhone 5S with the board n53; `torch.rs` says how.

## Jellyfin

On the phone, open Settings, Jellyfin. Type the address of your server, your user name and your password.

- To play an album without Wi-Fi, open it and tap the arrow at the top right. With the click wheel it is the last line of the album. All songs at once: Settings, Jellyfin, Songs on this phone. The same page removes them again.
- Songs are saved the way your server has them. A FLAC song takes about 30 MB, an MP3 about 8 MB. `phone/save.sh` leaves them out of the backup.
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
| `src/` | The program around it: `main.rs` sound and time, `library.rs` songs, `jellyfin.rs` and `server.rs` the server, `wifi.rs` and `bluetooth.rs` the radios, `share.rs` and `share.html` adding music from a browser, `keep.rs` saved songs, `loved.rs` favourites, `radio.rs` and `pieces.rs` stations, `alarm.rs`, `torch.rs` and `raise.rs` what they say |
| `docs/` | The web page |
| `phone/` | Scripts for the phone. `begin.sh` runs there first, `start-player.sh` after it |
| `tools/` | The builds. `make-boot.sh` makes what the phone starts with, and the logo |
| `tests/` | `run.sh` checks the rules of the screens, `gallery.py` draws every screen in both themes, `storage.sh` tries the partition script on files |

```sh
. tools/env.sh
cargo test                      # add -- --ignored to also try Jellyfin's public demo server
tests/run.sh
tests/storage.sh
python3 phone/storage-advice.py test
tests/gallery.py build/gallery
```

The builds use two processor cores, so your computer stays usable.

Good next steps: trying the lasting install, and speaker protection.

## License

GNU GPL 3 or later, see [LICENSE](LICENSE). Fonts and other parts: [NOTICE.md](NOTICE.md).
