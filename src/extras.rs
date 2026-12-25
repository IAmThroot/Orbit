//! Settings, second audio output, seek previews and metadata detection.
use crate::{library::data_dir, mpv::Mpv};
use serde::Deserialize;
use std::process::{Child, Command, Stdio};

pub const HWDEC_OPTS: &[&str] = &["auto-copy", "vaapi-copy", "nvdec-copy", "auto", "no", "vaapi", "nvdec", "d3d11va"];
pub const DEINT_OPTS: &[&str] = &["no", "yes"];
pub const BRIGHT_OPTS: &[&str] = &["-20", "-10", "0", "10", "20"];
pub const CONTRAST_OPTS: &[&str] = &["-20", "-10", "0", "10", "20"];
pub const SAT_OPTS: &[&str] = &["-30", "-15", "0", "15", "30"];
pub const SUB_SCALE_OPTS: &[&str] = &["0.5", "0.75", "1", "1.25", "1.5", "2"];
pub const SUB_DELAY_OPTS: &[&str] = &["-2", "-1", "-0.5", "0", "0.5", "1", "2"];
pub const SUB_FONT_OPTS: &[&str] = &["Sans", "Serif", "Monospace"];
pub const SUB_COLOR_OPTS: &[&str] = &["White", "Black", "Red", "Yellow", "Green", "Blue"];
pub const SUB_COLOR_HEX: &[&str] = &["#FFFFFF", "#000000", "#FF3B30", "#FFD60A", "#34C759", "#0A84FF"];
pub const SUB_BG_OPTS: &[&str] = &["Transparent", "Black", "White", "Translucent"];
pub const SUB_BG_HEX: &[&str] = &["#00000000", "#FF000000", "#FFFFFFFF", "#80000000"];
pub const UPSCALER_OPTS: &[&str] = &[
    "Off",
    "Sharp (ewa_lanczossharp)",
    "Mitchell (balanced)",
    "Spline36 (crisp)",
    "CAS Sharpen (GLSL)",
    "Deband + Sharpen (GLSL)",
];
pub const DELAY_STEPS_MS: &[i32] = &[0, 25, 50, 100, 150, 200, 300, -25, -50, -100, -150, -200];
pub const THEME_OPTS: &[&str] = &["Dark", "Light", "Aero", "VLC-like"];
pub const PROJ_DEFAULT_OPTS: &[&str] = &[
    "Auto-detect",
    "Flat",
    "360°",
    "180°",
    "Fisheye 180°",
    "Cubemap 3×2",
    "Cylindrical",
    "EAC 3×2 (YouTube)",
];
pub const FISHEYE_FOV_OPTS: &[&str] = &["180°", "190°", "200°", "220°"];
pub const FISHEYE_FOV_RADS: &[f32] = &[
    std::f32::consts::PI,
    190.0_f32.to_radians(),
    200.0_f32.to_radians(),
    220.0_f32.to_radians(),
];
pub const FOV_OPTS: &[&str] = &["60°", "75°", "90°", "105°", "120°", "132° (Max)"];
pub const FOV_RADS: &[f32] = &[1.047, 1.309, 1.571, 1.833, 2.094, 2.3];
pub const SENS_OPTS: &[&str] = &["0.5×", "1×", "1.5×", "2×"];
pub const SENS_VALS: &[f32] = &[0.5, 1.0, 1.5, 2.0];
pub const INVERT_Y_OPTS: &[&str] = &["No", "Yes"];
pub const SHEET_GRID_OPTS: &[&str] = &["4×4", "5×5"];
pub const VSR_MODE_OPTS: &[&str] = &["Off", "On (flat video)"];
pub const VSR_SCALE_OPTS: &[&str] = &["1×", "1.5×", "2×"];
pub const VSR_SCALE_VALS: &[&str] = &["1", "1.5", "2"];
pub const RENDERER_OPTS: &[&str] = &[
    "OpenGL (VR Shader)",
    "OpenGL gpu-next",
    "Vulkan gpu-next",
    "D3D11 gpu-next (Windows)",
    "D3D11 + RTX VSR (Windows)",
];

const MPV_SETTINGS: &[&str] = &[
    "hwdec",
    "deinterlace",
    "brightness",
    "contrast",
    "saturation",
    "sub-scale",
    "sub-delay",
    "sub-pos",
    "sub-font",
    "sub-color",
    "sub-back-color",
    "audio-device",
];

// Lightweight single-pass contrast-adaptive sharpening GLSL hook for mpv.
const ORBIT_CAS_GLSL: &str = r#"//!HOOK MAIN
//!BIND HOOKED
//!DESC Orbit Contrast-Adaptive Sharpen
vec4 hook() {
    vec2 px = HOOKED_pt;
    vec3 c = HOOKED_tex(HOOKED_pos).rgb;
    vec3 n = HOOKED_tex(HOOKED_pos + vec2(0.0, -px.y)).rgb;
    vec3 s = HOOKED_tex(HOOKED_pos + vec2(0.0,  px.y)).rgb;
    vec3 e = HOOKED_tex(HOOKED_pos + vec2( px.x, 0.0)).rgb;
    vec3 w = HOOKED_tex(HOOKED_pos + vec2(-px.x, 0.0)).rgb;
    vec3 blur = (n + s + e + w) * 0.25;
    vec3 sharp = clamp(c + (c - blur) * 0.45, 0.0, 1.0);
    return vec4(sharp, 1.0);
}
"#;

