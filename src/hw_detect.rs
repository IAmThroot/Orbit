//! Hardware and OS auto-detection for safe, optimal playback defaults.
//!
//! Runs once per startup (and caches the result) so Orbit always boots with a
//! renderer and hardware-decoding profile known to be stable for the detected
//! OS and GPU—avoiding Windows embedded-child `STATUS_ACCESS_VIOLATION` crashes
//! and unsupported RTX VSR loops on non-RTX GPUs (e.g. GTX 1660 Ti).

use crate::{extras::Prefs, mpv::Mpv};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuVendor {
    Nvidia { rtx: bool, name: String },
    Amd { name: String },
    Intel { name: String },
    Unknown { name: String },
}

impl GpuVendor {
    pub fn display_name(&self) -> &str {
        match self {
            GpuVendor::Nvidia { name, .. }
            | GpuVendor::Amd { name }
            | GpuVendor::Intel { name }
            | GpuVendor::Unknown { name } => name,
        }
    }

    pub fn is_rtx(&self) -> bool {
        matches!(self, GpuVendor::Nvidia { rtx: true, .. })
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct HwProfile {
    pub os: &'static str,
    pub gpu: GpuVendor,
    pub renderer_idx: i32,
    pub hwdec: &'static str,
    pub upscaler_idx: i32,
    pub rtx_vsr: bool,
    pub rtx_vsr_capable: bool,
    pub summary: String,
}

impl HwProfile {
    /// Applies the auto-detected profile to both `mpv` and `Prefs`.
    pub fn apply(&self, player: &Mpv, prefs: &mut Prefs) {
        prefs.renderer_idx = self.renderer_idx;
        prefs.rtx_vsr = self.rtx_vsr;
        prefs.upscaler_idx = self.upscaler_idx;
        player.command(&["set", "hwdec", self.hwdec]);
        crate::extras::apply_upscaler(player, self.upscaler_idx);
    }
}

static CACHED: OnceLock<HwProfile> = OnceLock::new();

/// Returns the cached hardware profile, detecting it on first call.
pub fn detect_cached() -> &'static HwProfile {
    CACHED.get_or_init(detect)
}

/// Detects the current OS and GPU and returns the recommended playback profile.
pub fn detect() -> HwProfile {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "other"
    };
    let gpu = detect_gpu();
    recommend_profile(os, gpu)
}

/// Pure classifier mapping a raw GPU adapter name to a [`GpuVendor`].
pub fn classify_gpu_name(raw: &str) -> GpuVendor {
    let name = raw.trim().to_string();
    let lower = name.to_ascii_lowercase();
    if lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("gtx")
        || lower.contains("rtx")
        || lower.contains("quadro")
    {
        // RTX VSR requires Turing RTX (20-series) or newer Tensor-core GPUs.
        // Explicitly exclude GTX cards (e.g. GTX 1660 Ti).
        let rtx = lower.contains("rtx") && !lower.contains("gtx");
        GpuVendor::Nvidia { rtx, name }
    } else if lower.contains("amd") || lower.contains("radeon") || lower.contains("ati ") {
        GpuVendor::Amd { name }
    } else if lower.contains("intel")
        || lower.contains("uhd")
        || lower.contains("iris")
        || lower.contains("arc ")
    {
        GpuVendor::Intel { name }
    } else {
        GpuVendor::Unknown {
            name: if name.is_empty() {
                "Unknown GPU".to_string()
            } else {
                name
            },
        }
    }
}

/// Picks the best discrete GPU when multiple adapters are reported (e.g. iGPU + dGPU).
fn pick_primary_gpu(names: &[String]) -> GpuVendor {
    let parsed: Vec<GpuVendor> = names
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(classify_gpu_name)
        .collect();
    if parsed.is_empty() {
        return GpuVendor::Unknown {
            name: "Unknown GPU".to_string(),
        };
    }
    // Prefer RTX -> non-RTX NVIDIA -> AMD -> Intel -> Unknown.
    for g in &parsed {
        if g.is_rtx() {
            return g.clone();
        }
    }
    for g in &parsed {
        if matches!(g, GpuVendor::Nvidia { .. }) {
            return g.clone();
        }
    }
    for g in &parsed {
        if matches!(g, GpuVendor::Amd { .. }) {
            return g.clone();
        }
    }
    for g in &parsed {
        if matches!(g, GpuVendor::Intel { .. }) {
            return g.clone();
        }
    }
    parsed[0].clone()
}

