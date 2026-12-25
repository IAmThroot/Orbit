# Changelog

All notable changes to Orbit are documented in this file.

## [0.3.0] - 2026-12-25

### Added
- **Multi-Layer Media Probing (`src/probe.rs`)**: Single `ffprobe -v error -show_format -show_streams -of json` pipeline extracting container metadata (Layer 1), video stream info (Layer 2: width, height, fps, `pix_fmt`, codec, SAR/DAR), spatial metadata (Layer 3: equirectangular, half-equirectangular, cubemap, EAC, cylindrical, fisheye, SBS/TB), audio metadata (Layer 5: codec, channels, layout, ambisonic hint), and confidence-ordered `DetectSource` (`Manual > Metadata > Visual > Filename > Unknown`). Includes `stream.tags` parsing and `2:1 + SBS` → VR180 inference, plus `PROBE_VERSION` cache invalidation.
- **Opt-in Visual Stereo Check (Layer 4)**: **Visual SBS/TB check on rescan** checkbox (default off) using lightweight `64×32` grayscale Pearson correlation for untagged SBS/TB files.
- **Hybrid Full-Canvas Library + Right Playlist Queue**:
  - **Library**, **History**, and **Bookmarks** expand to a spacious full-canvas view with a **`← Player`** button and a responsive multi-column `ThumbCard` grid (`Flickable` using `content-width` / `content-height`).
  - **Playlist** and **Cast** stay docked as a 320px right-hand queue next to video playback (ideal for quick `.m3u8` channel switching).
  - Multi-badge `ThumbCard`: VR badge (top-left, VR-only), resolution badge (`4K`/`8K`/`1080p`, bottom-left), codec badge (`HEVC`/`AV1`/`H264`/`VP9`, bottom-right), green **Watched** checkmark (top-right, ≥95%), and playback progress bar.
  - Filter chips: `All · 2D · VR · 180° · 360° · Unwatched · Watched · 4K+`.
  - Removable indexed library folder chips (`×`) wired to `remove_library_folder()`.
- **Centered Transport Overlay & Sleek Bottom Dock**: Auto-hiding top and bottom bars during active playback (kept visible when stopped, paused, hovering a bar, or menu open), centered translucent circular `Prev / ↺10 / Play / ↻10 / Next` overlay, buffered timeline progress track (`demuxer-cache-duration`), wider seek hover area, VR **Quick Presets** (`2D`, `180° SBS`, `360° SBS`, `180° Anaglyph`), **Show FOV radar** toggle, bottom-bar **PiP** button, and VR detection toasts.
- **Playlist, Bookmarks & History Polish**: **Next up** preview, **Shuffle** & **Sort** (preserving active index), inline **Clear playlist? [Yes] [Cancel]** confirmation, pinned **Add Folder / Add Files** footer, auto-clear playlist on exit (use **Import/Export .m3u8** for saved playlists), **Keep history** checkbox, **Clear all** bookmarks button, optional bookmark `note` TSV column, and `Continue watching` / `Completed` labels with EOF + periodic watched tracking.
- **5-Band Custom Equalizer (`ui/audio.slint`)**: Live frequency-response `Path` curve with `+12 / 0 / -12 dB` gridlines, 5 draggable sliders (`60 Hz`, `250 Hz`, `1 kHz`, `4 kHz`, `12 kHz`) persisted via `eq-bands`, **Reset all** button, and visually separated **Loudness Normalization** and **Audio Delay** cards.
- **Diagnostics & Console Log (`src/diag.rs`)**: Thread-safe ring buffer seeded at startup with Orbit version, OS/arch, distro/Windows build, display info, CPU model/threads, total RAM, GPU/`hw_detect`, GL vendor/renderer/version, and `ffmpeg`/`ffprobe` status — copyable from **Settings → Advanced & Diagnostics**.
- **8-Page Settings Window (`ui/settings.slint`)**: Reorganized into *General & Appearance* (opens first), *Video & Hardware*, *Subtitles*, *VR Projections*, *Audio & Sync*, *Capture & Network*, *Shortcuts*, and *Advanced & Diagnostics*.
- **8-Menu Top Bar (`ui/menus.slint`)**: Reorganized into `File · Library · View · Playback · Audio · Subtitle · Video · Tools` (with **Theme** inside **View**, **VR / 3D** inside **Video**, and **Subtitle** kept separate).
- **Drag-and-Drop Playback**: Opens dropped files on Windows and X11 via `winit`'s `WindowEvent::DroppedFile` (`WINIT_UNIX_BACKEND=x11` on Linux Wayland).
- **New Shortcuts**: `Ctrl+Shift+L` (Library), `Ctrl+P` (Playlist), `Ctrl+H` (History), `Ctrl+Shift+B` (Bookmarks), `Ctrl+B` (Add Bookmark), `Ctrl+E` (Audio/EQ), `Alt+G` (FOV Radar), `F5` (Rescan Library), `Ctrl+,` (Settings), `Ctrl+Shift+S` (Shuffle Playlist).

### Fixed
- **Reliability & Safety Hardening**:
  - `src/library.rs`: `write_atomic()` now returns `std::io::Result<()>`, uses unique temp names, cleans up on failure, and logs errors; `data_dir()` checks `XDG_DATA_HOME` (Linux) and `USERPROFILE` (Windows).
  - `src/thumbs.rs` & `src/extras.rs`: Added `-f image2 -update 1` to `ffmpeg` `.part` outputs (fixing missing seek hover previews and thumbnails) and included file `size` + `modified` + `"v2"` in thumbnail cache keys.
  - `src/mpv.rs` & `src/video.rs`: Logs non-zero `mpv_set_option_string` / `mpv_command` error codes, shows an `rfd` error dialog if `libmpv` fails to initialize, and removes `.unwrap()` / `panic!` from GL setup.
  - `src/record.rs`: Captures and surfaces `ffmpeg` spawn/finalization errors as UI toasts.
  - Increased `audio-buffer` from `0.2` to `0.5` s to reduce VR audio underruns on both Linux and Windows.
