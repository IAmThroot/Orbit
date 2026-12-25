//! Structured multi-layer media probing via a single `ffprobe` JSON call.
//!
//! Layers extracted:
//! - Layer 1: Container metadata (format, duration, bitrate)
//! - Layer 2: Video stream metadata (width, height, fps, pix_fmt, codec, SAR/DAR)
//! - Layer 3: Spatial metadata (spherical projection + stereo mode)
//! - Layer 4: Optional visual SBS/TB correlation (opt-in, low-confidence `Visual`)
//! - Layer 5: Audio metadata (codec, channels, layout, ambisonic hint)
//! - Layer 6: Confidence-ordered `DetectSource` (`Manual > Metadata > Visual > Filename > Unknown`)

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DetectSource {
    #[default]
    Unknown = 0,
    Filename = 1,
    Visual = 2,
    Metadata = 3,
    Manual = 4,
}

impl DetectSource {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            DetectSource::Manual => "Manual",
            DetectSource::Metadata => "Metadata",
            DetectSource::Visual => "Visual",
            DetectSource::Filename => "Filename",
            DetectSource::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaProbe {
    // Layer 1: Container
    pub format_name: String,
    pub duration: f64,
    pub bitrate: u64,
    // Layer 2: Video stream
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub pix_fmt: String,
    pub vcodec: String,
    pub sar: String,
    pub dar: String,
    // Layer 3 / 4 / 6: Spatial
    pub projection: i32,
    pub proj_source: DetectSource,
    pub stereo: i32,
    pub stereo_source: DetectSource,
    // Layer 5: Audio stream
    pub acodec: String,
    pub channels: u32,
    pub channel_layout: String,
    pub spatial_audio: bool,
    // Cache stamp
    pub probed: bool,
    pub probe_version: u8,
    pub size: u64,
    pub mtime: u64,
}

pub const PROBE_VERSION: u8 = 2;

impl MediaProbe {
    pub fn resolution_badge(&self) -> String {
        if self.width >= 7600 || self.height >= 4000 {
            "8K".to_string()
        } else if self.width >= 3800 || self.height >= 2000 {
            "4K".to_string()
        } else if self.height >= 1400 {
            "1440p".to_string()
        } else if self.height >= 1000 {
            "1080p".to_string()
        } else if self.height >= 700 {
            "720p".to_string()
        } else if self.height > 0 {
            format!("{}p", self.height)
        } else {
            String::new()
        }
    }

    pub fn codec_badge(&self) -> String {
        match self.vcodec.to_ascii_lowercase().as_str() {
            "hevc" | "h265" => "HEVC".to_string(),
            "h264" | "avc1" => "H264".to_string(),
            "av1" | "libaom-av1" | "libdav1d" => "AV1".to_string(),
            "vp9" => "VP9".to_string(),
            "vp8" => "VP8".to_string(),
            "mpeg2video" => "MPEG2".to_string(),
            "" => String::new(),
            other => other.to_ascii_uppercase(),
        }
    }

