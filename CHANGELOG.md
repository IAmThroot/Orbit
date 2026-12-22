# Changelog

All notable changes to Orbit are documented in this file.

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