pub fn apply_upscaler(player: &Mpv, idx: i32) {
    let shader_dir = data_dir().join("shaders");
    let shader_path = shader_dir.join("orbit_cas.glsl");
    match idx {
        1 => {
            player.command(&["set", "scale", "ewa_lanczossharp"]);
            player.command(&["set", "deband", "no"]);
            player.command(&["change-list", "glsl-shaders", "clr", ""]);
        }
        2 => {
            player.command(&["set", "scale", "mitchell"]);
            player.command(&["set", "deband", "no"]);
            player.command(&["change-list", "glsl-shaders", "clr", ""]);
        }
        3 => {
            player.command(&["set", "scale", "spline36"]);
            player.command(&["set", "deband", "no"]);
            player.command(&["change-list", "glsl-shaders", "clr", ""]);
        }
        4 | 5 => {
            let _ = std::fs::create_dir_all(&shader_dir);
            let _ = std::fs::write(&shader_path, ORBIT_CAS_GLSL);
            player.command(&["set", "scale", "ewa_lanczossharp"]);
            player.command(&["set", "deband", if idx == 5 { "yes" } else { "no" }]);
            player.command(&["change-list", "glsl-shaders", "set", &shader_path.to_string_lossy()]);
        }
        _ => {
            player.command(&["set", "scale", "bilinear"]);
            player.command(&["set", "deband", "no"]);
            player.command(&["change-list", "glsl-shaders", "clr", ""]);
        }
    }
}

#[derive(Deserialize)]
struct TrackJson {
    id: i32,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    lang: String,
    #[serde(default)]
    selected: bool,
}

#[derive(Deserialize)]
struct PlaylistEntryJson {
    #[serde(default)]
    filename: String,
    #[serde(default)]
    title: String,
}

/// Reads mpv's parsed playlist entries (e.g. from .m3u / .m3u8 IPTV playlists).
pub fn mpv_playlist(player: &Mpv) -> Vec<(String, String)> {
    let raw = player.text("playlist");
    let list: Vec<PlaylistEntryJson> = serde_json::from_str(&raw).unwrap_or_default();
    list.into_iter()
        .filter(|e| !e.filename.is_empty())
        .map(|e| (e.title, e.filename))
        .collect()
}

pub fn tracks(player: &Mpv, want_kind: &str) -> Vec<(i32, String, bool)> {
    tracks_from_raw(&player.text("track-list"), want_kind)
}

pub fn tracks_from_raw(raw: &str, want_kind: &str) -> Vec<(i32, String, bool)> {
    let list: Vec<TrackJson> = serde_json::from_str(raw).unwrap_or_default();
    list.into_iter()
        .filter(|t| t.kind == want_kind)
        .map(|t| {
            let mut label = format!("Track {}", t.id);
            if !t.lang.is_empty() && !t.title.is_empty() {
                label = format!("{} — {} ({})", label, t.title, t.lang);
            } else if !t.title.is_empty() {
                label = format!("{} — {}", label, t.title);
            } else if !t.lang.is_empty() {
                label = format!("{} ({})", label, t.lang);
            }
            (t.id, label, t.selected)
        })
        .collect()
}

pub struct Prefs {
    pub theme: i32,
    pub default_projection: i32,
    pub default_fov_idx: i32,
    pub sens_idx: i32,
    pub invert_y: bool,
    pub fisheye_fov_idx: i32,
    pub swap_eyes: bool,
    pub vr_roll_deg: f32,
    pub vr_ipd: f32,
    pub sheet_grid: i32,
    pub rtx_vsr: bool,
    pub rtx_vsr_scale_idx: i32,
    pub renderer_idx: i32,
    pub upscaler_idx: i32,
    pub capture_dir: String,
    pub keep_history: bool,
    pub visual_stereo_detect: bool,
    pub clear_history_on_exit: bool,
    pub show_welcome: bool,
    pub eq_preset_idx: i32,
    pub eq_bands: [f32; 5],
    pub loudness_norm: bool,
    pub primary_audio_delay_ms: i32,
    pub tls_verify_off: bool,
    pub stream_user_agent: String,
    pub stream_proxy: String,
    pub stream_referer: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            theme: 0,
            default_projection: 0,
            default_fov_idx: 5, // 132° (all zoomed out)
            sens_idx: 1,        // 1×
            invert_y: false,
            fisheye_fov_idx: 0,
            swap_eyes: false,
            vr_roll_deg: 0.0,
            vr_ipd: 0.0,
            sheet_grid: 0,      // 4×4
            rtx_vsr: false,
            rtx_vsr_scale_idx: 2, // 2×
            renderer_idx: 0,      // OpenGL (VR Shader)
            upscaler_idx: 0,
            capture_dir: crate::library::default_videos_dir().to_string_lossy().into_owned(),
            keep_history: true,
            visual_stereo_detect: false,
            clear_history_on_exit: false,
            show_welcome: true,
            eq_preset_idx: 0,
            eq_bands: [0.0; 5],
            loudness_norm: false,
            primary_audio_delay_ms: 0,
            tls_verify_off: false,
            stream_user_agent: String::new(),
            stream_proxy: String::new(),
            stream_referer: String::new(),
        }
    }
}