    pub fn is_4k_plus(&self) -> bool {
        self.width >= 3800 || self.height >= 2000
    }
}

/// Resolves `(projection, proj_source, stereo, stereo_source)` honoring
/// `Manual > Metadata > Visual > Filename > Unknown`.
pub fn resolve_vr(
    manual: Option<(i32, i32)>,
    meta_proj: i32,
    meta_stereo: i32,
    visual_stereo: i32,
    file_proj: i32,
    file_stereo: i32,
) -> (i32, DetectSource, i32, DetectSource) {
    if let Some((mp, ml)) = manual {
        return (mp, DetectSource::Manual, ml, DetectSource::Manual);
    }
    let (p, ps) = if meta_proj != 0 {
        (meta_proj, DetectSource::Metadata)
    } else if file_proj != 0 {
        (file_proj, DetectSource::Filename)
    } else {
        (0, DetectSource::Unknown)
    };
    let (l, ls) = if meta_stereo != 0 {
        (meta_stereo, DetectSource::Metadata)
    } else if visual_stereo != 0 {
        (visual_stereo, DetectSource::Visual)
    } else if file_stereo != 0 {
        (file_stereo, DetectSource::Filename)
    } else {
        (0, DetectSource::Unknown)
    };
    (p, ps, l, ls)
}

fn parse_rate(raw: &str) -> f32 {
    if let Some((num, den)) = raw.split_once('/') {
        let n: f32 = num.parse().unwrap_or(0.0);
        let d: f32 = den.parse().unwrap_or(1.0);
        if d > 0.0 {
            return n / d;
        }
    }
    raw.parse().unwrap_or(0.0)
}

/// Parses `ffprobe -v error -show_format -show_streams -of json` output.
pub fn parse_ffprobe_json(json: &str) -> Option<MediaProbe> {
    let v: Value = serde_json::from_str(json).ok()?;
    let mut out = MediaProbe {
        probed: true,
        probe_version: PROBE_VERSION,
        ..Default::default()
    };

    // Layer 1: container metadata
    if let Some(fmt) = v.get("format") {
        if let Some(fnm) = fmt.get("format_name").and_then(Value::as_str) {
            out.format_name = fnm.split(',').next().unwrap_or(fnm).to_ascii_uppercase();
        }
        if let Some(dur) = fmt.get("duration").and_then(Value::as_str) {
            out.duration = dur.parse().unwrap_or(0.0);
        }
        if let Some(br) = fmt.get("bit_rate").and_then(Value::as_str) {
            out.bitrate = br.parse().unwrap_or(0);
        }
    }

    let mut saw_video = false;
    let mut saw_audio = false;
    if let Some(streams) = v.get("streams").and_then(Value::as_array) {
        for s in streams {
            let kind = s.get("codec_type").and_then(Value::as_str).unwrap_or("");
            if kind == "video" && !saw_video {
                saw_video = true;
                // Layer 2: video stream
                out.width = s.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                out.height = s.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                out.vcodec = s.get("codec_name").and_then(Value::as_str).unwrap_or("").to_string();
                out.pix_fmt = s.get("pix_fmt").and_then(Value::as_str).unwrap_or("").to_string();
                out.sar = s.get("sample_aspect_ratio").and_then(Value::as_str).unwrap_or("").to_string();
                out.dar = s.get("display_aspect_ratio").and_then(Value::as_str).unwrap_or("").to_string();
                if let Some(fr) = s.get("r_frame_rate").and_then(Value::as_str) {
                    out.fps = parse_rate(fr);
                }
                if out.duration <= 0.0 {
                    if let Some(dur) = s.get("duration").and_then(Value::as_str) {
                        out.duration = dur.parse().unwrap_or(0.0);
                    }
                }
                // Layer 3: spatial metadata from side_data_list + tags
                if let Some(sd_list) = s.get("side_data_list").and_then(Value::as_array) {
                    for sd in sd_list {
                        let proj = sd.get("projection").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
                        let detected_p = if proj.contains("half equirect") || proj.contains("half-equirect") || proj.contains("hequirect") {
                            2
                        } else if proj.contains("equirect") {
                            1
                        } else if proj.contains("eac") || proj.contains("equi-angular") || proj.contains("equiangular") {
                            6
                        } else if proj.contains("cubemap") || proj.contains("cube map") {
                            4
                        } else if proj.contains("cylind") {
                            5
                        } else if proj.contains("fisheye") {
                            3
                        } else {
                            0
                        };
                        if detected_p != 0 && out.projection == 0 {
                            out.projection = detected_p;
                            out.proj_source = DetectSource::Metadata;
                        }
                        if let Some(stereo) = sd.get("stereo_mode").and_then(Value::as_str) {
                            let st = stereo.to_ascii_lowercase();
                            if st.contains("side by side")
                                || st.contains("side-by-side")
                                || st.contains("side_by_side")
                                || (st.contains("left") && st.contains("right"))
                                || st.contains("sbs")
                            {
                                out.stereo = 1;
                                out.stereo_source = DetectSource::Metadata;
                            } else if (st.contains("top") && st.contains("bottom"))
                                || (st.contains("over") && st.contains("under"))
                                || st.contains("tb")
                            {
                                out.stereo = 2;
                                out.stereo_source = DetectSource::Metadata;
                            }
                        }
                    }
                }
                if let Some(tags) = s.get("tags").and_then(Value::as_object) {
                    if out.projection == 0 {
                        for (k, val) in tags {
                            let kl = k.to_ascii_lowercase();
                            let vl = val.as_str().unwrap_or("").to_ascii_lowercase();
                            if kl.contains("projection") || kl.contains("spherical") || kl.contains("equirect") || kl.contains("vr") {
                                let p = if vl.contains("half equirect") || vl.contains("half-equirect") || vl.contains("hequirect") || vl.contains("vr180") || vl.contains("180") {
                                    2
                                } else if vl.contains("equirect") || vl.contains("vr360") || vl.contains("360") {
                                    1
                                } else if vl.contains("eac") || vl.contains("equi-angular") {
                                    6
                                } else if vl.contains("cubemap") || vl.contains("cube") {
                                    4
                                } else if vl.contains("cylind") {
                                    5
                                } else if vl.contains("fisheye") {
                                    3
                                } else {
                                    0
                                };
                                if p != 0 {
                                    out.projection = p;
                                    out.proj_source = DetectSource::Metadata;
                                    break;
                                }
                            }
                        }
                    }
                    if out.stereo == 0 {
                        if let Some(sm) = tags.get("stereo_mode").and_then(Value::as_str) {
                            let low = sm.to_ascii_lowercase();
                            if low.contains("side by side")
                                || low.contains("side-by-side")
                                || low.contains("side_by_side")
                                || low.contains("left_right")
                                || low.contains("right_left")
                                || low.contains("sbs")
                            {
                                out.stereo = 1;
                                out.stereo_source = DetectSource::Metadata;
                            } else if low.contains("top_bottom")
                                || low.contains("top-bottom")
                                || low.contains("top and bottom")
                                || low.contains("bottom_top")
                                || low.contains("tb")
                            {
                                out.stereo = 2;
                                out.stereo_source = DetectSource::Metadata;
                            }
                        }
                    }
                }
            } else if kind == "audio" && !saw_audio {
                saw_audio = true;
                // Layer 5: audio stream
                out.acodec = s.get("codec_name").and_then(Value::as_str).unwrap_or("").to_string();
                out.channels = s.get("channels").and_then(Value::as_u64).unwrap_or(0) as u32;
                out.channel_layout = s.get("channel_layout").and_then(Value::as_str).unwrap_or("").to_string();
                let layout_low = out.channel_layout.to_ascii_lowercase();
                let tag_spatial = s.get("tags").and_then(Value::as_object).is_some_and(|t| {
                    t.keys().any(|k| {
                        let lk = k.to_ascii_lowercase();
                        lk.contains("ambisonic") || lk.contains("spatial")
                    })
                });
                out.spatial_audio = layout_low.contains("ambisonic") || tag_spatial;
            }
        }
    }

    // If ffprobe found SBS stereo with a 2:1 full-width aspect ratio (e.g.
    // 3840x1920, 4096x2048, 5760x2880, 7680x3840) and no explicit projection
    // tag, infer VR180 (low-confidence Visual — never overrides Metadata/Manual).
    if out.projection == 0 && out.stereo == 1 && out.width >= 1920 && out.height > 0 {
        let ratio = out.width as f32 / out.height as f32;
        if (ratio - 2.0).abs() < 0.08 {
            out.projection = 2;
            out.proj_source = DetectSource::Visual;
        }
    }

    Some(out)
}

fn file_stamp(path: &str) -> (u64, u64) {
    match std::fs::metadata(path) {
        Ok(m) => {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            (m.len(), mt)
        }
        Err(_) => (0, 0),
    }
}

/// Runs a single `ffprobe` JSON call (Layers 1, 2, 3, 5) and, when opted in and
/// stereo is still unknown, runs Layer 4 grayscale frame correlation.
pub fn probe_file(path: &str, visual_stereo: bool) -> Option<MediaProbe> {
    if !Path::new(path).is_file() {
        return None;
    }
    let (size, mtime) = file_stamp(path);
    let mut child = crate::extras::bg_cmd("ffprobe")
        .args([
            "-v", "error",
            "-show_format",
            "-show_streams",
            "-of", "json",
            path,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.take(256 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
    let bytes = reader.join().unwrap_or_default();
    let mut probe = parse_ffprobe_json(&String::from_utf8_lossy(&bytes))?;
    probe.size = size;
    probe.mtime = mtime;

    // Layer 4: opt-in cheap stereo-only visual analysis (SBS / TB)
    if visual_stereo && probe.stereo == 0 && probe.width > 0 && probe.height > 0 {
        let seek = if probe.duration > 10.0 { probe.duration * 0.2 } else { 1.0 };
        let vis = detect_stereo_visual(path, seek);
        if vis != 0 {
            probe.stereo = vis;
            probe.stereo_source = DetectSource::Visual;
        }
    }
    if probe.projection == 0 && probe.stereo == 1 && probe.width >= 1920 && probe.height > 0 {
        let ratio = probe.width as f32 / probe.height as f32;
        if (ratio - 2.0).abs() < 0.08 {
            probe.projection = 2;
            probe.proj_source = DetectSource::Visual;
        }
    }

    Some(probe)
}

/// Pearson correlation between two equal-length byte slices (0.0 on flat images).
fn pearson_u8(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut sum_a = 0.0f64;
    let mut sum_b = 0.0f64;
    for i in 0..n {
        sum_a += a[i] as f64;
        sum_b += b[i] as f64;
    }
    let mean_a = sum_a / n as f64;
    let mean_b = sum_b / n as f64;
    let mut cov = 0.0f64;
    let mut var_a = 0.0f64;
    let mut var_b = 0.0f64;
    for i in 0..n {
        let da = a[i] as f64 - mean_a;
        let db = b[i] as f64 - mean_b;
        cov += da * db;
        var_a += da * da;
        var_b += db * db;
    }
    let denom = (var_a * var_b).sqrt();
    if denom < 1e-6 {
        0.0
    } else {
        (cov / denom) as f32
    }
}

/// Classifies a `64x32` grayscale frame as `1` (SBS), `2` (TB), or `0` (unknown).
pub fn classify_stereo_frame(frame: &[u8], w: usize, h: usize) -> i32 {
    if frame.len() < w * h || w < 2 || h < 2 {
        return 0;
    }
    let hw = w / 2;
    let hh = h / 2;
    let mut left = Vec::with_capacity(hw * h);
    let mut right = Vec::with_capacity(hw * h);
    for y in 0..h {
        let row = &frame[y * w..(y + 1) * w];
        left.extend_from_slice(&row[..hw]);
        right.extend_from_slice(&row[hw..hw * 2]);
    }
    let top = &frame[..hh * w];
    let bottom = &frame[hh * w..hh * 2 * w];

    let sbs = pearson_u8(&left, &right);
    let tb = pearson_u8(top, bottom);
    if sbs > 0.72 && sbs > tb + 0.12 {
        1
    } else if tb > 0.72 && tb > sbs + 0.12 {
        2
    } else {
        0
    }
}

fn detect_stereo_visual(path: &str, seek_sec: f64) -> i32 {
    const W: usize = 64;
    const H: usize = 32;
    let mut child = match crate::extras::bg_cmd("ffmpeg")
        .args([
            "-nostdin", "-v", "error",
            "-ss", &format!("{seek_sec:.1}"),
            "-i", path,
            "-frames:v", "1",
            "-vf", "scale=64:32,format=gray",
            "-f", "rawvideo",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return 0,
    };
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(W * H);
        if let Some(out) = stdout.as_mut() {
            let _ = out.take((W * H) as u64).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
    let buf = reader.join().unwrap_or_default();
    classify_stereo_frame(&buf, W, H)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_4k_vr180_sbs_hevc_json() {
        let sample = r#"{
            "format": { "format_name": "mov,mp4,m4a", "duration": "123.45", "bit_rate": "25000000" },
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "hevc",
                    "width": 4096,
                    "height": 2048,
                    "pix_fmt": "yuv420p10le",
                    "r_frame_rate": "60000/1001",
                    "sample_aspect_ratio": "1:1",
                    "display_aspect_ratio": "2:1",
                    "side_data_list": [
                        { "projection": "Half Equirectangular", "stereo_mode": "left_right" }
                    ]
                },
                {
                    "codec_type": "audio",
                    "codec_name": "aac",
                    "channels": 4,
                    "channel_layout": "ambisonic"
                }
            ]
        }"#;
        let p = parse_ffprobe_json(sample).unwrap();
        assert_eq!(p.format_name, "MOV");
        assert_eq!(p.width, 4096);
        assert_eq!(p.height, 2048);
        assert!(p.is_4k_plus());
        assert_eq!(p.resolution_badge(), "4K");
        assert_eq!(p.codec_badge(), "HEVC");
        assert_eq!(p.projection, 2);
        assert_eq!(p.proj_source, DetectSource::Metadata);
        assert_eq!(p.stereo, 1);
        assert_eq!(p.stereo_source, DetectSource::Metadata);
        assert!(p.spatial_audio);
        assert_eq!(p.channels, 4);
    }

    #[test]
    fn precedence_manual_over_metadata_over_visual_over_filename() {
        assert_eq!(
            resolve_vr(Some((0, 0)), 2, 1, 2, 1, 2),
            (0, DetectSource::Manual, 0, DetectSource::Manual)
        );
        assert_eq!(
            resolve_vr(None, 2, 0, 1, 1, 2),
            (2, DetectSource::Metadata, 1, DetectSource::Visual)
        );
        assert_eq!(
            resolve_vr(None, 0, 0, 0, 1, 2),
            (1, DetectSource::Filename, 2, DetectSource::Filename)
        );
    }

    #[test]
    fn parses_side_by_side_with_spaces() {
        let sample = r#"{
            "streams": [{
                "codec_type": "video",
                "codec_name": "h264",
                "width": 3840,
                "height": 1920,
                "side_data_list": [{ "projection": "equirectangular", "stereo_mode": "side by side" }]
            }]
        }"#;
        let p = parse_ffprobe_json(sample).unwrap();
        assert_eq!(p.projection, 1);
        assert_eq!(p.stereo, 1);
        assert_eq!(p.stereo_source, DetectSource::Metadata);
        assert!(p.is_4k_plus());
    }

    #[test]
    fn classifies_synthetic_sbs_frame() {
        let (w, h) = (64usize, 32usize);
        let mut frame = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..32 {
                let v = ((x * 7 + y * 3) % 255) as u8;
                frame[y * w + x] = v;
                frame[y * w + x + 32] = v; // identical right half
            }
        }
        assert_eq!(classify_stereo_frame(&frame, w, h), 1);
    }
}
