# Nightline

**Your music, with words that move.** Nightline is a music player for Windows, Android, iPhone, iPad and Mac with animated, word-by-word lyrics in the colours of the album cover. It can draw them over your Windows desktop, or over other apps on Android. It comes in two editions, NightRust and NightBlood.

[Website](https://4xw1n.github.io/nightline/) · [Download](https://github.com/4XW1N/nightline/releases/latest) · [Privacy policy](https://4xw1n.github.io/nightline/privacy.html) · [Terms of service](https://4xw1n.github.io/nightrust/terms.html)

![The night screen: a clock, lyrics and a glow around the edges](docs/img/night.jpg)

## Two editions

Nightline is one app with two editions, because the line keeps the blood from going rusty.

- **NightRust** is written in Rust. It is the one that opens first, and the one on Android, iPhone, iPad and Mac.
- **NightBlood** is written in [Blood](https://github.com/anomalyco/blood) and always opens in blood red. It is for Windows only and needs Windows 10 version 1903 or later.

The Windows setup installs both. Switch whenever you like with **Edition** in the settings: the app closes and opens again in the other one, with the same settings and sign-ins.

## Lyrics styles

| Butter | Silk | Fisheye |
| :---: | :---: | :---: |
| ![Butter style](docs/img/butter.jpg) | ![Silk style](docs/img/silk.jpg) | ![Fisheye style](docs/img/fisheye.jpg) |
| **Wall** | **Constellation** | **Code** |
| ![Wall style](docs/img/wall.jpg) | ![Constellation style](docs/img/constellation.jpg) | ![Code style](docs/img/code.jpg) |

## Three looks

| Liquid glass | Expressive | Legacy |
| :---: | :---: | :---: |
| ![Settings in the Liquid glass look](docs/img/look-glass.jpg) | ![Settings in the Expressive look](docs/img/look-expressive.jpg) | ![Settings in the Legacy look](docs/img/look-legacy.jpg) |

Both apps have all three. Expressive follows Material 3 and takes its colours from the album cover.

## What it does

On Windows, Android, iPhone, iPad and Mac:

- Plays YouTube Music or Spotify with your own account.
- Shuffles, and repeats the queue or one song.
- Lets you drag along the song to any place, play a song next, or take one out of the queue.
- Stops the music with a sleep timer, after any time from 1 minute to 24 hours or at the end of the song.
- Lights the screen edges in one of six ways: Chase, Breathe, Comet, Waves, Sparkle or Cross.
- Shows a night screen with a clock, or a full-screen player with the album cover.

On Windows:

- Follows music playing in your browser or another app.
- Makes the edge light follow the loudness of the song.
- Opens the full-screen player by itself when the computer is idle, after 1 to 60 minutes.
- Blocks ads in the player with uBlock Origin Lite. Some may still get through, and you can switch it off.
- Lets clicks pass straight through the lyrics to whatever is behind them.

On Android:

- Keeps YouTube Music playing in the background and with the screen off.
- Shows the edge light and lyrics over other apps, if you switch it on.
- Skips 10 seconds when you double tap the left or right side of the lyrics.

Lyrics come from [LRCLIB](https://lrclib.net), with [NetEase Cloud Music](https://music.163.com) as a backup for word timings. Not every song has them, and some are timed by line instead of by word.

## Settings

![The settings: player, lyrics styles, switches, sliders, edge lights and colours](docs/img/settings.jpg)

## Install on Windows

![The animated setup, half way through installing](docs/img/setup.jpg)

1. Download the setup from the [latest release](https://github.com/4XW1N/nightline/releases/latest) and open it.
2. The file isn't signed, so Windows may show a warning. Choose **More info**, then **Run anyway**.
3. Pick a folder and a memory limit (400 MB or more) if you want different ones, then press **Install**. No administrator rights needed.

You need 64-bit Windows 10 (1809 or later) or Windows 11. The player uses Microsoft Edge WebView2, which most PCs already have.

## Install on Android

1. On your phone, download the APK from the [latest release](https://github.com/4XW1N/nightline/releases/latest) and open it.
2. Allow your browser or file app to install apps if Android asks.
3. Press **Install**. It also updates an older NightRust.

You need Android 8 or later. The edge light over other apps needs Android 9.

To show the edge light and lyrics over other apps, switch on **Show over other apps** in Nightline's settings, then turn on Nightline in Android's accessibility settings. If Android says the setting is restricted, open Nightline's page in Android's app settings, tap the three dots, choose **Allow restricted settings** and try again. Nightline uses the service only to draw.

## Install on iPhone, iPad and Mac

- **iPhone and iPad (iOS 16 or later):** download the `.ipa` from the [latest release](https://github.com/4XW1N/nightline/releases/latest) and install it with a sideloading app such as AltStore or SideStore. It isn't signed for the App Store.
- **Mac (macOS 13 or later, Apple silicon or Intel):** download the `.dmg` or `.zip` from the [latest release](https://github.com/4XW1N/nightline/releases/latest) and drag Nightline into Applications. It isn't notarised, so for the first launch right-click the app, choose **Open**, then **Open** again.

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+Alt+L | Lyrics on desktop |
| Ctrl+Alt+N | Night screen |
| Ctrl+Alt+P | Full-screen player |
| Ctrl+Alt+S | Next style |
| Space | Play or pause |
| Left, Right | Back or forward 5 seconds |
| S | Shuffle on or off |
| R | Repeat the queue, one song, or nothing |
| M | Mute |
| Up, Down | Volume, in the night screen or full-screen player |
| Esc | Leave the night screen or full-screen player |

## Build it yourself

You need [Rust](https://rustup.rs). The project is built with the `x86_64-pc-windows-gnu` toolchain and MinGW-w64.

```powershell
cargo run --release     # build and start Nightline
cargo test --release    # run the tests
```

To make the setup file with both editions, install [Blood](https://github.com/anomalyco/blood) and [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run:

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

It ends up in `target\installer`.

## Credits

- Contributors: [4XW1N](https://github.com/4XW1N), [advik1710](https://github.com/advik1710)
- Lyrics: [LRCLIB](https://lrclib.net), and [NetEase Cloud Music](https://music.163.com) as a backup for word timings
- Direct Spotify lists: translated to Rust from [Meld](https://github.com/advik1710/Meld) (GPL-3.0), a fork of [FrancescoGrazioso/Meld](https://github.com/FrancescoGrazioso/Meld)
- Large album covers: Apple's iTunes Search
- Ad blocking: [uBlock Origin Lite](https://github.com/uBlockOrigin/uBOL-home), included unmodified under the GPL-3.0

## License

Nightline is free software under the [GNU General Public License, version 3](LICENSE). It comes with no warranty.

**Load Spotify lists directly** is off unless you switch it on. Spotify's page then opens only to play a song, to sign in or out, to add a song to a library, or when a direct request fails. It uses your Spotify sign-in the way Spotify's web player does, and keeps it on your PC, encrypted by Windows. Spotify hasn't approved this: it may break Spotify's terms, put your account at risk or stop working. Use it at your own risk.

Nightline is not affiliated with YouTube, Google, Spotify, Apple or NetEase.
