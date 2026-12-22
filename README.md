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

**Orbit** is a cross-platform media player for Linux and Windows built with **Rust**, **Slint (Material 3)**, and **libmpv**. It handles everyday 2D video and streams alongside interactive VR 180°, 360°, fisheye, cubemap, EAC, and cylindrical video with stereo 3D output on an ordinary monitor.

---

## Features

- **VR & 3D Projections**
  - Flat, 360°, 180°, Fisheye (180° / 190° / 200° / 220°), Cubemap 3×2, EAC 3×2 (YouTube), and Cylindrical projections.
  - 2D, Side-by-Side (SBS), and Top-Bottom (TB) source layouts; 2D, SBS, TB, and Anaglyph outputs.
  - Smooth mouse drag, keyboard, and optional gamepad look; scroll zoom (starts fully zoomed out at 132°), roll correction (`-45°` to `+45°`), IPD/convergence slider, L/R eye swap, compass/FOV radar HUD, and per-file remembered VR preferences (`vr_prefs.tsv`).
  - Automatic detection from filename tags and `ffprobe` spherical/stereo metadata.

- **Playback & Renderers**
  - Hardware decoding enabled by default (`auto-copy` on Linux for Wayland/X11 compatibility; `auto`/`d3d11va` on Windows).
  - Selectable renderers on Windows: OpenGL (VR Shader), OpenGL `gpu-next`, Vulkan `gpu-next`, D3D11 `gpu-next`, and **NVIDIA RTX Video Super Resolution** (`1×`/`1.5×`/`2×`) inside an embedded viewport.
  - Cross-platform upscaling presets (`ewa_lanczossharp`, `mitchell`, `spline36`, and GLSL CAS Sharpen / Deband hooks).
  - `.m3u8` / IPTV streams with custom User-Agent, HTTP Proxy, Referer, TLS verification toggle, and automatic playlist import/autoplay-next on stream error.
  - Aspect ratio, Stretch/Fill, Video Extend & Crop (by aspect ratio or pixels), Rotation (`0°`/`90°`/`180°`/`270°`), Horizontal/Vertical flip, and Deinterlacing.
  - Chapter markers and bookmark dots on the timeline, cached hover seek previews, Repeat Off/One/All, and playback speeds (`0.5×`–`4×`).

- **Organisation**
  - Collapsible right-hand drawer with **Library & Files** (directory browser, recursive `library.json` index, List & Thumbnail Grid views), **Playlist** (drag-to-reorder `⋮⋮`, `.m3u8` import/export), **Bookmarks** (saved frame thumbnails + camera angles), **History** (resume prompt + progress bars), and **Cast**.

- **Audio, Discs, Capture & System**
  - Audio track & output device selector, dedicated **Equalizer & Loudness** window (`dynaudnorm`, presets, `200%` max boost, `-500..+500 ms` primary delay), plus a rate-synced second audio output.
  - Subtitle track selector, external subtitle loading, position (`,` / `.`), delay, font, size (`0.5×`–`2×`), color, and background options.
  - DVD and Blu-ray menus with keyboard and mouse support (`mpv >= 0.42`).
  - Screenshots (`Alt+S`), configurable `4×4`/`5×5` Thumbnail Sheets (`Alt+T`), source clip recording (`Ctrl+Shift+R`), and current-view recording with muxed source audio (`Ctrl+R`).
  - DLNA/UPnP casting, OS media controls (MPRIS on Linux, SMTC on Windows), single-instance file forwarding, sleep/idle inhibitor, borderless resizable Picture-in-Picture (`Alt+P`), Media Info/Stats overlay (`I`), and **Dark / Light / Aero / VLC-like** themes.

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
- **Open:** `O` (File), `/` or `Ctrl+L` (URL / `.m3u8` stream), `Alt+O` (Folder), `Alt+D` (Disc menu)
- **Playback:** `Space` (Play/Pause), `Left`/`Right` (Seek ±5 s in Flat, or look in VR), `Shift+Left`/`Right` (Seek in VR), `F` or `Enter` (Fullscreen), `Alt+P` (Picture-in-Picture), `I` / `Ctrl+J` (Media Info / Stats)
- **Audio & Subtitles:** `M` (Mute), `Ctrl+Up`/`Down` (Volume ±5%), `,` / `.` (Move subtitles up/down)
- **VR Camera:** Drag video to look, `Scroll` to zoom (`Ctrl+Scroll` for volume in VR), `+`/`-` to zoom, `R` to recenter
- **Capture & Bookmarks:** `Alt+S` (Screenshot), `Alt+T` (Thumbnail sheet), `Ctrl+R` (Record view), `Ctrl+Shift+R` (Record source clip), `B` (Add scene bookmark)
- **Menus:** Top menu bar or right-click anywhere on the video (`Esc` closes popups/drawer/PiP or exits fullscreen)

### Thumbnail Sheets
Press **`Alt+T`** (or choose **File → Thumbnail sheet**) while playing a video to generate a `4×4` or `5×5` JPEG contact sheet in your capture folder (configured in **Settings → Capture & Casting**, defaults to your OS `Videos` folder).

### VR Filename & Metadata Detection
Filename tags (`360`, `vr360`, `180`, `vr180`, `fisheye`, `cubemap`, `c3x2`, `eac`, `cylindrical`, `sbs`, `tb`, `ou`) and `ffprobe` spherical/stereo metadata are detected automatically and can be overridden anytime from the **VR** menu or bottom-bar pill (remembered per file).

---

## Current Limitations

- **NVIDIA RTX VSR is Windows-only:** Linux uses `mpv` scalers and GLSL sharpen/deband shaders instead.
- **H.264 width > 4096 px:** Hardware decoders (NVIDIA NVDEC / Intel VAAPI) cap H.264 at 4096 px wide; wider H.264 files automatically fall back to multithreaded CPU decoding (use HEVC, VP9, or AV1 for >4K hardware decode).
- **Linux renderers:** Embedded `gpu-next` / Vulkan child viewports are currently Windows-only; Linux runs through `vo=libmpv` OpenGL.
- **Wayland PiP Always-on-Top:** Wayland compositors control window stacking, so some desktops require pinning via the compositor window menu (`Keep Above Others`).
- **DLNA Discovery on Linux:** Firewalls blocking UDP port `1900` / SSDP replies can prevent local renderers from appearing.
- **Malformatted MP4s:** `libmpv`'s `ffmpeg` demuxer may reject MP4 files with truncated/contradictory `STSZ`/`STSC`/`STCO` atoms that custom-splitter players tolerate.

---

## License

Orbit is licensed under the **GNU General Public License v3.0** — see [LICENSE](LICENSE) for details.