impl Prefs {
    pub fn fov_rad(&self) -> f32 {
        FOV_RADS.get(self.default_fov_idx.max(0) as usize).copied().unwrap_or(2.3)
    }
    pub fn mouse_sens(&self) -> f32 {
        SENS_VALS.get(self.sens_idx.max(0) as usize).copied().unwrap_or(1.0)
    }
    pub fn grid_dim(&self) -> u32 {
        if self.sheet_grid == 1 { 5 } else { 4 }
    }
    pub fn fisheye_fov_rad(&self) -> f32 {
        FISHEYE_FOV_RADS
            .get(self.fisheye_fov_idx.max(0) as usize)
            .copied()
            .unwrap_or(std::f32::consts::PI)
    }
    pub fn vsr_scale(&self) -> &'static str {
        VSR_SCALE_VALS.get(self.rtx_vsr_scale_idx.max(0) as usize).copied().unwrap_or("2")
    }
    pub fn capture_path(&self) -> std::path::PathBuf {
        let p = std::path::PathBuf::from(&self.capture_dir);
        if p.is_dir() { p } else { crate::library::default_videos_dir() }
    }
}

#[derive(Deserialize)]
struct AudioDeviceJson {
    name: String,
    #[serde(default)]
    description: String,
}

pub fn audio_devices(player: &Mpv) -> Vec<(String, String)> {
    let raw = player.text("audio-device-list");
    let parsed: Vec<AudioDeviceJson> = serde_json::from_str(&raw).unwrap_or_default();
    parsed
        .into_iter()
        .filter(|d| d.name != "auto")
        .map(|d| {
            let label = if d.description.is_empty() {
                d.name.clone()
            } else {
                d.description
            };
            (d.name, label)
        })
        .collect()
}

pub fn index_of(opts: &[&str], value: &str) -> i32 {
    opts.iter()
        .position(|c| *c == value || c.parse::<f64>().ok().is_some_and(|x| value.parse::<f64>().ok() == Some(x)))
        .unwrap_or(0) as i32
}

pub fn load_settings(player: &Mpv, second: &mut Second, prefs: &mut Prefs) {
    let text = std::fs::read_to_string(data_dir().join("settings.tsv")).unwrap_or_default();
    let v2 = crate::library::is_v2(&text);
    for (name, raw_value) in text.lines().filter_map(|l| l.split_once('\t')) {
        let unescaped;
        let value: &str = if v2 {
            unescaped = crate::library::unescape_field(raw_value);
            &unescaped
        } else {
            raw_value
        };
        match name {
            "second-audio-delay-ms" => {
                if let Ok(ms) = value.parse::<i32>() {
                    second.delay_ms = ms;
                }
            }
            "theme" => {
                if let Ok(t) = value.parse::<i32>() {
                    prefs.theme = t.clamp(0, THEME_OPTS.len() as i32 - 1);
                }
            }
            "default-projection" => {
                if let Ok(p) = value.parse::<i32>() {
                    prefs.default_projection = p.clamp(0, PROJ_DEFAULT_OPTS.len() as i32 - 1);
                }
            }
            "default-fov" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.default_fov_idx = v.clamp(0, FOV_OPTS.len() as i32 - 1);
                }
            }
            "mouse-sens" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.sens_idx = v.clamp(0, SENS_OPTS.len() as i32 - 1);
                }
            }
            "invert-y" => {
                prefs.invert_y = value == "1" || value == "yes";
            }
            "fisheye-fov" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.fisheye_fov_idx = v.clamp(0, FISHEYE_FOV_OPTS.len() as i32 - 1);
                }
            }
            "swap-eyes" => {
                prefs.swap_eyes = value == "1" || value == "yes";
            }
            "vr-roll" => {
                if let Ok(v) = value.parse::<f32>() {
                    prefs.vr_roll_deg = v;
                }
            }
            "vr-ipd" => {
                if let Ok(v) = value.parse::<f32>() {
                    prefs.vr_ipd = v.clamp(-0.1, 0.1);
                }
            }
            "second-device" => {
                if !value.is_empty() {
                    second.set_device(Some(value.to_string()));
                }
            }
            "sheet-grid" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.sheet_grid = v.clamp(0, SHEET_GRID_OPTS.len() as i32 - 1);
                }
            }
            "rtx-vsr" => {
                prefs.rtx_vsr = value == "1" || value == "yes";
                if prefs.rtx_vsr && prefs.renderer_idx == 0 {
                    prefs.renderer_idx = 4;
                }
            }
            "rtx-vsr-scale" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.rtx_vsr_scale_idx = v.clamp(0, VSR_SCALE_OPTS.len() as i32 - 1);
                }
            }
            "renderer" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.renderer_idx = v.clamp(0, RENDERER_OPTS.len() as i32 - 1);
                    prefs.rtx_vsr = prefs.renderer_idx == 4;
                }
            }
            "upscaler" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.upscaler_idx = v.clamp(0, UPSCALER_OPTS.len() as i32 - 1);
                    apply_upscaler(player, prefs.upscaler_idx);
                }
            }
            "capture-dir" => {
                if !value.is_empty() {
                    prefs.capture_dir = value.to_string();
                }
            }
            "keep-history" => {
                prefs.keep_history = value == "1" || value == "yes";
            }
            "visual-stereo-detect" => {
                prefs.visual_stereo_detect = value == "1" || value == "yes";
            }
            "clear-history-exit" => {
                prefs.clear_history_on_exit = value == "1" || value == "yes";
            }
            "show-welcome" => {
                prefs.show_welcome = value == "1" || value == "yes";
            }
            "eq-preset" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.eq_preset_idx = v.clamp(0, EQ_PRESET_OPTS.len() as i32 - 1);
                    prefs.eq_bands = eq_preset_bands(prefs.eq_preset_idx);
                }
            }
            "eq-bands" => {
                let mut bands = [0.0f32; 5];
                for (i, part) in value.split(',').take(5).enumerate() {
                    if let Ok(g) = part.trim().parse::<f32>() {
                        bands[i] = g.clamp(-12.0, 12.0);
                    }
                }
                prefs.eq_bands = bands;
            }
            "loudness-norm" => {
                prefs.loudness_norm = value == "1" || value == "yes";
            }
            "primary-audio-delay-ms" => {
                if let Ok(v) = value.parse::<i32>() {
                    prefs.primary_audio_delay_ms = v.clamp(-500, 500);
                    player.command(&["set", "audio-delay", &format!("{:.3}", v as f64 / 1000.0)]);
                }
            }
            "tls-verify-off" => {
                prefs.tls_verify_off = value == "1" || value == "yes";
                player.command(&["set", "tls-verify", if prefs.tls_verify_off { "no" } else { "yes" }]);
            }
            "stream-ua" => {
                prefs.stream_user_agent = value.to_string();
                if !value.is_empty() { player.command(&["set", "user-agent", value]); }
            }
            "stream-proxy" => {
                prefs.stream_proxy = value.to_string();
                if !value.is_empty() { player.command(&["set", "http-proxy", value]); }
            }
            "stream-referer" => {
                prefs.stream_referer = value.to_string();
                if !value.is_empty() { player.command(&["set", "referrer", value]); }
            }
            _ => player.command(&["set", name, value]),
        }
    }
}

