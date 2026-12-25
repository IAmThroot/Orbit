<p align="center">
  <img src="assets/icons/orbit.svg" alt="Orbit icon" width="112" height="112" />
</p>

<h1 align="center">Orbit</h1>

<p align="center">
  <strong>Immersive 180°, 360°, and everyday playback.</strong>
</p>

<p align="center">
  <a href="https://github.com/IAmThroot/Orbit/releases/latest">Windows Releases (.exe)</a> •
  <a href="https://github.com/IAmThroot/Orbit/releases/latest">Linux Releases (.AppImage)</a> •
  <a href="LICENSE">License: GNU GPLv3</a>
</p>

---

**Orbit** is a cross-platform media player for Linux and Windows built with **Rust**, **Slint**, and **libmpv**. It handles everyday 2D video and streams alongside interactive VR 180°, 360°, fisheye, cubemap, EAC, and cylindrical video with stereo 3D output on an ordinary monitor.

---

## Features

- **VR & 3D Projections**
  - Flat, 360°, 180°, Fisheye (180° / 190° / 200° / 220°), Cubemap 3×2, EAC 3×2 (YouTube), and Cylindrical projections.
  - 2D, Side-by-Side (SBS), and Top-Bottom (TB) source layouts; 2D, SBS, TB, and Anaglyph outputs, plus **Quick Presets** (`2D`, `180° SBS`, `360° SBS`, `180° Anaglyph`).
  - Smooth mouse drag, keyboard, and optional gamepad look; scroll zoom / touchpad pinch-to-zoom (`Ctrl+Scroll`, starts fully zoomed out at 132°), roll correction (`-45°` to `+45°`), IPD/convergence slider, L/R eye swap, toggleable FOV radar HUD (`Alt+G`), VR detection toasts, and per-file remembered VR preferences (`vr_prefs.tsv`).
  - Multi-layer automatic detection (`ffprobe` container, video stream, spatial tags, audio metadata) with confidence ordering (`Manual > Metadata > Visual > Filename > Unknown`), `2:1 + SBS` VR180 inference, and an opt-in visual SBS/TB check on rescan.

- **Playback & Renderers**
  - Automatic OS & GPU detection on startup (prefers discrete GPUs, guards RTX VSR to RTX-capable hardware, and applies safe `OpenGL (VR Shader)` + `hwdec` defaults: `auto` on Windows, `auto-copy` on Linux).
  - Selectable renderers on Windows: OpenGL (VR Shader), OpenGL `gpu-next`, Vulkan `gpu-next`, D3D11 `gpu-next`, and **NVIDIA RTX Video Super Resolution** (`1×`/`1.5×`/`2×`) inside an embedded viewport.
  - Cross-platform upscaling presets (`ewa_lanczossharp`, `mitchell`, `spline36`, and GLSL CAS Sharpen / Deband hooks).
  - `.m3u8` / IPTV streams with custom User-Agent, HTTP Proxy, Referer, TLS verification toggle, and automatic playlist import/autoplay-next on stream error.
  - Aspect ratio, Stretch/Fill, Video Extend & Crop (by aspect ratio or pixels; auto-disabled in VR to preserve GPU speed), Rotation (`0°`/`90°`/`180°`/`270°`), Horizontal/Vertical flip, and Deinterlacing.
  - Auto-hiding top and bottom bars during playback, centered translucent circular transport overlay, buffered timeline track (`demuxer-cache-duration`), chapter markers and bookmark dots, cached hover seek previews, drag-and-drop file open, Repeat Off/One/All, and playback speeds (`0.5×`–`4×`).

- **Library & Organisation**
  - **Hybrid Full-Canvas Library + Right Queue:** **Library**, **History**, and **Bookmarks** expand to a spacious full-canvas view (`← Player` to return) with a responsive multi-column card grid, while **Playlist** and **Cast** stay docked as a 320px right-hand queue next to video playback.
  - **Multi-badge Cards:** VR badge (VR-only), resolution badge (`4K`/`8K`/`1080p`), codec badge (`HEVC`/`AV1`/`H264`/`VP9`), green Watched checkmark (≥95%), and playback progress bar.
  - **Filtering & Folders:** Filter chips (`All · 2D · VR · 180° · 360° · Unwatched · Watched · 4K+`) and removable indexed library folder chips (`×`).
  - **Playlist:** Drag-to-reorder (`⋮⋮`), **Next up** preview, **Shuffle**, **Sort**, inline clear confirmation, `.m3u8` import/export, and auto-clear on exit.
  - **Bookmarks & History:** Visual scene bookmarks with frame thumbnails, camera angles, optional notes, and **Clear all**; History with `Continue watching` / `Completed` labels, resume prompt, and **Keep history** toggle.