- **VR & Aspect/Crop Fixes**:
  - Replaced removed `video-aspect-mode` with `video-aspect-method` (`mpv v0.42`).
  - Wrapped `pad`/`crop` expressions in `lavfi=[...]` with proper single-quoting inside `max(...)` / `min(...)`.
  - Disabled/auto-cleared CPU `lavfi` Extend/Crop filters in VR mode to preserve GPU speed.
  - Fixed `last_vr_saved_path` tracking so switching from a VR video never poisons a 2D file's `vr_prefs.tsv`.
  - Fixed FOV degrees updating immediately in `on_zoom` / `on_recenter`.
  - Fixed Windows Precision Touchpad pinch-to-zoom (`Ctrl+Wheel`) zooming VR instead of changing volume (`Shift+Scroll` adjusts volume in VR).
- **PiP & UI Fixes**:
  - Added **PiP seek bar** (no hover thumbnails), **Mute** button, return-to-main/close corner buttons, `Alt+Drag`/`Ctrl+Drag` move for VR videos, and curved bottom-right resize arc grip.
  - Fixed stuck Slint pointer grab after native Wayland/KWin `drag_resize_window` / `drag_window` by deferring and dispatching a synthetic `PointerReleased`.
  - Fixed centered floating transport overlay width (`282px`) in windowed and fullscreen modes.
  - Left-clicking the video closes any open sidebar tab; hovering either bar keeps both bars visible.
  - Refined Dark theme toward deep charcoal (`#101218` / `#12141b` / `#191c25`).

## [0.2.0] - 2026-12-22

### Added
- **Hardware & OS Auto-Detection (`src/hw_detect.rs`)**: Automatically detects the host OS and GPU on every startup (PowerShell `Get-CimInstance` with `wmic` fallback on Windows; `/sys/class/drm` on Linux), prefers discrete GPUs, classifies NVIDIA RTX vs. non-RTX adapters (e.g. GTX 1660 Ti), and auto-applies the safest `OpenGL (VR Shader)` renderer and `hwdec` profile (`auto` on Windows, `auto-copy` on Linux).
- **Windows RTX VSR Capability Guard**: Prevents enabling `D3D11 + RTX VSR` on non-RTX GPUs (such as GTX 1660 Ti), falling back cleanly to `OpenGL (VR Shader)` instead of entering a render/retry loop.
- **Unit Tests**: Added unit tests for `hw_detect` covering GPU classification, discrete-GPU selection, RTX capability detection, and OS-specific profile defaults.

### Fixed
- **Windows Embedded Renderer & Crash Loops**:
  - Reverted `renderer_idx` and `rtx_vsr` to `OpenGL (VR Shader)` on embedded renderer start failure or VO timeout so subsequent videos never stay trapped in a failing render loop.
  - Subclassed the embedded Windows child `HWND` to forward mouse messages to Slint using `PostMessageW` (avoiding re-entrant window mutation/destruction crashes) and stored `OLD_PROC` via `GetWindowLongPtrW` before `SetWindowLongPtrW`.
  - Synced `HIDDEN_BY_HOOK` visibility state inside `Vsr::set_visible()` so right-click context menus stay visible and above playback.
  - Fixed the `function_casts_as_integer` warning in `src/vsr.rs`.
- **Windows `souvlaki` Startup Panic (`src/media.rs`)**: Guarded `Controls::attach_hwnd` against `hwnd: None` on Windows so debug and release builds no longer panic before the window handle is realized.
- **Playlist Search & Scrub-Seek Panics (`src/main.rs`)**: Fixed `RefCell already borrowed` panics (exit code 101) in both the debounced sidebar filter rebuild and the throttled scrub-seek flush.
- **Media, Input & Library Reliability**:
  - Enforced a strict concurrency cap (≤ 2) for background `ffprobe` jobs using `compare_exchange` and a `Drop` guard in `src/extras.rs`.
  - Added exponential backoff and VO-configured timeout handling for embedded renderers.
  - Improved `src/mpv.rs`, `src/video.rs`, `src/thumbs.rs`, `src/gamepad.rs`, and `src/library.rs` stability and caching (including LRU-capped thumbnail cache and debounced filtering).
- **UI Polish**:
  - Replaced the VR pill chevron image with a crisp vector `Path` in `ui/theme.slint` so it renders cleanly at all sizes and contrast levels.
  - Updated About dialog version text to `0.2.0` (`ui/app.slint`) and fallback version in `.github/workflows/release.yml` to `0.2.0`.
  - Focus/window refinements in `ui/audio.slint` and `ui/settings.slint`.

## [0.1.0] - 2026-12-22

### Added
- Initial public release of Orbit — cross-platform (Linux & Windows) VR 180°, 360°, 3D, and flat video player built with Rust, Slint, and `libmpv`.
- Interactive VR projections (180°, 360°, Fisheye, Cubemap 3×2, EAC 3×2, Cylindrical) with SBS/TB/Anaglyph stereo modes, roll/IPD/swap-eyes controls, and scene bookmarks.
- Unified side drawer (Library, Playlist with drag-to-reorder & M3U/M3U8 support, Bookmarks, History with resume prompts and progress bars).
- Audio equalizer & loudness normalization, dual audio output with sync offset, subtitle styling/positioning, capture tools (screenshot, thumbnail sheet, clip/view recording), UPnP/DLNA casting, PiP mini-mode, multi-theme UI, and gamepad look support.
- GitHub Actions release workflow producing Linux AppImage and Windows Inno Setup installer.
