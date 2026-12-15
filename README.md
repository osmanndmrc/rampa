<p align="center">
  <img src="docs/images/hero-en.jpg" alt="Rampa on a laptop: a full-screen grid of apps and folders">
</p>

<p align="center">
  <b>English</b> · <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B-1c2b78?logo=apple" alt="macOS 13 or later">
  <img src="https://img.shields.io/badge/Apple%20Silicon%20%2B%20Intel-universal-1c2b78" alt="Universal: Apple Silicon and Intel">
  <img src="https://img.shields.io/badge/Rust-100%25-f97427?logo=rust" alt="Written in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-1c2b78" alt="MIT license"></a>
  <a href="https://buymeacoffee.com/osmanndmrc"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-FFDD00?logo=buymeacoffee&logoColor=black" alt="Buy me a coffee"></a>
</p>

# Rampa

Rampa brings back the classic Launchpad that macOS 26 Tahoe removed: a full-screen, blurred grid of your apps, with pages, folders and search. "Rampa" is Turkish for ramp.

It is written entirely in Rust and talks to AppKit and Core Animation directly. There is no Swift, no Electron and no web view. The app is about 3 MB per architecture, and the disk image with both the Apple Silicon and the Intel build is 2.6 MB (version 0.1.0).

| Folders | Search | Settings |
|:---:|:---:|:---:|
| <img src="docs/images/folder-en.jpg" alt="An open folder with twelve apps"> | <img src="docs/images/search-en.jpg" alt="Search results for “ma”"> | <img src="docs/images/settings-en.jpg" alt="The settings window"> |

<sub>The interface is rendered by Rampa itself, shown on an illustrative wallpaper.</sub>

## Features

- Pages of apps that you turn with a trackpad swipe, the mouse wheel or the arrow keys
- Fuzzy search that ignores accents and also finds apps by their original English name
- Drag to rearrange: hold an icon until the icons wiggle, then move it, also to another page
- Folders: drop one app onto another to make one
- Opens with a global shortcut that you can change, or by pinching with 3 to 5 fingers
- Notices installed and removed apps while it runs
- Imports the pages and folders of the old Launchpad on first launch, or later from the settings, if its database is still on your Mac
- Settings for columns, rows, icon size, app names and opening at login
- Updates with one click, checked once a day and signed by the project
- English and Turkish, following the language of your Mac

## Install

Rampa needs macOS 13 Ventura or later, on Apple Silicon or Intel.

1. Download `Rampa-<version>.dmg` from the [Releases page](https://github.com/osmanndmrc/rampa/releases/latest), or [build it yourself](#build).
2. Open it and drag Rampa into Applications.
3. Open Rampa.

### First launch

Builds that are not notarized by Apple are blocked the first time. To allow Rampa:

1. Open Rampa once and dismiss the warning without moving the app to the Trash.
2. Open **System Settings > Privacy & Security** and scroll down to **Security**.
3. Click **Open Anyway** next to the message about Rampa, then confirm. The button is only there for about an hour after the attempt.

macOS asks this once per downloaded version. Each release comes with a `.sha256` file to check the download against. With both files in the same folder:

```bash
shasum -a 256 -c Rampa-<version>.dmg.sha256
```

## Use

| To | Do this |
|---|---|
| Show or hide Rampa | Control + Option + L, or open Rampa again |
| Show it from the trackpad | Pinch with 3 to 5 fingers; spread them to close |
| Search | Start typing |
| Open an app | Click it, or select it with the arrow keys and press Return |
| Rearrange | Hold an icon, then drag |
| Leave editing, clear the search or close | Esc |
| Open Settings | Command + comma, or the gear button |
| Quit | Command + Q |

Rampa has no Dock icon while it runs. Turn on **Open at login** in its settings to have the shortcut always available.

### Pinch gesture

macOS has its own pinch gesture, which opens Apps (called Launchpad before macOS 26). If it is on, one pinch triggers both. To leave the pinch to Rampa, open **System Settings > Trackpad > More Gestures** and turn off **Apps** or **Launchpad**. The **Trackpad Settings…** button in Rampa's settings takes you there.

To keep the system's gesture instead, turn off the pinch in Rampa's settings.

## Privacy

- Rampa collects no analytics. Its only connection is the update check: once a day it downloads a small file from this repository's latest release to see whether there is a new version. It sends nothing about you, but GitHub sees your IP address, as with any download. Turn off **Check for updates once a day** in its settings to stop it.
- An update is only installed when you click **Update**, and only if it carries this project's signature.
- It needs no permissions, such as Accessibility or Input Monitoring.
- macOS has no public API for a system-wide pinch, so Rampa reads the trackpad through Apple's private MultitouchSupport framework. It is used for this gesture only and not while the gesture is turned off. If Apple removes the framework, only the gesture stops working.

## Where data is stored

| What | Where |
|---|---|
| Pages and folders | `~/Library/Application Support/Rampa/layout.json` |
| Settings | `~/Library/Application Support/Rampa/settings.json` |
| Last update check | `~/Library/Application Support/Rampa/updates.json` |
| Icon cache | `~/Library/Caches/Rampa/icons` |

To uninstall, turn off **Open at login**, quit Rampa, and delete the app and these two `Rampa` folders.

## Build

You need a current stable [Rust toolchain](https://rustup.rs) and Apple's Command Line Tools (`xcode-select --install`). In a copy of this repository:

```bash
cargo run                          # run without a bundle
./scripts/bundle.sh                # target/release/Rampa.app for this Mac
./scripts/bundle.sh --universal    # for Apple Silicon and Intel
./scripts/dmg.sh                   # target/release/Rampa-<version>.dmg
./scripts/app-icon.py              # redraw assets/AppIcon.icns
```

The universal build needs both targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`.

Builds are signed ad hoc. The comments at the top of `bundle.sh`, `dmg.sh` and `.github/workflows/release.yml` explain how to sign with a Developer ID and notarize.

Before sending a change, run:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## Support

Rampa is free and open source. If you like it, you can [buy me a coffee](https://buymeacoffee.com/osmanndmrc).

## Credits

Rampa was developed with the help of [Claude](https://claude.com/claude-code), Anthropic's AI assistant.

## License

[MIT](LICENSE). The search uses [nucleo-matcher](https://crates.io/crates/nucleo-matcher), unmodified, under the MPL 2.0; its source is available at that link.

Rampa is not affiliated with Apple. Launchpad and macOS are trademarks of Apple Inc.
