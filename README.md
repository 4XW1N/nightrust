# nightrust

**Your music, with words that move.** nightrust is a music player for Windows that draws animated, word-by-word lyrics over your desktop, in the colours of the album cover. It is written in Rust.

[Website](https://4xw1n.github.io/nightrust/) · [Download](https://github.com/4XW1N/nightrust/releases/latest) · [Privacy policy](https://4xw1n.github.io/nightrust/privacy.html) · [Terms of service](https://4xw1n.github.io/nightrust/terms.html)

![The night screen: a clock, lyrics and a glow around the edges](docs/img/night.jpg)

## Lyrics styles

| Butter | Silk | Fisheye |
| :---: | :---: | :---: |
| ![Butter style](docs/img/butter.jpg) | ![Silk style](docs/img/silk.jpg) | ![Fisheye style](docs/img/fisheye.jpg) |
| **Wall** | **Constellation** | **Code** |
| ![Wall style](docs/img/wall.jpg) | ![Constellation style](docs/img/constellation.jpg) | ![Code style](docs/img/code.jpg) |

## What it does

- Plays YouTube Music or Spotify in its own window, with your own account.
- Follows music playing in your browser or another app.
- Lights the screen edges, following the loudness of the song.
- Shows a night screen with a clock, or a full-screen player with the album cover.
- Opens the full-screen player by itself when the computer is idle, after 1 to 60 minutes.
- Blocks ads in the player with uBlock Origin Lite. Some may still get through, and you can switch it off.
- Lets clicks pass straight through the lyrics to whatever is behind them.

Lyrics come from [LRCLIB](https://lrclib.net). Not every song has them, and some are timed by line instead of by word.

## Settings

![The settings: player, lyrics styles, switches, sliders and colours](docs/img/settings.jpg)

## Install

![The animated setup, half way through installing](docs/img/setup.jpg)

1. Download the setup from the [latest release](https://github.com/4XW1N/nightrust/releases/latest) and open it.
2. The file isn't signed, so Windows may show a warning. Choose **More info**, then **Run anyway**.
3. Pick a folder if you want a different one, then press **Install**. No administrator rights needed.

You need 64-bit Windows 10 (1809 or later) or Windows 11. The player uses Microsoft Edge WebView2, which most PCs already have.

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+Alt+L | Lyrics on desktop |
| Ctrl+Alt+N | Night screen |
| Ctrl+Alt+P | Full-screen player |
| Ctrl+Alt+S | Next style |
| Space | Play or pause, in the night screen or full-screen player |
| Esc | Leave the night screen or full-screen player |

## Build it yourself

You need [Rust](https://rustup.rs). The project is built with the `x86_64-pc-windows-gnu` toolchain and MinGW-w64.

```powershell
cargo run --release     # build and start nightrust
cargo test --release    # run the tests
```

To make the setup file, install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and run:

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

It ends up in `target\installer`.

## Credits

- Lyrics: [LRCLIB](https://lrclib.net)
- Large album covers: Apple's iTunes Search
- Ad blocking: [uBlock Origin Lite](https://github.com/uBlockOrigin/uBOL-home), included unmodified under the GPL-3.0

nightrust is not affiliated with YouTube, Google, Spotify or Apple.