- **Audio, Discs, Capture & System**
  - Audio track & output device selector, dedicated **Equalizer & Loudness** window (`Ctrl+E`) with a **5-band custom draggable EQ** (`60 Hz`, `250 Hz`, `1 kHz`, `4 kHz`, `12 kHz`), live frequency-response curve, presets, separated Loudness Normalization (`dynaudnorm`) and `-500..+500 ms` Audio Delay cards, `200%` max boost, and rate-synced second audio output.
  - Subtitle track selector, external subtitle loading, position (`,` / `.`), delay, font, size (`0.5×`–`2×`), color, and background options.
  - DVD and Blu-ray menus with keyboard and mouse support (`mpv >= 0.42`).
  - Screenshots (`Alt+S`), configurable `4×4`/`5×5` Thumbnail Sheets (`Alt+T`), source clip recording (`Ctrl+Shift+R`), and current-view recording with muxed source audio (`Ctrl+R`).
  - Reorganized **8-menu top bar** (`File · Library · View · Playback · Audio · Subtitle · Video · Tools`) and **8-page Settings window** (`Ctrl+,`) including copyable **Media Info, Diagnostics & Console Log** (Orbit version, OS, arch, display, CPU, RAM, GPU, GL info, `ffmpeg`/`ffprobe` status).
  - DLNA/UPnP casting, OS media controls (MPRIS on Linux, SMTC on Windows), single-instance file forwarding, sleep/idle inhibitor, borderless resizable **Picture-in-Picture** (`Alt+P`) with seek bar, mute, return/close buttons, and `Alt+Drag`/`Ctrl+Drag` move in VR, Media Info/Stats overlay (`I`), and **Dark / Light / Aero / VLC-like** themes.

---

## Installation Guide

