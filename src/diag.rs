//! Lightweight thread-safe diagnostic log ring buffer.
//!
//! Captures detailed startup system/hardware info plus key runtime warnings
//! and errors so users can copy them straight from *Settings → Advanced & Diagnostics*.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

const MAX_LINES: usize = 200;

fn buffer() -> &'static Mutex<VecDeque<String>> {
    static BUF: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    BUF.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LINES)))
}

/// Records a diagnostic line into the in-memory ring buffer and prints to stderr.
pub fn log(line: impl Into<String>) {
    let msg = line.into();
    eprintln!("{msg}");
    if let Ok(mut buf) = buffer().lock() {
        if buf.len() >= MAX_LINES {
            buf.pop_front();
        }
        buf.push_back(msg);
    }
}

#[cfg(target_os = "linux")]
fn system_details() -> Vec<String> {
    let mut lines = Vec::new();
    if let Ok(osrel) = std::fs::read_to_string("/etc/os-release") {
        if let Some(pretty) = osrel
            .lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
            .map(|v| v.trim_matches('"'))
        {
            lines.push(format!("distro: {pretty}"));
        }
    }
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".into());
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let x11 = std::env::var("DISPLAY").ok();
    lines.push(format!(
        "display: session={session} desktop={desktop} wayland={} x11={}",
        wayland.as_deref().unwrap_or("-"),
        x11.as_deref().unwrap_or("-")
    ));
    if let Ok(cpuinfo) = std::fs::read_to_string("/proc/cpuinfo") {
        let model = cpuinfo
            .lines()
            .find_map(|l| l.strip_prefix("model name"))
            .and_then(|r| r.split_once(':'))
            .map(|(_, v)| v.trim().to_string());
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
        if let Some(m) = model {
            lines.push(format!("cpu: {m} ({threads} threads)"));
        } else if threads > 0 {
            lines.push(format!("cpu: {threads} threads"));
        }
    }
    if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
        if let Some(kb) = meminfo
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))
            .and_then(|v| v.split_whitespace().next())
            .and_then(|n| n.parse::<f64>().ok())
        {
            lines.push(format!("ram: {:.1} GiB", kb / (1024.0 * 1024.0)));
        }
    }
    lines
}

#[cfg(target_os = "windows")]
fn system_details() -> Vec<String> {
    let mut lines = Vec::new();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    if let Ok(out) = crate::extras::bg_cmd("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "$os=(Get-CimInstance Win32_OperatingSystem); $cpu=(Get-CimInstance Win32_Processor | Select-Object -First 1); $cs=(Get-CimInstance Win32_ComputerSystem); \"distro: $($os.Caption) ($($os.Version))\"; \"cpu: $($cpu.Name)\"; \"ram_bytes: $($cs.TotalPhysicalMemory)\"",
        ])
        .output()
    {
        if out.status.success() {
            for raw in String::from_utf8_lossy(&out.stdout).lines() {
                let l = raw.trim();
                if let Some(bytes) = l.strip_prefix("ram_bytes: ").and_then(|s| s.trim().parse::<f64>().ok()) {
                    lines.push(format!("ram: {:.1} GiB", bytes / (1024.0 * 1024.0 * 1024.0)));
                } else if let Some(cpu) = l.strip_prefix("cpu: ") {
                    lines.push(format!("cpu: {} ({threads} threads)", cpu.trim()));
                } else if !l.is_empty() {
                    lines.push(l.to_string());
                }
            }
        }
    }
    lines.push("display: Windows Desktop (Win32)".to_string());
    lines
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_details() -> Vec<String> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    vec![format!("cpu: {threads} threads")]
}

/// Seeds the buffer with startup system and tool availability info.
pub fn seed_system_info(hw_summary: &str, ffmpeg_ok: bool, ffprobe_ok: bool) {
    log(format!(
        "=== Orbit v{} ({} / {}) ===",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    for line in system_details() {
        log(line);
    }
    log(format!("gpu/hw_detect: {hw_summary}"));
    log(format!(
        "tools: ffmpeg={} ffprobe={}",
        if ffmpeg_ok { "found" } else { "missing" },
        if ffprobe_ok { "found" } else { "missing" }
    ));
}

/// Returns all buffered diagnostic lines joined by newlines.
pub fn snapshot() -> String {
    buffer()
        .lock()
        .map(|b| b.iter().cloned().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}