pub fn save_settings(player: &Mpv, second: &Second, prefs: &Prefs) {
    let mut text: String = format!("{}\n", crate::library::TSV_HEADER);
    text.push_str(&MPV_SETTINGS
        .iter()
        .map(|n| format!("{n}\t{}\n", crate::library::escape_field(&player.text(n))))
        .collect::<String>());
    text.push_str(&format!("second-audio-delay-ms\t{}\n", second.delay_ms));
    text.push_str(&format!("theme\t{}\n", prefs.theme));
    text.push_str(&format!("default-projection\t{}\n", prefs.default_projection));
    text.push_str(&format!("default-fov\t{}\n", prefs.default_fov_idx));
    text.push_str(&format!("mouse-sens\t{}\n", prefs.sens_idx));
    text.push_str(&format!("invert-y\t{}\n", if prefs.invert_y { 1 } else { 0 }));
    text.push_str(&format!("sheet-grid\t{}\n", prefs.sheet_grid));
    text.push_str(&format!("rtx-vsr\t{}\n", if prefs.rtx_vsr { 1 } else { 0 }));
    text.push_str(&format!("rtx-vsr-scale\t{}\n", prefs.rtx_vsr_scale_idx));
    text.push_str(&format!("renderer\t{}\n", prefs.renderer_idx));
    text.push_str(&format!("upscaler\t{}\n", prefs.upscaler_idx));
    text.push_str(&format!("capture-dir\t{}\n", crate::library::escape_field(&prefs.capture_dir)));
    text.push_str(&format!("keep-history\t{}\n", if prefs.keep_history { 1 } else { 0 }));
    text.push_str(&format!("visual-stereo-detect\t{}\n", if prefs.visual_stereo_detect { 1 } else { 0 }));
    text.push_str(&format!("clear-history-exit\t{}\n", if prefs.clear_history_on_exit { 1 } else { 0 }));
    text.push_str(&format!("show-welcome\t{}\n", if prefs.show_welcome { 1 } else { 0 }));
    text.push_str(&format!("eq-preset\t{}\n", prefs.eq_preset_idx));
    text.push_str(&format!(
        "eq-bands\t{:.1},{:.1},{:.1},{:.1},{:.1}\n",
        prefs.eq_bands[0], prefs.eq_bands[1], prefs.eq_bands[2], prefs.eq_bands[3], prefs.eq_bands[4]
    ));
    text.push_str(&format!("loudness-norm\t{}\n", if prefs.loudness_norm { 1 } else { 0 }));
    text.push_str(&format!("primary-audio-delay-ms\t{}\n", prefs.primary_audio_delay_ms));
    text.push_str(&format!("tls-verify-off\t{}\n", if prefs.tls_verify_off { 1 } else { 0 }));
    text.push_str(&format!("stream-ua\t{}\n", crate::library::escape_field(&prefs.stream_user_agent)));
    text.push_str(&format!("stream-proxy\t{}\n", crate::library::escape_field(&prefs.stream_proxy)));
    text.push_str(&format!("stream-referer\t{}\n", crate::library::escape_field(&prefs.stream_referer)));
    text.push_str(&format!("fisheye-fov\t{}\n", prefs.fisheye_fov_idx));
    text.push_str(&format!("swap-eyes\t{}\n", if prefs.swap_eyes { 1 } else { 0 }));
    text.push_str(&format!("vr-roll\t{}\n", prefs.vr_roll_deg));
    text.push_str(&format!("vr-ipd\t{}\n", prefs.vr_ipd));
    text.push_str(&format!("second-device\t{}\n", crate::library::escape_field(second.device.as_deref().unwrap_or(""))));
    if let Err(e) = crate::library::write_atomic(&data_dir().join("settings.tsv"), &text) {
        eprintln!("orbit: failed to save settings.tsv: {e}");
    }
}

