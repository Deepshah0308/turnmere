# What is in here, and whose it is

Turnmere itself is free software under the GNU General Public License, version 3 or later, see [LICENSE](LICENSE).

| Part | License |
| --- | --- |
| [Slint](https://slint.dev), the toolkit that draws the screens | used under the GNU GPL 3 |
| DM Sans, `ui/fonts` | SIL Open Font License 1.1, `ui/fonts/DMSans-OFL.txt` |
| `phone/a7-wifi-start`, from [Orchard Linux](https://github.com/OrchardLinux/orchard), changed: it looks for the radio ten times a second | GNU GPL 2 or later |
| The Rust packages in `Cargo.lock` (rodio, symphonia, lofty, ureq, rustls and others) | MIT, Apache 2.0, MPL 2.0 and similar |

Not in this repository, but fetched by the scripts: packages from Debian 12 for the phone, each with its own license under `usr/share/doc` in `build/phone/root.tgz`. If you pass that file or a built player on to others, their licenses apply to you too.

iPhone and iOS are trademarks of Apple Inc. Jellyfin is a trademark of the Jellyfin project. This project belongs to neither of them.
