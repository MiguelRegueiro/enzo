<h1 align="left"><img src="assets/logo.png?v=4" width="64" alt="enzo logo" align="absmiddle" />&nbsp;enzo</h1>

Terminal video player with a graphical interface.

![Enzo playback](assets/screenshots/enzo-meteor-playback.png)

## Features

- **Playback** — local files and HTTP(S) URLs rendered through Kitty graphics
- **Interface** — timeline, playback controls, track menus, media information, and help
- **Audio** — synchronized playback with volume, mute, and track selection
- **Subtitles** — external and embedded text or bitmap tracks with automatic sidecar detection
- **Resume** — restores position and selected tracks for seekable media
- **Input** — mouse and keyboard controls, plus a Recently watched screen with thumbnails

## Requirements

- Linux, FreeBSD, or macOS
- Kitty, Ghostty, Rio, or Kwi
- PulseAudio (Linux/FreeBSD; macOS uses CoreAudio), FreeType, HarfBuzz, and FriBidi
- FFmpeg for source builds and distro packages; portable binary releases bundle FFmpeg and dav1d

## Installation

### Arch Linux

Install from the AUR with your preferred helper:

```bash
paru -S enzo
```

For the prebuilt portable-release package instead:

```bash
paru -S enzo-bin
```

### Fedora

Enable the COPR repository and install with `dnf`:

```bash
sudo dnf copr enable miguelregueiro/enzo
sudo dnf install enzo
```

### Cargo

Install from crates.io:

```bash
cargo install enzo
```

## Run from source

Install Rust 1.98.1+ and the native development headers for the libraries above, then run:

```sh
cargo run --release
```

Pass a file path or HTTP(S) URL to start playback directly:

```sh
cargo run --release -- /path/to/video.mp4
```

## CLI

```text
enzo [OPTIONS] [VIDEO-OR-URL]
```

Flags:

- `-h`, `--help` — show command-line help and exit
- `-V`, `--version` — show the Enzo version and exit
- `--force` — bypass terminal detection
- `--force-media-title <title>` — override the displayed title
- `--sub-file <path>` — load an external SRT, WebVTT, SSA, or ASS subtitle file
- `--config <path>` — load configuration from a custom path
- `--volume-max <percent>` — set the maximum volume from 100 to 1000 (default: 100)
- `--resume`, `--no-resume` — enable or disable reading and writing resume data, history, and thumbnails
- `--autoplay-next`, `--no-autoplay-next` — enable or disable playing the next video when playback ends
- `--clear-resume` — remove saved resume data, history, and thumbnails and exit

## Recently watched

Run `enzo` without a video to see the last 50 local videos. Use ↑/↓ or `j`/`k` and Enter, click a row, or drop a file or URL. Press `?` for keyboard shortcuts or `o` for the XDG desktop file chooser.

Press `r` during playback or while paused to save your position and return to Recently watched. The video you just left is selected first, ready to resume with Enter.

The Recently watched screen uses your terminal background and configured panel opacity. When the list overflows, a scrollbar and position counter show where you are. Completed videos replay from the beginning. Press `Delete` to remove an entry and its thumbnail while keeping the file and resume position.

Enzo saves the local path, last-watched time, and completion status in the existing resume record. Older records appear as Enzo matches files in folders you play. URLs stay out of the list.

Enzo caches up to 50 thumbnails alongside resume records in `$XDG_STATE_HOME/enzo/watch_later/` (normally `~/.local/state/enzo/watch_later/`). Each 256×144 RGB thumbnail is a 108 KiB `.rgb` file, for about 5.3 MiB total. Use `--no-resume` to disable history and caching or `--clear-resume` to clear them along with resume data.

## Configuration

Enzo reads `config.toml` from the platform config directory:

| Platform | Config file |
|---|---|
| Linux / BSD | `$XDG_CONFIG_HOME/enzo/config.toml` or `~/.config/enzo/config.toml` |
| macOS | `$XDG_CONFIG_HOME/enzo/config.toml`, `~/.config/enzo/config.toml`, or `~/Library/Application Support/enzo/config.toml` |

Use `enzo --config FILE` to load a custom path instead. Command-line options override values from the config file.

See [`examples/config.toml`](examples/config.toml) for every setting and its defaults.

Press `S` to open Settings. Click a tab or use `Tab` and `Shift+Tab` to switch sections. Use ↑ and ↓ to select a setting. Changes save to the active config file; custom accent colors and auto-hide durations are remembered. Select **UI scale** and use the left and right arrows to resize the playback interface from 50% to 200% in 10-point steps. The default is 100%.

### Hardware acceleration

Enzo defaults to `hardware_acceleration = "auto"`. Press `i` or `I` to see the decoder in use. In **Settings → Rendering → Hardware acceleration**, choose **Off** for software decoding or select a backend supported by your FFmpeg build. Changes apply when you close Settings for a seekable local file, or when you next open a stream.

| Platform | Automatic selection order |
|---|---|
| Linux | VAAPI, then NVDEC if no VAAPI device opens |
| macOS | VideoToolbox |
| FreeBSD | VAAPI |

Hardware decoding depends on the driver, device and codec. Enzo falls back to software when acceleration is unavailable and uses software for live or non-seekable inputs. Portable builds with no GPU backends work in software. Use a system FFmpeg build with the relevant backend for acceleration.

`ENZO_DISABLE_HWACCEL=1` forces software decoding and takes precedence over `ENZO_ENABLE_HWACCEL=1`, which forces automatic selection. Set `ENZO_VAAPI_DEVICE` to select a VAAPI render device.

<details>
<summary><strong>Controls</strong></summary>

- Drop a file or URL onto the Recently watched screen to play it
- Space or right click pauses/resumes playback
- `9` / `0` or mouse wheel decreases/increases volume by 2%
- `m` toggles mute
- `a` opens the audio-track menu
- `s` opens the subtitle-track menu
- `v` toggles subtitles
- `i` shows media information; `I` pins or unpins it
- `p` opens the playlist menu
- `o` opens a file and `S` opens Settings
- `r` saves your position and returns to Recently watched
- Page Up / Page Down play the previous/next video in the same folder
- `?` toggles help; Esc closes open panels
- Left/right arrows seek by 5 seconds
- Down/up arrows seek by 60 seconds; in menus, they move the selection
- In the playlist menu, Page Up/Page Down moves by a page and Home/End jumps to the first/last video
- Click or drag the progress bar to seek
- The mouse wheel adjusts volume during playback and moves the highlight in menus. In Settings, use Shift+wheel or horizontal scrolling to adjust the highlighted value.
- `q` quits
- `Q` quits without saving resume state

The playback overlay appears while paused, after seeking, and on mouse movement.

</details>