/// Coalesces settings saves: hot paths (key repeat) only mark dirty;
/// the UI timer flushes at most once per 500 ms, exits flush always.
pub struct SettingsSaver {
    dirty: std::sync::atomic::AtomicBool,
    last_flush: std::sync::Mutex<std::time::Instant>,
}

impl SettingsSaver {
    pub fn new() -> Self {
        SettingsSaver {
            dirty: std::sync::atomic::AtomicBool::new(false),
            last_flush: std::sync::Mutex::new(std::time::Instant::now() - std::time::Duration::from_secs(1)),
        }
    }
    pub fn request(&self) {
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    /// Flushes if dirty (and due, unless `force`). Returns true if written.
    pub fn flush_if_due(&self, player: &Mpv, second: &Second, prefs: &Prefs, force: bool) -> bool {
        if !self.dirty.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        {
            let mut last = self.last_flush.lock().unwrap_or_else(|e| e.into_inner());
            if !force && last.elapsed() < std::time::Duration::from_millis(500) {
                return false;
            }
            *last = std::time::Instant::now();
        }
        save_settings(player, second, prefs);
        self.dirty.store(false, std::sync::atomic::Ordering::Relaxed);
        true
    }
}

impl Default for SettingsSaver {
    fn default() -> Self {
        Self::new()
    }
}

pub fn apply_setting(key: &str, idx: i32, player: &Mpv, second: &mut Second, prefs: &mut Prefs, saver: &SettingsSaver) {
    let i = idx.max(0) as usize;
    match key {
        "hwdec" => if let Some(v) = HWDEC_OPTS.get(i) { player.command(&["set", "hwdec", v]); },
        "deinterlace" => if let Some(v) = DEINT_OPTS.get(i) { player.command(&["set", "deinterlace", v]); },
        "brightness" => if let Some(v) = BRIGHT_OPTS.get(i) { player.command(&["set", "brightness", v]); },
        "contrast" => if let Some(v) = CONTRAST_OPTS.get(i) { player.command(&["set", "contrast", v]); },
        "saturation" => if let Some(v) = SAT_OPTS.get(i) { player.command(&["set", "saturation", v]); },
        "sub-scale" => if let Some(v) = SUB_SCALE_OPTS.get(i) { player.command(&["set", "sub-scale", v]); },
        "sub-delay" => if let Some(v) = SUB_DELAY_OPTS.get(i) { player.command(&["set", "sub-delay", v]); },
        "sub-font" => if let Some(v) = SUB_FONT_OPTS.get(i) { player.command(&["set", "sub-font", v]); },
        "sub-color" => if let Some(v) = SUB_COLOR_HEX.get(i) { player.command(&["set", "sub-color", v]); },
        "sub-bg" => if let Some(v) = SUB_BG_HEX.get(i) { player.command(&["set", "sub-back-color", v]); },
        "upscaler" => {
            prefs.upscaler_idx = idx.clamp(0, UPSCALER_OPTS.len() as i32 - 1);
            apply_upscaler(player, prefs.upscaler_idx);
        }
        "keep-history" => {
            prefs.keep_history = idx == 1;
        }
        "visual-stereo-detect" => {
            prefs.visual_stereo_detect = idx == 1;
        }
        "clear-history-exit" => {
            prefs.clear_history_on_exit = idx == 1;
        }
        "show-welcome" => {
            prefs.show_welcome = idx == 1;
        }
        "eq-preset" => {
            prefs.eq_preset_idx = idx.clamp(0, EQ_PRESET_OPTS.len() as i32 - 1);
            prefs.eq_bands = eq_preset_bands(prefs.eq_preset_idx);
            apply_eq_bands(player, &prefs.eq_bands, prefs.loudness_norm);
        }
        "loudness-norm" => {
            prefs.loudness_norm = idx == 1;
            apply_eq_bands(player, &prefs.eq_bands, prefs.loudness_norm);
        }
        "primary-audio-delay-ms" => {
            let ms = idx.clamp(-500, 500);
            prefs.primary_audio_delay_ms = ms;
            player.command(&["set", "audio-delay", &format!("{:.3}", ms as f64 / 1000.0)]);
        }
        "tls-verify-off" => {
            prefs.tls_verify_off = idx == 1;
            player.command(&["set", "tls-verify", if prefs.tls_verify_off { "no" } else { "yes" }]);
        }
        "second-device" => {
            if i == 0 {
                second.set_device(None);
            } else {
                let devs = audio_devices(player);
                let chosen = devs.get(i - 1).map(|(name, _)| name.clone());
                second.set_device(chosen);
            }
        }
        "primary-device" => {
            if i == 0 {
                player.command(&["set", "audio-device", "auto"]);
            } else {
                let devs = audio_devices(player);
                if let Some((name, _)) = devs.get(i - 1) {
                    player.command(&["set", "audio-device", name]);
                }
            }
        }
        "second-delay" => {
            if let Some(&ms) = DELAY_STEPS_MS.get(i) {
                second.delay_ms = ms;
            }
        }
        "theme" => {
            prefs.theme = (idx).clamp(0, THEME_OPTS.len() as i32 - 1);
        }
        "default-projection" => {
            prefs.default_projection = idx.clamp(0, PROJ_DEFAULT_OPTS.len() as i32 - 1);
        }
        "default-fov" => {
            prefs.default_fov_idx = idx.clamp(0, FOV_OPTS.len() as i32 - 1);
        }
        "mouse-sens" => {
            prefs.sens_idx = idx.clamp(0, SENS_OPTS.len() as i32 - 1);
        }
        "invert-y" => {
            prefs.invert_y = idx == 1;
        }
        "fisheye-fov" => {
            prefs.fisheye_fov_idx = idx.clamp(0, FISHEYE_FOV_OPTS.len() as i32 - 1);
        }
        "swap-eyes" => {
            prefs.swap_eyes = idx == 1;
        }
        "sheet-grid" => {
            prefs.sheet_grid = idx.clamp(0, SHEET_GRID_OPTS.len() as i32 - 1);
        }
        "second-delay-ms" => {
            second.delay_ms = idx.clamp(-500, 500);
        }
        "rtx-vsr" => {
            prefs.rtx_vsr = idx == 1;
            prefs.renderer_idx = if prefs.rtx_vsr { 4 } else { 0 };
            if prefs.rtx_vsr && !cfg!(target_os = "windows") {
                player.command(&["show-text", "RTX VSR is Windows only"]);
            }
        }
        "rtx-vsr-scale" => {
            prefs.rtx_vsr_scale_idx = idx.clamp(0, VSR_SCALE_OPTS.len() as i32 - 1);
        }
        "renderer" => {
            prefs.renderer_idx = idx.clamp(0, RENDERER_OPTS.len() as i32 - 1);
            prefs.rtx_vsr = prefs.renderer_idx == 4;
            if (prefs.renderer_idx == 3 || prefs.renderer_idx == 4) && !cfg!(target_os = "windows") {
                player.command(&["show-text", "D3D11 / RTX VSR is Windows only"]);
            } else if (prefs.renderer_idx == 1 || prefs.renderer_idx == 2) && !cfg!(target_os = "windows") {
                player.command(&["show-text", "Embedded gpu-next child surface is currently Windows-only"]);
            }
        }
        _ => return,
    }
    saver.request();
}

/// A second, audio-only mpv that follows the main player with rate-nudge sync.
#[derive(Default)]
pub struct Second {
    pub device: Option<String>,
    player: Option<Mpv>,
    pub delay_ms: i32,
    // Backoff state (interior cells: sync() stays &self).
    pending_load: std::cell::RefCell<Option<(String, std::time::Instant)>>,
    load_fails: std::cell::Cell<u32>,
    last_seek: std::cell::Cell<Option<std::time::Instant>>,
    last_nudge: std::cell::Cell<Option<std::time::Instant>>,
}

impl Second {
    pub fn set_device(&mut self, device: Option<String>) {
        self.player = match device.as_ref() {
            Some(d) => Mpv::try_with(&[("vo", "null"), ("vid", "no"), ("audio-device", d), ("keep-open", "yes")]),
            None => None,
        };
        if device.is_some() && self.player.is_none() {
            eprintln!("second-audio: mpv creation failed");
        }
        // Only report a device as active if its player actually started.
        self.device = if self.player.is_some() { device } else { None };
    }
    pub fn sync(&self, _main: &Mpv, path: &str, main_paused: bool, main_pos: f64, main_speed: f64) {
        let Some(s) = &self.player else { return };
        s.poll();
        if path.is_empty() { return; }
        if s.text("path") != path {
            let now = std::time::Instant::now();
            let pending = self.pending_load.borrow().clone();
            match pending {
                Some((p, t)) if p == path => {
                    if t.elapsed() < std::time::Duration::from_secs(2) {
                        return; // load still in flight
                    }
                    let fails = self.load_fails.get() + 1;
                    self.load_fails.set(fails);
                    if fails >= 3 {
                        return; // give up until the path changes
                    }
                    *self.pending_load.borrow_mut() = Some((path.to_string(), now));
                    s.command(&["loadfile", &path]);
                }
                _ => {
                    self.load_fails.set(0);
                    *self.pending_load.borrow_mut() = Some((path.to_string(), now));
                    s.command(&["loadfile", &path]);
                }
            }
            return;
        }
        self.pending_load.borrow_mut().take();
        self.load_fails.set(0);
        let seek_due = self.last_seek.get().is_none_or(|t| t.elapsed().as_millis() >= 250);
        let nudge_due = self.last_nudge.get().is_none_or(|t| t.elapsed().as_millis() >= 250);
        let paused_str = if main_paused { "yes" } else { "no" };
        if s.text("pause") != paused_str {
            s.command(&["set", "pause", paused_str]);
        }
        let target = (main_pos + self.delay_ms as f64 / 1000.0).max(0.0);
        let drift = target - s.number("time-pos");
        if main_paused {
            if drift.abs() > 0.05 && seek_due {
                self.last_seek.set(Some(std::time::Instant::now()));
                s.command(&["seek", &target.to_string(), "absolute+exact"]);
            }
            return;
        }
        let base_speed = main_speed.max(0.1);
        if drift.abs() > 0.20 {
            if seek_due {
                self.last_seek.set(Some(std::time::Instant::now()));
                s.command(&["seek", &target.to_string(), "absolute+exact"]);
                s.command(&["set", "speed", &format!("{base_speed:.4}")]);
            }
        } else if drift.abs() > 0.020 {
            // Gently nudge playback rate (±3%) for click-free convergence.
            if nudge_due {
                self.last_nudge.set(Some(std::time::Instant::now()));
                let adjust = (drift * 0.25).clamp(-0.03, 0.03);
                let nudged = base_speed * (1.0 + adjust);
                s.command(&["set", "speed", &format!("{nudged:.4}")]);
            }
        } else if (s.number("speed") - base_speed).abs() > 0.002 {
            s.command(&["set", "speed", &format!("{base_speed:.4}")]);
        }
    }
}

/// One ffmpeg job at a time, cached per 5 seconds of video.
/// Cache lives in `data_dir()/previews` (bounded, pruned when a job
/// finishes — never on the per-mouse-move request path).
pub struct Preview {
    job: Option<(Child, std::path::PathBuf, std::path::PathBuf, std::time::Instant)>,
    wanted: Option<(String, u64, std::path::PathBuf)>, // (src, bucket, dst)
    wanted_since: Option<std::time::Instant>,
    cache_dir: std::path::PathBuf,
}

impl Default for Preview {
    fn default() -> Self {
        let cache_dir = data_dir().join("previews");
        let _ = std::fs::create_dir_all(&cache_dir);
        Preview { job: None, wanted: None, wanted_since: None, cache_dir }
    }
}

/// Builds a Command that suppresses console window creation on Windows.
pub fn bg_cmd(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

impl Preview {
    fn start_job(&mut self, src: &str, bucket: u64, dst: &std::path::Path) {
        let tmp = std::path::PathBuf::from(format!("{}.part", dst.to_string_lossy()));
        let child = bg_cmd("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-ss", &bucket.to_string(), "-i", src,
                "-frames:v", "1", "-vf", "scale=200:-1", "-f", "image2", "-update", "1"])
            .arg(&tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        if let Some(c) = child {
            self.job = Some((c, tmp, dst.to_path_buf(), std::time::Instant::now()));
        }
    }

    fn kill_job(&mut self) {
        if let Some((mut c, tmp, _, _)) = self.job.take() {
            let _ = c.kill();
            let _ = c.wait();
            let _ = std::fs::remove_file(tmp);
        }
    }

    fn prune_cache(&self) {
        const MAX: usize = 200;
        let Ok(entries) = std::fs::read_dir(&self.cache_dir) else { return };
        let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "jpg") {
                    Some((e.metadata().ok()?.modified().ok()?, p))
                } else {
                    None
                }
            })
            .collect();
        if files.len() <= MAX {
            return;
        }
        files.sort_by_key(|(t, _)| *t);
        for (_, p) in files.iter().take(files.len() - MAX) {
            let _ = std::fs::remove_file(p);
        }
    }

    pub fn request(&mut self, path: &str, time: f64) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut h);
        let bucket = (time / 5.0) as u64 * 5;
        let dst = self.cache_dir.join(format!("orbit-{:x}-{bucket}.jpg", h.finish()));
        // Always record the newest target first. Never kill a running
        // job for a new target (scrubbing would spawn ffmpeg per
        // mousemove and none would finish); jobs start only after the
        // wanted target has been stable for 150 ms (see take()).
        let changed = self.wanted.as_ref().map_or(true, |(_, _, d)| *d != dst);
        if changed {
            self.wanted_since = Some(std::time::Instant::now());
        }
        self.wanted = Some((path.to_string(), bucket, dst.clone()));
        if dst.exists() {
            return;
        }
        if self.job.is_none() && !changed {
            // Same target re-requested: may start if already stable.
            if self.wanted_since.is_some_and(|t| t.elapsed() >= std::time::Duration::from_millis(150)) {
                self.start_job(path, bucket, &dst);
            }
        }
    }

    /// The finished thumbnail, once.
    pub fn take(&mut self) -> Option<std::path::PathBuf> {
        if let Some((child, tmp, dst, started)) = &mut self.job {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let tmp = tmp.clone();
                    let dst = dst.clone();
                    self.job = None;
                    if status.success() && tmp.is_file() {
                        let _ = std::fs::rename(&tmp, &dst);
                    } else {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    self.prune_cache();
                }
                Ok(None) => {
                    if started.elapsed() > std::time::Duration::from_secs(10) {
                        self.kill_job();
                    } else {
                        return None;
                    }
                }
                Err(_) => {
                    self.job = None;
                }
            }
        }
        // Idle: serve the wanted target if ready, else start its job
        // once the target has been stable for 150 ms.
        let (src, bucket, dst) = self.wanted.clone()?;
        if dst.exists() {
            self.wanted = None;
            self.wanted_since = None;
            Some(dst)
        } else {
            let stable = self.wanted_since.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(150));
            if stable {
                self.start_job(&src, bucket, &dst);
            }
            None
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.kill_job();
    }
}