/// Computes the recommended startup profile for an `(os, gpu)` pair.
pub fn recommend_profile(os: &'static str, gpu: GpuVendor) -> HwProfile {
    let rtx_vsr_capable = os == "windows" && gpu.is_rtx();
    // Always default to the in-process OpenGL (VR Shader) renderer at startup:
    // - On Linux, vo=libmpv is the only native renderer.
    // - On Windows, the embedded `wid` child HWND (vo=gpu-next) is prone to
    //   STATUS_ACCESS_VIOLATION and menu-layering conflicts, whereas OpenGL
    //   (VR Shader) with hwdec=auto is stable for both flat and VR video.
    let renderer_idx = 0;
    let rtx_vsr = false;
    let upscaler_idx = 0;
    let hwdec = match os {
        // On Linux (Wayland/X11), vo=libmpv lacks a native display handle for
        // zero-copy VAAPI/NVDEC interop, so auto-copy is required for smooth 2K/4K/8K.
        "linux" => "auto-copy",
        "windows" => "auto",
        _ => "auto",
    };

    let os_label = match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "macOS",
        _ => "OS",
    };
    let vsr_note = if os == "windows" {
        if rtx_vsr_capable {
            " · RTX VSR supported (manual)"
        } else {
            " · RTX VSR unsupported"
        }
    } else {
        ""
    };
    let summary = format!(
        "{os_label} · {} → OpenGL (VR Shader), hwdec={hwdec}{vsr_note}",
        gpu.display_name()
    );

    HwProfile {
        os,
        gpu,
        renderer_idx,
        hwdec,
        upscaler_idx,
        rtx_vsr,
        rtx_vsr_capable,
        summary,
    }
}

#[cfg(target_os = "windows")]
fn detect_gpu() -> GpuVendor {
    // Prefer PowerShell Get-CimInstance (works on Windows 10 and 11 24H2+ where wmic is removed).
    if let Ok(out) = crate::extras::bg_cmd("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_VideoController).Name",
        ])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let names: Vec<String> = text.lines().map(|l| l.trim().to_string()).collect();
            let g = pick_primary_gpu(&names);
            if !matches!(g, GpuVendor::Unknown { .. }) {
                return g;
            }
        }
    }
    // Fallback to wmic on older Windows builds.
    if let Ok(out) = crate::extras::bg_cmd("wmic")
        .args(["path", "win32_VideoController", "get", "Name"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let names: Vec<String> = text
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("name"))
                .map(|l| l.to_string())
                .collect();
            return pick_primary_gpu(&names);
        }
    }
    GpuVendor::Unknown {
        name: "Unknown GPU".to_string(),
    }
}

#[cfg(target_os = "linux")]
fn detect_gpu() -> GpuVendor {
    let mut names = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let s = fname.to_string_lossy();
            if !s.starts_with("card") || s.contains('-') {
                continue;
            }
            let vendor_path = entry.path().join("device/vendor");
            if let Ok(v) = std::fs::read_to_string(vendor_path) {
                let code = v.trim().to_ascii_lowercase();
                let mapped = match code.as_str() {
                    "0x10de" => "NVIDIA GPU",
                    "0x1002" => "AMD GPU",
                    "0x8086" => "Intel GPU",
                    _ => continue,
                };
                names.push(mapped.to_string());
            }
        }
    }
    if names.is_empty() {
        return GpuVendor::Unknown {
            name: "Unknown GPU".to_string(),
        };
    }
    pick_primary_gpu(&names)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn detect_gpu() -> GpuVendor {
    GpuVendor::Unknown {
        name: "Unknown GPU".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtx_1660_ti_is_non_rtx_nvidia() {
        let g = classify_gpu_name("NVIDIA GeForce GTX 1660 Ti");
        assert_eq!(
            g,
            GpuVendor::Nvidia {
                rtx: false,
                name: "NVIDIA GeForce GTX 1660 Ti".to_string(),
            }
        );
        let p = recommend_profile("windows", g);
        assert_eq!(p.renderer_idx, 0);
        assert_eq!(p.hwdec, "auto");
        assert!(!p.rtx_vsr);
        assert!(!p.rtx_vsr_capable);
    }

    #[test]
    fn rtx_4070_windows_marks_vsr_capable_but_starts_safe() {
        let g = classify_gpu_name("NVIDIA GeForce RTX 4070");
        assert!(g.is_rtx());
        let p = recommend_profile("windows", g);
        assert_eq!(p.renderer_idx, 0);
        assert_eq!(p.hwdec, "auto");
        assert!(!p.rtx_vsr);
        assert!(p.rtx_vsr_capable);
    }

    #[test]
    fn linux_uses_auto_copy_and_opengl() {
        let g = classify_gpu_name("AMD Radeon RX 7800 XT");
        let p = recommend_profile("linux", g);
        assert_eq!(p.renderer_idx, 0);
        assert_eq!(p.hwdec, "auto-copy");
        assert!(!p.rtx_vsr_capable);
    }

    #[test]
    fn picks_discrete_gpu_over_integrated() {
        let names = vec![
            "Intel(R) UHD Graphics 630".to_string(),
            "NVIDIA GeForce GTX 1660 Ti".to_string(),
        ];
        let g = pick_primary_gpu(&names);
        assert!(matches!(g, GpuVendor::Nvidia { rtx: false, .. }));
    }
}
