# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Fixed blurry text and pixelated thumbnails in **Recently watched** on high-resolution displays.

## [1.4.0] - 2026-12-17

### Added

- Native CoreAudio output on macOS, so PulseAudio is no longer required there.
- Adjustable UI scale in Settings, with a default of 100%.
- A **Recently watched** launcher when you run `enzo` without a video. It shows up to 50 local videos with filenames, thumbnails, playback progress, and time since last watched. A scrollbar and position counter appear when the list overflows.
- Added a `?` help overlay to Recently watched.
- A thumbnail cache alongside resume records, limited to 50 raw 256×144 `.rgb` files at 108 KiB each (about 5.3 MiB max).
- Automatic hardware decoding with software fallback. Choose a preference in Settings and press `i` or `I` to see the active decoder.
- Press `r` while playing or paused to save your position and return to **Recently watched** without quitting Enzo. Press Enter to resume the video you just left.

### Changed

- Updated the desktop icon and project logo.
- Renamed Options to Settings and moved its shortcut from `o` to `S`.
- Reassigned `o` to open the XDG file chooser from the launcher or during playback.
- Extended resume records with the local path, last-watched time, and completion status. Older records appear as Enzo matches files in folders you play. URLs stay out of Recently watched.
- `--no-resume` also disables history and thumbnail caching. `--clear-resume` clears both along with saved playback state.
- The mouse wheel now moves the highlight between menu rows. In Settings, hold Shift while scrolling to adjust the highlighted value. Hovering over audio, subtitle, or playlist entries no longer moves the highlight.
- Changed the default accent from red to blue (`#3b82f6`). Explicit `accent_color` settings still take precedence. Red remains available in Settings.
- Settings now has Appearance, Playback, and Rendering tabs. You can adjust maximum volume and toggle autoplay in Playback.
- Enzo now stays open on the last frame when there’s no next video to autoplay. Press Space to replay, or choose **Recently watched** or **Exit Enzo** under **Settings → Playback → When playback ends**.

### Fixed

- Continue playback without audio, showing `AUDIO UNAVAILABLE`, when no audio output can be opened (for example, no PulseAudio server) instead of stopping playback.
- Reduced frame copying and overlay rendering work during playback and volume adjustments.
- Fixed a busy loop that could keep Enzo running after its terminal closed.
- Reduced playback stutter while help is open and fixed rapid `?` presses leaving help open.
- Improved recovery when video falls behind audio and reduced frame copying between text subtitles.
- Fixed seeks near the end of short videos stopping before the requested frame.
- Reduced playback stutter and prevented flicker and stretching when resizing the terminal.
- Fixed inaccurate colors in videos with color matrix or range metadata and reduced rendering work for videos with black bars.
- Reduced playback stutter in Kitty, Ghostty, and Kwi, especially when enlarging videos.
- Prevented unclaimed video frames from filling shared memory and slowing down later playback.
- Reduced CPU usage for multiline subtitles and during long gaps between captions.

## [1.3.0] - 2026-10-09

### Added

- XDG desktop file chooser for selecting one video from the empty launcher screen.
- Press `Enter` during playback to choose another video without having to quit and reopen Enzo.

### Changed

- Refine the Blue accent preset to `#3b82f6`.
- Selecting a video from the playlist now starts playback immediately.
- Improve the Help overlay layout across narrow and medium terminal widths.
- Refine Options control alignment, focus states, and slider handles.

### Fixed

- Recover interrupted HTTP(S) streams with short, bounded retries instead of stalling playback.
- Fix shared-memory Kitty graphics rendering on macOS.
- Make `o` consistently close the Options panel from every setting.
- Remember the last valid custom playback-controls auto-hide duration when switching between presets and across restarts.

## [1.2.0] - 2026-10-03

### Added

- Configuration file support through `config.toml`.
- Custom configuration paths through `--config <path>`.
- Configurable maximum volume from 100% to 1000%.
- Custom `#RRGGBB` overlay accent colors.
- Options panel (`o`) with accent presets, custom hex colors, and automatic configuration saving.
- Adjustable acrylic tint opacity and background blur controls in Options, with persistent configuration.
- Persistent playback-controls auto-hide option with 2s, 4s, 8s, Never, and custom 1–9999 second choices, including keyboard and mouse controls with immediate configuration saving.

### Fixed

- Frame-rate drops and delayed subtitle display when rendering or seeking with complex ASS tracks.
- External subtitle files that use legacy character encodings instead of UTF-8.

## [1.1.0] - 2026-08-12

### Added

- Folder playlists with natural ordering, direct selection, previous/next controls, and autoplay.

### Changed

- The subtitle control now remains visible when no subtitles are available.
- Portable Linux releases now bundle FFmpeg and dav1d for broader distribution compatibility.

### Fixed

- HLS playback with nonstandard segment extensions.
- Audio continuity after seeking HLS streams.
- Accurate HLS seeking across segment boundaries.
- Custom media titles supplied by external launchers.
- Resume playback for titled HLS streams across rotating media URLs.

### Security

- Restricted remote media and nested playlist I/O to read-only HTTP(S), with local-file isolation and bounded FFmpeg operations.

## [1.0.0] - 2026-08-03

### Added

- Initial public release of `enzo`.
- Local file and URL playback with FFmpeg-based media probing and decoding.
- Full-color video output through the Kitty graphics protocol, with adaptive scaling, resize handling, and hardened frame buffering for different terminal and source sizes.
- Synchronized PulseAudio output with audio track selection, pause, volume controls, and mute.
- Mouse and keyboard playback controls, including timeline scrubbing, seek previews, five-second and one-minute seeking, and quitting without saving resume state.
- Graphical overlays with playback controls, a seekable timeline, media title, track menus, status messages, detailed media information, acrylic panels, and responsive help.
- External SRT, WebVTT, and SSA/ASS subtitles with automatic sidecar discovery, explicit `--sub-file` loading, and subtitle loading by drag and drop during playback.
- Embedded text and bitmap subtitle tracks, including PGS rendering, background track loading, language-aware labels, font fallback, and bidirectional text shaping.
- Saved resume state for local seekable media, restoring playback position and audio/subtitle track selection, with options to disable or clear saved state.
- Drop-target launcher for opening local files and URLs when Enzo starts without a media argument.
- Kitty graphics passthrough inside tmux and shared-memory frame transfer for smoother local playback.
- Linux and FreeBSD support, plus Linux desktop entry and application icon assets.
- Command-line help and version output, terminal detection override, explicit subtitle selection, and resume controls.

[Unreleased]: https://github.com/MiguelRegueiro/enzo/compare/v1.4.0...HEAD
[1.4.0]: https://github.com/MiguelRegueiro/enzo/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/MiguelRegueiro/enzo/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/MiguelRegueiro/enzo/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/MiguelRegueiro/enzo/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/MiguelRegueiro/enzo/releases/tag/v1.0.0