pub const SHORTCUT_DEFAULTS: &[(&str, &str, &str)] = &[
    ("fullscreen", "Fullscreen", "f"),
    ("mute", "Mute / Unmute", "m"),
    ("recenter", "Recenter VR view", "r"),
    ("bookmark", "Add bookmark", "b"),
    ("screenshot", "Screenshot", "alt+s"),
    ("sheet", "Thumbnail sheet", "alt+t"),
    ("record-view", "Record view", "ctrl+r"),
    ("record", "Record source clip", "ctrl+shift+r"),
    ("open-file", "Open file", "o"),
    ("open-url", "Open URL", "/"),
    ("open-folder", "Open folder", "alt+o"),
    ("open-disc", "Open disc", "alt+d"),
];

pub fn load_shortcuts() -> std::collections::HashMap<String, String> {
    let mut map: std::collections::HashMap<String, String> = SHORTCUT_DEFAULTS
        .iter()
        .map(|(id, _, def)| (id.to_string(), def.to_string()))
        .collect();
    let text = std::fs::read_to_string(data_dir().join("shortcuts.tsv")).unwrap_or_default();
    let v2 = crate::library::is_v2(&text);
    for (k, raw_v) in text.lines().filter_map(|l| l.split_once('\t')) {
        let v_owned;
        let v: &str = if v2 {
            v_owned = crate::library::unescape_field(raw_v);
            &v_owned
        } else {
            raw_v
        };
        if !v.trim().is_empty() {
            map.insert(k.to_string(), v.trim().to_lowercase());
        }
    }
    map
}