### Prebuilt Releases
Download the latest build for your platform from [GitHub Releases](https://github.com/IAmThroot/Orbit/releases/latest):
- **Windows:** Download `Orbit-Setup.exe` and run the installer.
- **Linux:** Download `Orbit-x86_64.AppImage`, make it executable, and run it:
  ```bash
  chmod +x Orbit-x86_64.AppImage
  ./Orbit-x86_64.AppImage
  ```

### Requirements
- **Common (optional but recommended):** `ffmpeg` and `ffprobe` on `PATH` for seek previews, thumbnail sheets, library thumbnails, view recording with audio, and metadata detection.
- **Linux:** `libmpv` (`mpv >= 0.42` required for DVD/Blu-ray disc menus), OpenGL/EGL, and FUSE2 (`libfuse2`) for AppImage execution.
- **Windows:** 64-bit Windows 10/11 (`libmpv-2.dll` is bundled in the installer). NVIDIA RTX VSR requires an RTX GPU and current NVIDIA drivers.

### Building from Source

#### Linux (Arch / Ubuntu / Fedora)
1. Install Rust (`rustup`), `pkg-config`, and development libraries (`libmpv-dev` / `mpv`, `fontconfig`, `freetype2`, `libxkbcommon`, `wayland`, `dbus`, `mesa`).
2. Clone and run:
   ```bash
   git clone https://github.com/IAmThroot/Orbit.git
   cd Orbit
   cargo run --release
   ```

#### Windows (MSVC)
1. Install Rust (MSVC toolchain) and Visual Studio Build Tools (C++ workload).
2. Download a `libmpv` dev archive (e.g., from `shinchiro/mpv-winbuild-cmake`), generate `mpv.lib` from `mpv.def` via `lib.exe` if needed, and set `MPV_LIB_DIR` to the folder containing `mpv.lib`.
3. Build and place `libmpv-2.dll` (and optionally `ffmpeg.exe` / `ffprobe.exe`) next to `target\release\orbit.exe`:
   ```powershell
   $env:MPV_LIB_DIR = "C:\path\to\mpv-dev"
   cargo build --release
   ```

---

## Usage

### Keyboard & Mouse Controls
- **Open & Library:** `O` (File), `/` or `Ctrl+L` (URL / `.m3u8` stream), `Alt+O` (Folder), `Alt+D` (Disc menu), `Ctrl+Shift+L` (Library), `Ctrl+P` (Playlist), `Ctrl+H` (History), `Ctrl+Shift+B` (Bookmarks), `F5` (Rescan Library), `Ctrl+Shift+S` (Shuffle Playlist)
- **Playback:** `Space` (Play/Pause), `Left`/`Right` (Seek ±5 s in Flat, or look in VR), `Shift+Left`/`Right` (Seek in VR), `F` or `Enter` (Fullscreen), `Alt+P` (Picture-in-Picture), `I` / `Ctrl+J` (Media Info / Stats), `Ctrl+,` (Settings)
- **Audio & Subtitles:** `M` (Mute), `Ctrl+Up`/`Down` (Volume ±5%), `Ctrl+E` (Audio & Equalizer), `,` / `.` (Move subtitles up/down)
- **VR Camera:** Drag video to look, `Scroll` or `Ctrl+Scroll` / touchpad pinch to zoom (`Shift+Scroll` for volume in VR), `+`/`-` to zoom, `R` to recenter, `Alt+G` (Toggle FOV radar)
- **Capture & Bookmarks:** `Alt+S` (Screenshot), `Alt+T` (Thumbnail sheet), `Ctrl+R` (Record view), `Ctrl+Shift+R` (Record source clip), `B` or `Ctrl+B` (Add scene bookmark)
- **Menus & PiP:** Top menu bar or right-click anywhere on the video (`Esc` closes popups/drawer/PiP or exits fullscreen). In PiP with a VR video, hold `Alt` or `Ctrl` and drag to move the window.

### Thumbnail Sheets
Press **`Alt+T`** (or choose **File → Thumbnail sheet**) while playing a video to generate a `4×4` or `5×5` JPEG contact sheet in your capture folder (configured in **Settings → Capture & Network**, defaults to your OS `Videos` folder).

### VR Metadata & Auto-Detection
Orbit combines `ffprobe` container, video stream, spatial tags (`equirectangular`, `half_equirectangular`, `cubemap`, `eac`, `cylindrical`, `fisheye`, `side by side`, `top and bottom`), `2:1 + SBS` VR180 inference, audio metadata, and filename tags using confidence ordering (`Manual > Metadata > Visual > Filename > Unknown`). An optional **Visual SBS/TB check on rescan** is available in Settings. Auto-detected values can always be overridden from **Video → VR / 3D** or the bottom-bar pill (remembered per file).

---

## Current Limitations

- **NVIDIA RTX VSR is Windows-only:** Linux uses `mpv` scalers and GLSL sharpen/deband shaders instead.
- **H.264 width > 4096 px:** Hardware decoders (NVIDIA NVDEC / Intel VAAPI) cap H.264 at 4096 px wide; wider H.264 files automatically fall back to multithreaded CPU decoding (use HEVC, VP9, or AV1 for >4K hardware decode).
- **Linux renderers:** Embedded `gpu-next` / Vulkan child viewports are currently Windows-only; Linux runs through `vo=libmpv` OpenGL.
- **Drag-and-drop on Linux Wayland:** `winit 0.30` does not emit native Wayland drop events yet. Drag-and-drop works on Windows and Linux X11 (or under Wayland with `WINIT_UNIX_BACKEND=x11`).
- **Wayland PiP Always-on-Top:** Wayland compositors control window stacking, so some desktops require pinning via the compositor window menu (`Keep Above Others`).
- **DLNA Discovery on Linux:** Firewalls blocking UDP port `1900` / SSDP replies can prevent local renderers from appearing.
- **Malformatted MP4s:** `libmpv`'s `ffmpeg` demuxer may reject MP4 files with truncated/contradictory `STSZ`/`STSC`/`STCO` atoms that custom-splitter players tolerate.

---

## License

Orbit is licensed under the **GNU General Public License v3.0** — see [LICENSE](LICENSE) for details.