pub fn save_shortcuts(map: &std::collections::HashMap<String, String>) {
    let mut text = format!("{}\n", crate::library::TSV_HEADER);
    for (id, _, _) in SHORTCUT_DEFAULTS {
        if let Some(v) = map.get(*id) {
            text.push_str(&format!("{id}\t{}\n", crate::library::escape_field(v)));
        }
    }
    if let Err(e) = crate::library::write_atomic(&data_dir().join("shortcuts.tsv"), &text) {
        eprintln!("orbit: failed to save shortcuts.tsv: {e}");
    }
}

/// Reads spherical and stereo tags with ffprobe: (projection, layout), 0 if unknown.
pub const EQ_PRESET_OPTS: &[&str] = &[
    "Flat (Off)",
    "Bass Boost",
    "Vocal Boost",
    "Treble Boost",
    "Cinema",
    "Night",
];

pub const EQ_BAND_FREQS: [u32; 5] = [60, 250, 1000, 4000, 12000];

pub fn eq_preset_bands(eq_idx: i32) -> [f32; 5] {
    match eq_idx {
        1 => [6.0, 3.0, 0.0, 0.0, 0.0],    // Bass Boost
        2 => [-1.0, 2.0, 5.0, 2.0, 0.0],   // Vocal
        3 => [0.0, 0.0, 1.0, 4.0, 6.0],    // Treble
        4 => [5.0, 1.0, -2.0, 2.0, 4.0],   // V-Shape
        5 => [-3.0, 1.0, 4.0, 2.0, -1.0],  // Night
        _ => [0.0; 5],                     // Flat
    }
}

pub fn apply_eq_bands(player: &Mpv, bands: &[f32; 5], norm: bool) {
    let mut filters: Vec<String> = Vec::new();
    for (freq, gain) in EQ_BAND_FREQS.iter().zip(bands.iter()) {
        if gain.abs() >= 0.1 {
            filters.push(format!("equalizer=f={freq}:width_type=o:w=1.2:g={gain:.1}"));
        }
    }
    if norm {
        filters.push("dynaudnorm=f=150:g=15".to_string());
    }
    let val = filters.join(",");
    player.command(&["set", "af", &val]);
}

#[allow(dead_code)]
pub fn apply_audio_filters(player: &Mpv, eq_idx: i32, norm: bool) {
    let bands = eq_preset_bands(eq_idx);
    apply_eq_bands(player, &bands, norm);
}

pub fn has_tool(name: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(&v) = map.get(name) {
            return v;
        }
    }
    let ok = bg_cmd(name)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok();
    if let Ok(mut map) = cache.lock() {
        map.insert(name.to_string(), ok);
    }
    ok
}

/// Reads spherical and stereo tags with ffprobe: (projection, layout), 0 if unknown.
/// Bounded: kills ffprobe after 3 s and caps captured stdout at 64 KiB.
pub fn probe(path: &str) -> (i32, i32) {
    use std::io::Read;
    use std::time::{Duration, Instant};
    if !std::path::Path::new(path).is_file() { return (0, 0); }
    let mut child = match bg_cmd("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_streams", path])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(out) = stdout.as_mut() {
            let _ = out.take(64 * 1024).read_to_end(&mut buf);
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
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break,
        }
    }
    let bytes = reader.join().unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).to_lowercase();
    let projection = if text.contains("half equirectangular") { 2 }
        else if text.contains("projection=equirectangular") || text.contains("projection=tiled equirectangular") { 1 }
        else if text.contains("projection=cubemap") || text.contains("projection=cube") { 4 }
        else if text.contains("projection=cylindrical") { 5 }
        else { 0 };
    let layout = if text.contains("type=side by side") { 1 } else if text.contains("type=top and bottom") { 2 } else { 0 };
    (projection, layout)
}

/// Runs `probe` on a background thread and reports `(generation, path, projection, layout)`.
pub fn spawn_probe(path: String, generation: u64, tx: std::sync::mpsc::Sender<(u64, String, i32, i32)>) {
    std::thread::spawn(move || {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // Bound concurrent ffprobe processes strictly (no TOCTOU race) with panic-safe release.
        static INFLIGHT: AtomicUsize = AtomicUsize::new(0);
        struct Permit;
        impl Drop for Permit {
            fn drop(&mut self) {
                INFLIGHT.fetch_sub(1, Ordering::Relaxed);
            }
        }
        loop {
            let cur = INFLIGHT.load(Ordering::Relaxed);
            if cur < 2
                && INFLIGHT
                    .compare_exchange(cur, cur + 1, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _permit = Permit;
        let (p, l) = probe(&path);
        let _ = tx.send((generation, path, p, l));
    });
}
