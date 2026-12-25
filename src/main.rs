#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cast;
mod diag;
mod extras;
mod gamepad;
mod hw_detect;
mod inhibitor;
mod instance;
mod media;
mod library;
mod mpv;
mod probe;
mod record;
mod thumbs;
mod video;
mod vr_shader;
mod vsr;
use library::{clock, short, BrowserItem, Library};
use serde::Deserialize;
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Instant};

slint::include_modules!();

/// Camera angles & stereo parameters.
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub fov: f32,
    pub fisheye_fov: f32,
    pub ipd: f32,
    pub swap_eyes: bool,
}
impl Default for Camera {
    fn default() -> Self {
        Camera {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 2.3,
            fisheye_fov: std::f32::consts::PI,
            ipd: 0.0,
            swap_eyes: false,
        }
    }
}

/// Guesses (projection, stereo layout) from tags in the file name.
fn detect(path: &str) -> (i32, i32) {
    let name = std::path::Path::new(path).file_stem()
        .map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let tags: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).collect();
    let has = |list: &[&str]| tags.iter().any(|t| list.contains(t));
    let has_sub = |list: &[&str]| list.iter().any(|k| name.contains(k));
    let projection = if has(&["eac"]) { 6 }
        else if has(&["fisheye"]) || has_sub(&["fisheye"]) { 3 }
        else if has(&["cubemap", "c3x2", "cm", "cube"]) { 4 }
        else if has(&["cyl", "cylindrical", "cylinder"]) { 5 }
        else if has(&["180", "vr180", "180x180", "180sbs", "sbs180", "180tb", "tb180", "180lr", "lr180"])
            || has_sub(&["vr180", "180x180", "180_sbs", "180-sbs", "180sbs", "sbs180", "180tb", "tb180"]) { 2 }
        else if has(&["360", "vr360", "360x180", "360sbs", "sbs360", "360tb", "tb360"])
            || has_sub(&["vr360", "360x180", "360sbs", "sbs360", "360tb", "tb360", "equirect"]) { 1 }
        else { 0 };
    let layout = if has(&["tb", "ou", "tab", "180tb", "tb180", "360tb", "tb360"])
            || has_sub(&["_tb", "-tb", "overunder", "topbottom", "top_bottom"]) { 2 }
        else if has(&["sbs", "lr", "hsbs", "180sbs", "sbs180", "360sbs", "sbs360", "180lr", "lr180"])
            || has_sub(&["sbs", "hsbs", "sidebyside", "side_by_side"])
            || projection == 2 { 1 }
        else { 0 };
    (projection, layout)
}

fn is_4k_name(path: &str) -> bool {
    let name = std::path::Path::new(path).file_stem()
        .map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["4k", "2160", "3840", "4096", "4320", "5k", "6k", "8k", "uhd"]
        .iter()
        .any(|k| name.contains(k))
}

fn proj_name(p: i32) -> &'static str {
    match p {
        1 => "360°",
        2 => "180°",
        3 => "Fisheye",
        4 => "Cube 3×2",
        5 => "Cyl",
        6 => "EAC 3×2",
        _ => "Flat",
    }
}

fn layout_name(l: i32) -> &'static str {
    match l {
        1 => "SBS",
        2 => "TB",
        _ => "",
    }
}

fn vr_pill_label(proj: i32, layout: i32) -> String {
    let p = proj_name(proj);
    let l = layout_name(layout);
    if l.is_empty() { p.to_string() } else { format!("{p} · {l}") }
}

fn vr_badge(path: &str) -> String {
    let (p, l) = detect(path);
    if p == 0 && l == 0 { return String::new(); }
    vr_pill_label(p, l)
}

#[derive(Deserialize)]
struct ChapterJson {
    #[serde(default)]
    time: f64,
}

fn chapter_ticks(player: &mpv::Mpv, duration: f64) -> Vec<f32> {
    if duration <= 0.0 { return Vec::new(); }
    let raw = player.text("chapter-list");
    let list: Vec<ChapterJson> = serde_json::from_str(&raw).unwrap_or_default();
    list.into_iter()
        .map(|c| (c.time / duration) as f32)
        .filter(|&t| t > 0.0 && t < 1.0)
        .collect()
}

type Shared<T> = Rc<RefCell<T>>;

struct PanelState {
    browser_dir: PathBuf,
    browser_items: Vec<BrowserItem>,
    filtered_map: Vec<usize>,
    browse_cache: Option<(PathBuf, Option<std::time::SystemTime>, Vec<BrowserItem>)>,
    thumb_cache: std::collections::HashMap<PathBuf, (u64, slint::Image)>,
    thumb_order: std::collections::VecDeque<PathBuf>,
    text_lower_cache: std::collections::HashMap<String, String>,
    badge_cache: std::collections::HashMap<String, String>,
}

fn stamp_in(dir: &std::path::Path, ext: &str) -> String {
    let _ = std::fs::create_dir_all(dir);
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.join(format!("{secs}-{n}.{ext}")).to_string_lossy().into_owned()
}

fn matches_cached(cache: &mut std::collections::HashMap<String, String>, text: &str, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    if cache.len() > 8192 {
        cache.clear();
    }
    let lower = cache.entry(text.to_string()).or_insert_with(|| text.to_lowercase());
    lower.contains(filter)
}

fn badge_cached(cache: &mut std::collections::HashMap<String, String>, path: &str) -> String {
    if cache.len() > 8192 {
        cache.clear();
    }
    cache.entry(path.to_string()).or_insert_with(|| vr_badge(path)).clone()
}

fn push_thumb_cached(
    cache: &mut std::collections::HashMap<PathBuf, (u64, slint::Image)>,
    order: &mut std::collections::VecDeque<PathBuf>,
    path: &str,
    at: Option<f64>,
    imgs: &mut Vec<slint::Image>,
    flags: &mut Vec<bool>,
) {
    if let Some(file) = thumbs::get_or_request(path, at) {
        let mtime = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        if let Some((m, img)) = cache.get(&file) {
            if *m == mtime {
                let img = img.clone();
                order.retain(|p| p != &file);
                order.push_back(file);
                imgs.push(img);
                flags.push(true);
                return;
            }
        }
        if let Ok(img) = slint::Image::load_from_path(&file) {
            // LRU cap: decoded images are ~130KB each; never retain
            // more than 128 decoded thumbnails in RAM.
            const MAX_THUMBS: usize = 128;
            while order.len() >= MAX_THUMBS {
                if let Some(old) = order.pop_front() {
                    cache.remove(&old);
                } else {
                    break;
                }
            }
            order.push_back(file.clone());
            cache.insert(file, (mtime, img.clone()));
            imgs.push(img);
            flags.push(true);
            return;
        }
    }
    imgs.push(slint::Image::default());
    flags.push(false);
}

fn refresh(app: &App, lib: &Library, ps: &mut PanelState) {
    let filter = app.get_panel_filter().to_lowercase();
    let thumb_budget_init = {
        let h = app.window().size().height as f32;
        ((h / 48.0) as usize).clamp(24, 80) + 12
    };
    let mut thumb_budget = thumb_budget_init;
    ps.filtered_map.clear();
    let mut rows: Vec<slint::SharedString> = Vec::new();
    let mut subs: Vec<slint::SharedString> = Vec::new();
    let mut badges: Vec<slint::SharedString> = Vec::new();
    let mut res_badges: Vec<slint::SharedString> = Vec::new();
    let mut codec_badges: Vec<slint::SharedString> = Vec::new();
    let mut is_dir: Vec<bool> = Vec::new();
    let mut progress: Vec<f32> = Vec::new();
    let mut thumb_imgs: Vec<slint::Image> = Vec::new();
    let mut has_thumb: Vec<bool> = Vec::new();

    match app.get_panel() {
        1 => {
            let next_up = if !lib.playlist.is_empty() && lib.index + 1 < lib.playlist.len() {
                format!("Next up: {}", lib.display_name(&lib.playlist[lib.index + 1]))
            } else {
                String::new()
            };
            app.set_next_up_text(next_up.into());
            for (idx, p) in lib.playlist.iter().enumerate() {
                let name = lib.display_name(p);
                if matches_cached(&mut ps.text_lower_cache, &name, &filter) || matches_cached(&mut ps.text_lower_cache, p, &filter) {
                    let prefix = if idx == lib.index && lib.current.as_deref() == Some(p.as_str()) { "▶ " } else { "" };
                    rows.push(format!("{prefix}{name}").into());
                    subs.push(if p.starts_with("http") { "Online stream".into() } else { "".into() });
                    badges.push(badge_cached(&mut ps.badge_cache, p).into());
                    is_dir.push(false);
                    progress.push(-1.0);
                    thumb_imgs.push(slint::Image::default());
                    has_thumb.push(false);
                    ps.filtered_map.push(idx);
                }
            }
        }
        2 => {
            for (idx, (p, t)) in lib.history.iter().enumerate() {
                let name = short(p);
                let dur = lib.history_durations.get(p).copied().unwrap_or(0.0);
                let pct = if dur > 0.0 { (*t / dur).clamp(0.0, 1.0) as f32 } else { -1.0 };
                let sub = if pct >= 0.95 {
                    format!("Completed · {}", clock(*t))
                } else if pct >= 0.02 {
                    format!("Continue watching · {}", clock(*t))
                } else {
                    format!("Resume at {}", clock(*t))
                };
                if matches_cached(&mut ps.text_lower_cache, &name, &filter) || matches_cached(&mut ps.text_lower_cache, &sub, &filter) {
                    rows.push(name.into());
                    subs.push(sub.into());
                    badges.push(badge_cached(&mut ps.badge_cache, p).into());
                    is_dir.push(false);
                    progress.push(pct);
                    thumb_imgs.push(slint::Image::default());
                    has_thumb.push(false);
                    ps.filtered_map.push(idx);
                }
            }
        }
        3 => {
            for (idx, m) in lib.marks.iter().enumerate() {
                let name = short(&m.path);
                let yaw_deg = m.yaw.to_degrees().round() as i32;
                let mut sub = if m.projection != 0 {
                    format!("{} · {} · Yaw {yaw_deg}°", clock(m.time), proj_name(m.projection))
                } else {
                    format!("Timestamp {}", clock(m.time))
                };
                if !m.note.is_empty() {
                    sub.push_str(&format!(" — {}", m.note));
                }
                if matches_cached(&mut ps.text_lower_cache, &name, &filter) || matches_cached(&mut ps.text_lower_cache, &sub, &filter) {
                    rows.push(name.into());
                    subs.push(sub.into());
                    badges.push(if m.projection != 0 { proj_name(m.projection).into() } else { "".into() });
                    is_dir.push(false);
                    progress.push(-1.0);
                    if thumb_budget > 0 { thumb_budget -= 1; push_thumb_cached(&mut ps.thumb_cache, &mut ps.thumb_order, &m.path, Some(m.time), &mut thumb_imgs, &mut has_thumb); } else { thumb_imgs.push(slint::Image::default()); has_thumb.push(false); }
                    ps.filtered_map.push(idx);
                }
            }
        }
        6 => {
            if app.get_library_tab() == 0 {
                app.set_browser_path(ps.browser_dir.to_string_lossy().as_ref().into());
                ps.browser_items = {
                    let dir_mtime = std::fs::metadata(&ps.browser_dir).and_then(|m| m.modified()).ok();
                    match &ps.browse_cache {
                        Some((d, mt, items)) if *d == ps.browser_dir && *mt == dir_mtime => items.clone(),
                        _ => {
                            let items = library::browse_dir(&ps.browser_dir);
                            ps.browse_cache = Some((ps.browser_dir.clone(), dir_mtime, items.clone()));
                            items
                        }
                    }
                };
                for (idx, item) in ps.browser_items.iter().enumerate() {
                    let label = if item.is_dir { format!("📁 {}", item.name) } else { item.name.clone() };
                    rows.push(label.into());
                    subs.push("".into());
                    badges.push(if item.is_dir { "".into() } else { badge_cached(&mut ps.badge_cache, &item.path).into() });
                    is_dir.push(item.is_dir);
                    progress.push(-1.0);
                    if item.is_dir {
                        thumb_imgs.push(slint::Image::default());
                        has_thumb.push(false);
                    } else {
                        if thumb_budget > 0 { thumb_budget -= 1; push_thumb_cached(&mut ps.thumb_cache, &mut ps.thumb_order, &item.path, None, &mut thumb_imgs, &mut has_thumb); } else { thumb_imgs.push(slint::Image::default()); has_thumb.push(false); }
                    }
                    ps.filtered_map.push(idx);
                }
            } else {
                let mode = app.get_lib_filter_mode();
                let mut shown = 0usize;
                for (idx, entry) in lib.media_index.items.iter().enumerate() {
                    if !(matches_cached(&mut ps.text_lower_cache, &entry.name, &filter) || matches_cached(&mut ps.text_lower_cache, &entry.path, &filter)) {
                        continue;
                    }
                    let (fp, fl) = detect(&entry.path);
                    let meta_p = if entry.probe.probed && entry.probe.proj_source == probe::DetectSource::Metadata { entry.probe.projection } else { 0 };
                    let vis_p = if entry.probe.probed && entry.probe.proj_source == probe::DetectSource::Visual { entry.probe.projection } else { 0 };
                    let meta_l = if entry.probe.probed && entry.probe.stereo_source == probe::DetectSource::Metadata { entry.probe.stereo } else { 0 };
                    let vis_l = if entry.probe.probed && entry.probe.stereo_source == probe::DetectSource::Visual { entry.probe.stereo } else { 0 };
                    // With last_vr_saved_path preventing cross-file poisoning,
                    // vr_prefs cleanly reflects genuine manual user overrides.
                    let saved_vr = lib.get_vr_pref(&entry.path);
                    let manual = saved_vr.map(|(sp, sl, _)| (sp, sl));
                    let (mut rp, _rps, rl, _rls) = probe::resolve_vr(manual, meta_p, meta_l, vis_l, fp, fl);
                    if rp == 0 && vis_p != 0 && manual.is_none() {
                        rp = vis_p;
                    }
                    let badge = if rp != 0 || rl != 0 { vr_pill_label(rp, rl) } else { String::new() };
                    let is_vr = rp != 0 || rl != 0;
                    let res_b = if entry.probe.probed {
                        entry.probe.resolution_badge()
                    } else if is_4k_name(&entry.path) {
                        "4K".to_string()
                    } else {
                        String::new()
                    };
                    let codec_b = if entry.probe.probed {
                        entry.probe.codec_badge()
                    } else {
                        String::new()
                    };
                    let hist_pos = lib.history.iter().find(|(hp, _)| hp == &entry.path).map(|(_, t)| *t);
                    let dur = if entry.duration > 0.0 {
                        entry.duration
                    } else {
                        lib.history_durations.get(&entry.path).copied().unwrap_or(0.0)
                    };
                    let pct = match hist_pos {
                        Some(t) if dur > 0.0 => (t / dur).clamp(0.0, 1.0) as f32,
                        _ => -1.0,
                    };
                    let is_4k = entry.probe.is_4k_plus() || entry.width >= 3800 || is_4k_name(&entry.path);
                    let pass = match mode {
                        1 => !is_vr, // 2D
                        2 => is_vr, // VR
                        3 => rp == 2 || badge.contains("180"),
                        4 => rp == 1 || badge.contains("360"),
                        5 => pct < 0.95, // Unwatched / in progress
                        6 => pct >= 0.95, // Watched
                        7 => is_4k, // 4K+
                        _ => true,
                    };
                    if !pass {
                        continue;
                    }
                    let mut meta_parts: Vec<String> = Vec::new();
                    if !entry.probe.format_name.is_empty() {
                        meta_parts.push(entry.probe.format_name.clone());
                    } else if !entry.ext.is_empty() {
                        meta_parts.push(entry.ext.clone());
                    }
                    if entry.duration > 0.0 {
                        meta_parts.push(clock(entry.duration));
                    } else if entry.size > 0 {
                        meta_parts.push(format!("{:.1} MB", entry.size as f64 / (1024.0 * 1024.0)));
                    }
                    rows.push(entry.name.as_str().into());
                    subs.push(meta_parts.join(" · ").into());
                    badges.push(badge.into());
                    res_badges.push(res_b.into());
                    codec_badges.push(codec_b.into());
                    is_dir.push(false);
                    progress.push(pct);
                    if thumb_budget > 0 { thumb_budget -= 1; push_thumb_cached(&mut ps.thumb_cache, &mut ps.thumb_order, &entry.path, None, &mut thumb_imgs, &mut has_thumb); } else { thumb_imgs.push(slint::Image::default()); has_thumb.push(false); }
                    ps.filtered_map.push(idx);
                    shown += 1;
                }
                let fcount = lib.media_index.folders.len();
                let folder_models: Vec<slint::SharedString> = lib
                    .media_index
                    .folders
                    .iter()
                    .map(|f| f.as_str().into())
                    .collect();
                app.set_lib_folders(slint::ModelRc::new(slint::VecModel::from(folder_models)));
                app.set_lib_status_text(format!("{shown} / {} items · {fcount} folder(s)", lib.media_index.items.len()).into());
            }
        }
        4 | 5 => return,
        _ => {}
    }

    app.set_items(slint::ModelRc::new(slint::VecModel::from(rows)));
    app.set_item_subtitles(slint::ModelRc::new(slint::VecModel::from(subs)));
    app.set_item_badges(slint::ModelRc::new(slint::VecModel::from(badges)));
    app.set_item_res_badges(slint::ModelRc::new(slint::VecModel::from(res_badges)));
    app.set_item_codec_badges(slint::ModelRc::new(slint::VecModel::from(codec_badges)));
    app.set_item_is_dir(slint::ModelRc::new(slint::VecModel::from(is_dir)));
    app.set_item_progress(slint::ModelRc::new(slint::VecModel::from(progress)));
    app.set_item_thumbs(slint::ModelRc::new(slint::VecModel::from(thumb_imgs)));
    app.set_item_has_thumb(slint::ModelRc::new(slint::VecModel::from(has_thumb)));
}

fn sync_recent(app: &App, lib: &Library) {
    let recent: Vec<slint::SharedString> = lib
        .history
        .iter()
        .take(4)
        .map(|(p, t)| format!("{}  ({})", short(p), clock(*t)).into())
        .collect();
    app.set_recent_items(slint::ModelRc::new(slint::VecModel::from(recent)));
}

fn to_model(items: &[&str]) -> slint::ModelRc<slint::SharedString> {
    let v: Vec<slint::SharedString> = items.iter().map(|&s| s.into()).collect();
    slint::ModelRc::new(slint::VecModel::from(v))
}

fn sync_gamepad_devices(app: &App, devs: &[gamepad::GamepadDevice]) {
    let v: Vec<slint::SharedString> = devs.iter().map(|d| d.label.clone().into()).collect();
    app.set_gamepad_dev_opts(slint::ModelRc::new(slint::VecModel::from(v)));
}

fn sync_settings(app: &App, sw: &SettingsWindow, aw: &AudioWindow, player: &mpv::Mpv, second: &extras::Second, prefs: &extras::Prefs) {
    let devs = extras::audio_devices(player);
    let current_primary = player.text("audio-device");
    let mut primary_labels: Vec<slint::SharedString> = vec!["Auto (System Default)".into()];
    let mut primary_idx = 0i32;
    let mut dev_labels: Vec<slint::SharedString> = vec!["Off".into()];
    let mut dev_idx = 0i32;
    for (i, (name, label)) in devs.iter().enumerate() {
        if current_primary == *name { primary_idx = (i + 1) as i32; }
        primary_labels.push(label.as_str().into());
        if second.device.as_deref() == Some(name.as_str()) { dev_idx = (i + 1) as i32; }
        dev_labels.push(label.as_str().into());
    }
    let primary_model = slint::ModelRc::new(slint::VecModel::from(primary_labels));
    let second_model = slint::ModelRc::new(slint::VecModel::from(dev_labels));

    app.set_audio_dev_opts(primary_model.clone());
    app.set_audio_dev_idx(primary_idx);
    app.set_hwdec_opts(to_model(extras::HWDEC_OPTS));
    app.set_hwdec_idx(extras::index_of(extras::HWDEC_OPTS, &player.text("hwdec")));
    app.set_deint_opts(to_model(extras::DEINT_OPTS));
    app.set_deint_idx(extras::index_of(extras::DEINT_OPTS, &player.text("deinterlace")));
    app.set_bright_opts(to_model(extras::BRIGHT_OPTS));
    app.set_bright_idx(extras::index_of(extras::BRIGHT_OPTS, &player.text("brightness")));
    app.set_contrast_opts(to_model(extras::CONTRAST_OPTS));
    app.set_contrast_idx(extras::index_of(extras::CONTRAST_OPTS, &player.text("contrast")));
    app.set_sat_opts(to_model(extras::SAT_OPTS));
    app.set_sat_idx(extras::index_of(extras::SAT_OPTS, &player.text("saturation")));
    app.set_sub_scale_opts(to_model(extras::SUB_SCALE_OPTS));
    app.set_sub_scale_idx(extras::index_of(extras::SUB_SCALE_OPTS, &player.text("sub-scale")));
    app.set_sub_delay_opts(to_model(extras::SUB_DELAY_OPTS));
    app.set_sub_delay_idx(extras::index_of(extras::SUB_DELAY_OPTS, &player.text("sub-delay")));
    app.set_sub_delay_sec(player.number("sub-delay") as f32);
    app.set_sub_font_opts(to_model(extras::SUB_FONT_OPTS));
    app.set_sub_font_idx(extras::index_of(extras::SUB_FONT_OPTS, &player.text("sub-font")));
    app.set_sub_color_opts(to_model(extras::SUB_COLOR_OPTS));
    app.set_sub_color_idx(extras::index_of(extras::SUB_COLOR_HEX, &player.text("sub-color")));
    app.set_sub_bg_opts(to_model(extras::SUB_BG_OPTS));
    app.set_sub_bg_idx(extras::index_of(extras::SUB_BG_HEX, &player.text("sub-back-color")));
    app.set_upscaler_opts(to_model(extras::UPSCALER_OPTS));
    app.set_upscaler_idx(prefs.upscaler_idx);
    app.set_capture_dir_text(prefs.capture_dir.as_str().into());
    app.set_second_dev_opts(second_model.clone());
    app.set_second_dev_idx(dev_idx);
    app.set_second_delay_ms(second.delay_ms);
    app.set_theme_opts(to_model(extras::THEME_OPTS));
    app.set_theme_idx(prefs.theme);
    app.set_default_proj_opts(to_model(extras::PROJ_DEFAULT_OPTS));
    app.set_default_proj_idx(prefs.default_projection);
    app.set_default_fov_opts(to_model(extras::FOV_OPTS));
    app.set_default_fov_idx(prefs.default_fov_idx);
    app.set_sens_opts(to_model(extras::SENS_OPTS));
    app.set_sens_idx(prefs.sens_idx);
    app.set_invert_y_opts(to_model(extras::INVERT_Y_OPTS));
    app.set_invert_y_idx(if prefs.invert_y { 1 } else { 0 });
    app.set_sheet_grid_opts(to_model(extras::SHEET_GRID_OPTS));
    app.set_sheet_grid_idx(prefs.sheet_grid);
    app.set_swap_eyes(prefs.swap_eyes);

    app.set_vsr_mode_opts(to_model(extras::VSR_MODE_OPTS));
    app.set_vsr_mode_idx(if prefs.rtx_vsr { 1 } else { 0 });
    app.set_vsr_scale_opts(to_model(extras::VSR_SCALE_OPTS));
    app.set_vsr_scale_idx(prefs.rtx_vsr_scale_idx);

    aw.set_eq_preset_opts(to_model(extras::EQ_PRESET_OPTS));
    aw.set_eq_preset_idx(prefs.eq_preset_idx);
    aw.set_eq_b0(prefs.eq_bands[0]);
    aw.set_eq_b1(prefs.eq_bands[1]);
    aw.set_eq_b2(prefs.eq_bands[2]);
    aw.set_eq_b3(prefs.eq_bands[3]);
    aw.set_eq_b4(prefs.eq_bands[4]);
    aw.set_loudness_norm(prefs.loudness_norm);
    aw.set_primary_audio_delay_ms(prefs.primary_audio_delay_ms);

    sw.set_audio_dev_opts(primary_model);
    sw.set_audio_dev_idx(primary_idx);
    sw.set_hwdec_opts(to_model(extras::HWDEC_OPTS));
    sw.set_hwdec_idx(extras::index_of(extras::HWDEC_OPTS, &player.text("hwdec")));
    sw.set_deint_opts(to_model(extras::DEINT_OPTS));
    sw.set_deint_idx(extras::index_of(extras::DEINT_OPTS, &player.text("deinterlace")));
    sw.set_bright_opts(to_model(extras::BRIGHT_OPTS));
    sw.set_bright_idx(extras::index_of(extras::BRIGHT_OPTS, &player.text("brightness")));
    sw.set_contrast_opts(to_model(extras::CONTRAST_OPTS));
    sw.set_contrast_idx(extras::index_of(extras::CONTRAST_OPTS, &player.text("contrast")));
    sw.set_sat_opts(to_model(extras::SAT_OPTS));
    sw.set_sat_idx(extras::index_of(extras::SAT_OPTS, &player.text("saturation")));
    sw.set_sub_scale_opts(to_model(extras::SUB_SCALE_OPTS));
    sw.set_sub_scale_idx(extras::index_of(extras::SUB_SCALE_OPTS, &player.text("sub-scale")));
    sw.set_sub_delay_sec(player.number("sub-delay") as f32);
    sw.set_sub_font_opts(to_model(extras::SUB_FONT_OPTS));
    sw.set_sub_font_idx(extras::index_of(extras::SUB_FONT_OPTS, &player.text("sub-font")));
    sw.set_sub_color_opts(to_model(extras::SUB_COLOR_OPTS));
    sw.set_sub_color_idx(extras::index_of(extras::SUB_COLOR_HEX, &player.text("sub-color")));
    sw.set_sub_bg_opts(to_model(extras::SUB_BG_OPTS));
    sw.set_sub_bg_idx(extras::index_of(extras::SUB_BG_HEX, &player.text("sub-back-color")));
    sw.set_upscaler_opts(to_model(extras::UPSCALER_OPTS));
    sw.set_upscaler_idx(prefs.upscaler_idx);
    sw.set_capture_dir_text(prefs.capture_dir.as_str().into());
    app.set_show_welcome(prefs.show_welcome);
    app.set_keep_history(prefs.keep_history);
    app.set_visual_stereo_detect(prefs.visual_stereo_detect);
    sw.set_clear_history_on_exit(prefs.clear_history_on_exit);
    sw.set_show_welcome(prefs.show_welcome);
    sw.set_second_dev_opts(second_model);
    sw.set_second_dev_idx(dev_idx);
    sw.set_second_delay_ms(second.delay_ms);
    sw.set_eq_preset_opts(to_model(extras::EQ_PRESET_OPTS));
    sw.set_eq_preset_idx(prefs.eq_preset_idx);
    sw.set_loudness_norm(prefs.loudness_norm);
    sw.set_primary_audio_delay_ms(prefs.primary_audio_delay_ms);
    sw.set_tls_verify_off(prefs.tls_verify_off);
    sw.set_stream_ua(prefs.stream_user_agent.as_str().into());
    sw.set_stream_proxy(prefs.stream_proxy.as_str().into());
    sw.set_stream_referer(prefs.stream_referer.as_str().into());
    sw.set_theme_opts(to_model(extras::THEME_OPTS));
    sw.set_theme_idx(prefs.theme);
    sw.set_default_proj_opts(to_model(extras::PROJ_DEFAULT_OPTS));
    sw.set_default_proj_idx(prefs.default_projection);
    sw.set_default_fov_opts(to_model(extras::FOV_OPTS));
    sw.set_default_fov_idx(prefs.default_fov_idx);
    sw.set_sens_opts(to_model(extras::SENS_OPTS));
    sw.set_sens_idx(prefs.sens_idx);
    sw.set_invert_y_opts(to_model(extras::INVERT_Y_OPTS));
    sw.set_invert_y_idx(if prefs.invert_y { 1 } else { 0 });
    sw.set_fisheye_fov_opts(to_model(extras::FISHEYE_FOV_OPTS));
    sw.set_fisheye_fov_idx(prefs.fisheye_fov_idx);
    sw.set_swap_eyes(prefs.swap_eyes);
    sw.set_vr_roll(prefs.vr_roll_deg);
    sw.set_vr_ipd(prefs.vr_ipd);
    sw.set_sheet_grid_opts(to_model(extras::SHEET_GRID_OPTS));
    sw.set_sheet_grid_idx(prefs.sheet_grid);
    sw.set_vsr_mode_opts(to_model(extras::VSR_MODE_OPTS));
    sw.set_vsr_mode_idx(if prefs.rtx_vsr { 1 } else { 0 });
    sw.set_vsr_scale_opts(to_model(extras::VSR_SCALE_OPTS));
    sw.set_vsr_scale_idx(prefs.rtx_vsr_scale_idx);
    sw.set_renderer_opts(to_model(extras::RENDERER_OPTS));
    sw.set_renderer_idx(prefs.renderer_idx);
}

fn sync_shortcuts(app: &App, sw: &SettingsWindow, map: &std::collections::HashMap<String, String>) {
    let mut ids = Vec::new();
    let mut labels = Vec::new();
    let mut keys = Vec::new();
    for (id, label, def) in extras::SHORTCUT_DEFAULTS {
        ids.push((*id).into());
        labels.push((*label).into());
        keys.push(map.get(*id).map_or(*def, String::as_str).into());
    }
    let id_m = slint::ModelRc::new(slint::VecModel::from(ids));
    let lbl_m = slint::ModelRc::new(slint::VecModel::from(labels));
    let key_m = slint::ModelRc::new(slint::VecModel::from(keys));
    app.set_shortcut_ids(id_m.clone());
    app.set_shortcut_labels(lbl_m.clone());
    app.set_shortcut_keys(key_m.clone());
    sw.set_shortcut_ids(id_m);
    sw.set_shortcut_labels(lbl_m);
    sw.set_shortcut_keys(key_m);
}

fn combo_string(text: &str, ctrl: bool, alt: bool, shift: bool) -> String {
    let mut parts = Vec::new();
    if ctrl { parts.push("ctrl"); }
    if alt { parts.push("alt"); }
    if shift { parts.push("shift"); }
    let lower = text.to_lowercase();
    parts.push(lower.as_str());
    parts.join("+")
}

fn cycle_track_safe(player: &mpv::Mpv, kind: &str, prop: &str) -> String {
    let list = extras::tracks(player, kind);
    if list.is_empty() {
        return if kind == "audio" { "No audio tracks" } else { "No subtitle tracks" }.to_string();
    }
    if list.len() == 1 {
        let (id, label, _) = &list[0];
        player.command(&["set", prop, &id.to_string()]);
        return label.clone();
    }
    let cur = list.iter().position(|(_, _, sel)| *sel).unwrap_or(0);
    let next = &list[(cur + 1) % list.len()];
    player.command(&["set", prop, &next.0.to_string()]);
    next.1.clone()
}

fn show_devices(app: &App, devices: &[cast::Device], status: &str) {
    let mut rows: Vec<slint::SharedString> = vec![status.into(), "Pause TV".into(), "Resume TV".into(), "Move TV to my position".into()];
    rows.extend(devices.iter().map(|d| d.name.as_str().into()));
    let len = rows.len();
    app.set_items(slint::ModelRc::new(slint::VecModel::from(rows)));
    app.set_item_subtitles(slint::ModelRc::new(slint::VecModel::from(vec!["".into(); len])));
    app.set_item_badges(slint::ModelRc::new(slint::VecModel::from(vec!["".into(); len])));
    app.set_item_is_dir(slint::ModelRc::new(slint::VecModel::from(vec![false; len])));
}

fn snapshot_player(p: &mpv::Mpv) -> Vec<(&'static str, String)> {
    vec![
        ("volume", p.text("volume")),
        ("speed", p.text("speed")),
        ("mute", if p.flag("mute") { "yes".into() } else { "no".into() }),
        ("aid", p.text("aid")),
        ("sid", p.text("sid")),
        ("deinterlace", if p.flag("deinterlace") { "yes".into() } else { "no".into() }),
    ]
}

fn apply_snapshot(p: &mpv::Mpv, snap: &[(&'static str, String)]) {
    for (k, v) in snap {
        if !v.is_empty() {
            p.command(&["set", k, v]);
        }
    }
}

fn native_hwnd(_app: &App) -> Option<*mut std::ffi::c_void> {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = _app.window().window_handle().window_handle() {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                return Some(win32.hwnd.get() as *mut std::ffi::c_void);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn ensure_linux_desktop_icon() {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        });
    let icon_dir = base.join("icons/hicolor/scalable/apps");
    let app_dir = base.join("applications");
    let icon_path = icon_dir.join("orbit.svg");
    let desktop_path = app_dir.join("orbit.desktop");
    if !icon_path.exists() {
        let _ = std::fs::create_dir_all(&icon_dir);
        let _ = std::fs::write(&icon_path, include_bytes!("../assets/icons/orbit.svg"));
    }
    if !desktop_path.exists() {
        let _ = std::fs::create_dir_all(&app_dir);
        let exe = std::env::var("APPIMAGE")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "orbit".to_string());
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Orbit\nGenericName=VR & 3D Media Player\nExec=\"{exe}\" %F\nIcon=orbit\nStartupWMClass=orbit\nTerminal=false\nCategories=AudioVideo;Video;Player;\n"
        );
        let _ = std::fs::write(&desktop_path, entry);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    ensure_linux_desktop_icon();
    let first_arg = std::env::args().nth(1);
    let Some(ipc_rx) = instance::init(first_arg.as_deref()) else {
        return Ok(()); // forwarded to already-running Orbit instance
    };
    slint::BackendSelector::new().require_opengl().select()?;
    let app = App::new()?;
    let settings_win = SettingsWindow::new()?;
    let audio_win = AudioWindow::new()?;
    let Some(mpv_instance) = mpv::Mpv::try_new() else {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Orbit — libmpv error")
            .set_description("Could not initialize libmpv. Please ensure libmpv is installed and compatible with this build of Orbit.")
            .show();
        return Err("libmpv initialization failed".into());
    };
    let player = Rc::new(RefCell::new(mpv_instance));
    let second: Shared<extras::Second> = Default::default();
    let prefs: Shared<extras::Prefs> = Default::default();
    let settings_saver = Rc::new(extras::SettingsSaver::new());
    extras::load_settings(&player.borrow(), &mut second.borrow_mut(), &mut prefs.borrow_mut());
    // Auto-detect OS and GPU at each startup and apply the safest optimal
    // renderer/hwdec profile so stale settings never trap Orbit in a crash loop.
    let hw_profile = hw_detect::detect_cached();
    hw_profile.apply(&player.borrow(), &mut prefs.borrow_mut());
    diag::seed_system_info(&hw_profile.summary, extras::has_tool("ffmpeg"), extras::has_tool("ffprobe"));
    settings_saver.request();
    extras::apply_eq_bands(&player.borrow(), &prefs.borrow().eq_bands, prefs.borrow().loudness_norm);
    app.invoke_apply_theme(prefs.borrow().theme);
    sync_settings(&app, &settings_win, &audio_win, &player.borrow(), &second.borrow(), &prefs.borrow());

    let shortcuts: Shared<std::collections::HashMap<String, String>> =
        Rc::new(RefCell::new(extras::load_shortcuts()));
    sync_shortcuts(&app, &settings_win, &shortcuts.borrow());

    let camera = Rc::new(RefCell::new(Camera {
        yaw: 0.0,
        pitch: 0.0,
        roll: prefs.borrow().vr_roll_deg.to_radians(),
        fov: prefs.borrow().fov_rad(),
        fisheye_fov: prefs.borrow().fisheye_fov_rad(),
        ipd: prefs.borrow().vr_ipd,
        swap_eyes: prefs.borrow().swap_eyes,
    }));
    let lib: Shared<Library> = Rc::new(RefCell::new(Library::load()));
    sync_recent(&app, &lib.borrow());

    let panel_state: Shared<PanelState> = Rc::new(RefCell::new(PanelState {
        browser_dir: library::home_dir(),
        browser_items: Vec::new(),
        filtered_map: Vec::new(),
        browse_cache: None,
        thumb_cache: std::collections::HashMap::new(),
        thumb_order: std::collections::VecDeque::new(),
        text_lower_cache: std::collections::HashMap::new(),
        badge_cache: std::collections::HashMap::new(),
    }));
    let preview: Shared<extras::Preview> = Default::default();
    let devices: Shared<Vec<cast::Device>> = Default::default();
    let (found, scan) = std::sync::mpsc::channel::<Vec<cast::Device>>();
    let hwnd = native_hwnd(&app);
    let mut controls = media::Controls::new(hwnd);
    let mut inhibitor = inhibitor::Inhibitor::new();
    // Gamepad input is off until the user selects a device in
    // Tools -> Gamepad (selection is per-session, never persisted).
    let gamepad_handle: Shared<Option<gamepad::Handle>> = Rc::new(RefCell::new(None));
    let gamepad_devices: Shared<Vec<gamepad::GamepadDevice>> =
        Rc::new(RefCell::new(gamepad::enumerate()));
    let gamepad_sel: Shared<i32> = Rc::new(RefCell::new(-1));
    sync_gamepad_devices(&app, &gamepad_devices.borrow());
    app.set_gamepad_idx(-1);
    let vsr_state: Shared<vsr::Vsr> = Rc::new(RefCell::new(vsr::Vsr::new(hwnd)));
    let toast_osd: Shared<Option<(String, Instant)>> = Default::default();
    let last_vol_drag: Shared<Option<Instant>> = Default::default();
    let pending_resume: Shared<Option<(String, f64)>> = Default::default();
    // Async ffprobe tagging: generation + expected (proj, layout) at load.
    let (probe_tx, probe_rx) = std::sync::mpsc::channel::<(u64, String, i32, i32)>();
    let probe_gen: Shared<u64> = Default::default();
    let probe_expect: Shared<Option<(u64, String, i32, i32, bool, bool)>> = Default::default();
    let sheet_running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Background library scans: kind 0 = add-to-playlist, 1 = rescan index.
    let (libscan_tx, libscan_rx) = std::sync::mpsc::channel::<(u8, Vec<library::MediaEntry>)>();
    let libscan_running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cast_busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Cast network ops run on worker threads; results drained by timer.
    // kind: 0 = stop/control, 1 = start.
    let (cast_tx, cast_rx) = std::sync::mpsc::channel::<(u8, Result<(), String>)>();
    let active_dev: Shared<Option<cast::Device>> = Default::default();
    let last_activity: Shared<Instant> = Rc::new(RefCell::new(Instant::now()));
    let pad_px: Shared<i32> = Default::default();
    let seek_pending: Shared<Option<(f64, Instant)>> = Default::default();
    let seek_last: Shared<Option<Instant>> = Default::default();
    let filter_pending: Shared<Option<Instant>> = Default::default();
    let preview_text_last: Shared<String> = Default::default();
    let vol_osd: Shared<Option<(String, Instant)>> = Default::default();
    let seek_osd: Shared<Option<(String, Instant)>> = Default::default();
    let rec_started: Shared<Option<Instant>> = Default::default();
    let is_casting: Shared<bool> = Default::default();

    // Every way of opening media goes through here. `at` overrides the resume point.
    let open: Rc<dyn Fn(String, Option<f64>)> = {
        let (weak, player, camera, lib, ps, prefs, pgen, pexpect, ptx, tst_hud) = (
            app.as_weak(), player.clone(), camera.clone(), lib.clone(), panel_state.clone(), prefs.clone(),
            probe_gen.clone(), probe_expect.clone(), probe_tx.clone(), toast_osd.clone(),
        );
        Rc::new(move |path, at| {
            let Some(app) = weak.upgrade() else { return };
            let player = player.borrow();
            let mut lib = lib.borrow_mut();
            if prefs.borrow().keep_history {
                lib.remember_with_duration(player.number("time-pos"), player.number("duration"));
            }
            let Some(path) = lib.choose(&path) else { return };
            let start = at.unwrap_or_else(|| lib.resume(&path));
            let (mut projection, mut layout) = detect(&path);
            let filename_projection = projection;
            let default_proj = prefs.borrow().default_projection;
            let vr_pref = lib.get_vr_pref(&path);
            // Probe asynchronously; today's precedence is reproduced by
            // the timer when the result arrives: probed projection only
            // fills a filename-unknown, non-defaulted projection; probed
            // layout overrides filename layout; a per-file vr_pref (or
            // any user change since load) blocks application entirely.
            let want_probe = vr_pref.is_none()
                && std::path::Path::new(&path).is_file();
            if default_proj > 0 { projection = default_proj - 1; }
            let mut output = 0;
            if let Some((sp, sl, so)) = vr_pref {
                projection = sp;
                layout = sl;
                output = so;
            }
            app.set_projection(projection);
            app.set_layout(layout);
            app.set_output(output);
            if projection != 0 || layout != 0 {
                let src = if vr_pref.is_some() {
                    "Saved"
                } else if default_proj > 0 {
                    "Default"
                } else {
                    "Filename"
                };
                *tst_hud.borrow_mut() = Some((
                    format!("Detected: {} · {src}", vr_pill_label(projection, layout)),
                    Instant::now(),
                ));
            }
            {
                let mut g = pgen.borrow_mut();
                *g += 1;
                let gen = *g;
                *pexpect.borrow_mut() = if want_probe {
                    Some((gen, path.clone(), projection, layout, filename_projection == 0, default_proj == 0))
                } else {
                    None
                };
                if want_probe {
                    extras::spawn_probe(path.clone(), gen, ptx.clone());
                }
            }
            *camera.borrow_mut() = Camera {
                yaw: 0.0,
                pitch: 0.0,
                roll: prefs.borrow().vr_roll_deg.to_radians(),
                fov: prefs.borrow().fov_rad(),
                fisheye_fov: prefs.borrow().fisheye_fov_rad(),
                ipd: prefs.borrow().vr_ipd,
                swap_eyes: prefs.borrow().swap_eyes,
            };
            let is_stream = path.starts_with("http://") || path.starts_with("https://");
            player.command(&["set", "start", &if !is_stream && start > 5.0 { start.to_string() } else { "none".into() }]);
            player.command(&["loadfile", &path]);
            player.command(&["set", "pause", "no"]);
            lib.current = Some(path);
            sync_recent(&app, &lib);
            refresh(&app, &lib, &mut ps.borrow_mut());
        })
    };

    let o = open.clone();
    app.on_open(move || {
        if let Some(file) = rfd::FileDialog::new().pick_file() {
            o(file.to_string_lossy().into_owned(), None);
        }
    });
    let o = open.clone();
    app.on_open_folder(move || {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            o(dir.to_string_lossy().into_owned(), None);
        }
    });
    let o = open.clone();
    app.on_enter(move |text| o(text.trim().to_string(), None));

    let (o, l, pr_res, weak) = (open.clone(), lib.clone(), pending_resume.clone(), app.as_weak());
    app.on_pick_recent(move |i| {
        let chosen = l.borrow().history.get(i as usize).cloned();
        if let Some((path, t)) = chosen {
            if t > 5.0 {
                if let Some(app) = weak.upgrade() {
                    app.set_resume_title(short(&path).into());
                    app.set_resume_time_text(clock(t).into());
                    app.set_resume_prompt(true);
                    *pr_res.borrow_mut() = Some((path, t));
                    return;
                }
            }
            o(path, Some(0.0));
        }
    });

    let (o, pr_res, weak) = (open.clone(), pending_resume.clone(), app.as_weak());
    app.on_resume_choice(move |choice| {
        if let Some(app) = weak.upgrade() {
            app.set_resume_prompt(false);
        }
        let Some((path, t)) = pr_res.borrow_mut().take() else { return };
        match choice {
            1 => o(path, Some(0.0)),
            2 => o(path, Some(t)),
            _ => {}
        }
    });

    let (o, l, ps, pr_res, weak) = (open.clone(), lib.clone(), panel_state.clone(), pending_resume.clone(), app.as_weak());
    let (p, cam, casting_flag) = (player.clone(), camera.clone(), is_casting.clone());
    let found_devices = devices.clone();
    let cast_tx_c = cast_tx.clone();
    let cast_busy_c = cast_busy.clone();
    let disc_tx = found.clone();
    let active_dev_c = active_dev.clone();
    app.on_pick(move |i| {
        let Some(app) = weak.upgrade() else { return };
        if app.get_panel() == 5 {
            if i == 0 {
                *casting_flag.borrow_mut() = false;
                // Row 0 doubles as rediscovery (matches its label).
                if !cast::discovering() {
                    let tx = disc_tx.clone();
                    std::thread::spawn(move || { let _ = tx.send(cast::discover()); });
                }
                let dev = active_dev_c.borrow_mut().take();
                if let Some(d) = dev {
                    if !cast_busy_c.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        let tx = cast_tx_c.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send((0, cast::stop(&d).map_err(|e| e.to_string())));
                        });
                    }
                }
            } else if i < 4 {
                let dev = active_dev_c.borrow().clone();
                if let Some(d) = dev {
                    if cast_busy_c.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let time = library::clock(p.borrow().number("time-pos"));
                    let tx = cast_tx_c.clone();
                    std::thread::spawn(move || {
                        let res = match i {
                            1 => cast::pause(&d),
                            2 => cast::resume(&d),
                            _ => cast::seek(&d, &time),
                        };
                        let _ = tx.send((0, res.map_err(|e| e.to_string())));
                    });
                }
            } else if let Some(d) = found_devices.borrow().get(i as usize - 4).cloned() {
                let path = p.borrow().text("path");
                p.borrow().command(&["set", "pause", "yes"]);
                if cast_busy_c.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                *active_dev_c.borrow_mut() = Some(d.clone());
                let tx = cast_tx_c.clone();
                std::thread::spawn(move || {
                    let _ = tx.send((1, cast::cast(&d, path).map_err(|e| e.to_string())));
                });
            }
            return;
        }
        if app.get_panel() == 4 { return; }
        let real = ps.borrow().filtered_map.get(i as usize).copied();
        let Some(real) = real else { return };
        if app.get_panel() == 6 && app.get_library_tab() == 0 {
            let item = ps.borrow().browser_items.get(real).cloned();
            if let Some(item) = item {
                if item.is_dir {
                    ps.borrow_mut().browser_dir = PathBuf::from(item.path);
                    refresh(&app, &l.borrow(), &mut ps.borrow_mut());
                } else {
                    o(item.path, None);
                }
            }
            return;
        }
        let bookmark_restore = if app.get_panel() == 3 {
            l.borrow().marks.get(real).cloned()
        } else { None };
        if app.get_panel() == 2 {
            let entry = l.borrow().history.get(real).cloned();
            if let Some((path, t)) = entry {
                if t > 5.0 {
                    app.set_resume_title(short(&path).into());
                    app.set_resume_time_text(clock(t).into());
                    app.set_resume_prompt(true);
                    *pr_res.borrow_mut() = Some((path, t));
                } else {
                    o(path, Some(0.0));
                }
            }
            return;
        }
        let chosen = {
            let l = l.borrow();
            match app.get_panel() {
                1 => l.playlist.get(real).map(|p| (p.clone(), None)),
                3 => l.marks.get(real).map(|m| (m.path.clone(), Some(m.time))),
                6 => l.media_index.items.get(real).map(|e| (e.path.clone(), None)),
                _ => None,
            }
        };
        if let Some((path, at)) = chosen {
            o(path, at);
            if let Some(bm) = bookmark_restore {
                app.set_projection(bm.projection);
                let mut c = cam.borrow_mut();
                c.yaw = bm.yaw;
                c.pitch = bm.pitch;
                c.fov = bm.fov;
            }
        }
    });

    let (l, ps, weak) = (lib.clone(), panel_state.clone(), app.as_weak());
    app.on_row_action(move |i, act| {
        let Some(app) = weak.upgrade() else { return };
        if act == "lib-remove-folder" {
            let mut lib = l.borrow_mut();
            if let Some(dir) = lib.media_index.folders.get(i as usize).cloned() {
                lib.remove_library_folder(&dir);
                refresh(&app, &lib, &mut ps.borrow_mut());
            }
            return;
        }
        let real = ps.borrow().filtered_map.get(i as usize).copied();
        let Some(real) = real else { return };
        let mut lib = l.borrow_mut();
        match (app.get_panel(), act.as_str()) {
            (1, "up") => lib.playlist_move(real, -1),
            (1, "down") => lib.playlist_move(real, 1),
            (1, "remove") => lib.playlist_remove(real),
            (2, "remove") => { lib.history_remove(real); sync_recent(&app, &lib); }
            (3, "remove") => lib.bookmark_remove(real),
            (6, "queue") => {
                let path = if app.get_library_tab() == 0 {
                    ps.borrow().browser_items.get(real).filter(|it| !it.is_dir).map(|it| it.path.clone())
                } else {
                    lib.media_index.items.get(real).map(|e| e.path.clone())
                };
                if let Some(p) = path { lib.playlist_add(&p); }
            }
            _ => {}
        }
        refresh(&app, &lib, &mut ps.borrow_mut());
    });

    let (l, p, ps, cam, weak) = (lib.clone(), player.clone(), panel_state.clone(), camera.clone(), app.as_weak());
    let libscan_tx_c = libscan_tx.clone();
    let libscan_flag = libscan_running.clone();
    app.on_panel_action(move |act| {
        let Some(app) = weak.upgrade() else { return };
        let panel = app.get_panel();
        match (panel, act.as_str()) {
            (1, "add-file") => {
                if let Some(file) = rfd::FileDialog::new().pick_file() {
                    l.borrow_mut().playlist_add(&file.to_string_lossy());
                }
            }
            (1, "add-folder") => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    if !libscan_flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        let tx = libscan_tx_c.clone();
                        std::thread::spawn(move || {
                            let entries = library::scan_dir_recursive(&dir);
                            let _ = tx.send((0, entries));
                        });
                    }
                }
            }
            (1, "shuffle") => l.borrow_mut().playlist_shuffle(),
            (1, "sort") => l.borrow_mut().playlist_sort(),
            (1, "clear") => l.borrow_mut().playlist_clear(),
            (1, "import-m3u") => {
                if let Some(file) = rfd::FileDialog::new().add_filter("Playlists", &["m3u", "m3u8"]).pick_file() {
                    let count = l.borrow_mut().import_m3u(&file);
                    p.borrow().command(&["show-text", &format!("Imported {count} entries")]);
                }
            }
            (1, "export-m3u") => {
                if let Some(file) = rfd::FileDialog::new().add_filter("M3U8 Playlist", &["m3u8", "m3u"]).set_file_name("orbit-playlist.m3u8").save_file() {
                    if let Err(e) = l.borrow().export_m3u(&file) {
                        eprintln!("export m3u: {e}");
                    } else {
                        p.borrow().command(&["show-text", "Playlist exported"]);
                    }
                }
            }
            (2, "clear") => { l.borrow_mut().history_clear(); sync_recent(&app, &l.borrow()); }
            (_, "add-bookmark") => {
                let c = cam.borrow();
                l.borrow_mut().bookmark(p.borrow().number("time-pos"), app.get_projection(), c.yaw, c.pitch, c.fov);
            }
            (3, "clear") => l.borrow_mut().bookmark_clear(),
            (6, "lib-tab-files") => { app.set_library_tab(0); }
            (6, "lib-tab-index") => { app.set_library_tab(1); }
            (6, "lib-filter") => {}
            (6, "dir-up") => {
                let mut ps_b = ps.borrow_mut();
                if let Some(parent) = ps_b.browser_dir.parent().map(PathBuf::from) {
                    ps_b.browser_dir = parent;
                }
            }
            (6, "dir-home") => {
                ps.borrow_mut().browser_dir = library::home_dir();
            }
            (6, "lib-add-folder") => {
                let chosen = if app.get_library_tab() == 0 {
                    Some(ps.borrow().browser_dir.clone())
                } else {
                    rfd::FileDialog::new().pick_folder()
                };
                if let Some(dir) = chosen {
                    l.borrow_mut().add_library_folder(&dir.to_string_lossy());
                    let folders = l.borrow().media_index.folders.clone();
                    if !libscan_flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        let tx = libscan_tx_c.clone();
                        let vis = app.get_visual_stereo_detect();
                        let existing: std::collections::HashMap<String, probe::MediaProbe> = l
                            .borrow()
                            .media_index
                            .items
                            .iter()
                            .filter(|i| i.probe.probed)
                            .map(|i| (i.path.clone(), i.probe.clone()))
                            .collect();
                        std::thread::spawn(move || {
                            let mut items = library::scan_folders(&folders);
                            for it in &mut items {
                                if let Some(prev) = existing.get(&it.path) {
                                    if prev.size == it.size && prev.probe_version == probe::PROBE_VERSION && (!vis || prev.stereo != 0) {
                                        it.probe = prev.clone();
                                        it.duration = prev.duration;
                                        it.width = prev.width;
                                        it.height = prev.height;
                                        it.vcodec = prev.vcodec.clone();
                                        it.acodec = prev.acodec.clone();
                                        continue;
                                    }
                                }
                                if let Some(prb) = probe::probe_file(&it.path, vis) {
                                    it.duration = prb.duration;
                                    it.width = prb.width;
                                    it.height = prb.height;
                                    it.vcodec = prb.vcodec.clone();
                                    it.acodec = prb.acodec.clone();
                                    it.probe = prb;
                                }
                            }
                            let _ = tx.send((1, items));
                        });
                    }
                }
            }
            (6, "lib-rescan") => {
                let folders = l.borrow().media_index.folders.clone();
                if !libscan_flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    let tx = libscan_tx_c.clone();
                    let vis = app.get_visual_stereo_detect();
                    let existing: std::collections::HashMap<String, probe::MediaProbe> = l
                        .borrow()
                        .media_index
                        .items
                        .iter()
                        .filter(|i| i.probe.probed)
                        .map(|i| (i.path.clone(), i.probe.clone()))
                        .collect();
                    std::thread::spawn(move || {
                        let mut items = library::scan_folders(&folders);
                        for it in &mut items {
                            if let Some(prev) = existing.get(&it.path) {
                                if prev.size == it.size && prev.probe_version == probe::PROBE_VERSION && (!vis || prev.stereo != 0) {
                                    it.probe = prev.clone();
                                    it.duration = prev.duration;
                                    it.width = prev.width;
                                    it.height = prev.height;
                                    it.vcodec = prev.vcodec.clone();
                                    it.acodec = prev.acodec.clone();
                                    continue;
                                }
                            }
                            if let Some(prb) = probe::probe_file(&it.path, vis) {
                                it.duration = prb.duration;
                                it.width = prb.width;
                                it.height = prb.height;
                                it.vcodec = prb.vcodec.clone();
                                it.acodec = prb.acodec.clone();
                                it.probe = prb;
                            }
                        }
                        let _ = tx.send((1, items));
                    });
                }
            }
            _ => {}
        }
        refresh(&app, &l.borrow(), &mut ps.borrow_mut());
    });

    let (l, ps, weak, fp) = (lib.clone(), panel_state.clone(), app.as_weak(), filter_pending.clone());
    let _ = (l, ps);
    app.on_filter_changed(move |_| {
        let _ = weak.upgrade();
        *fp.borrow_mut() = Some(Instant::now());
    });

    let (p, s, pr, cam, weak, sw_weak, aw_weak, saver, tst_hud_sc, vs_sc) = (
        player.clone(), second.clone(), prefs.clone(), camera.clone(), app.as_weak(), settings_win.as_weak(), audio_win.as_weak(), settings_saver.clone(), toast_osd.clone(), vsr_state.clone(),
    );
    app.on_setting_changed(move |key, idx| {
        let Some(app) = weak.upgrade() else { return };
        {
            // Route to the active player (embedded child when VSR is on),
            // not always the hidden GL instance.
            let vsb = vs_sc.borrow();
            let glb = p.borrow();
            let target: &mpv::Mpv = vsb.player().unwrap_or(&glb);
            extras::apply_setting(key.as_str(), idx, target, &mut s.borrow_mut(), &mut pr.borrow_mut(), &saver);
        }
        if key == "theme" {
            app.invoke_apply_theme(pr.borrow().theme);
        } else if key == "swap-eyes" {
            let se = pr.borrow().swap_eyes;
            cam.borrow_mut().swap_eyes = se;
            app.set_swap_eyes(se);
            if let Some(sw) = sw_weak.upgrade() { sw.set_swap_eyes(se); }
        } else if key == "hwdec" {
            let vsb = vs_sc.borrow();
            let glb = p.borrow();
            let gl_p: &mpv::Mpv = vsb.player().unwrap_or(&glb);
            let req = gl_p.text("hwdec");
            let path = gl_p.text("path");
            if !path.is_empty() {
                let pos = gl_p.number("time-pos");
                let paused = gl_p.text("pause");
                gl_p.command(&["loadfile", &path, "replace", "-1", &format!("start={pos:.2}")]);
                gl_p.command(&["set", "pause", &paused]);
            }
            *tst_hud_sc.borrow_mut() = Some((format!("Hwdec set to {req} — reloading decoder"), Instant::now()));
        } else if key == "fisheye-fov" {
            cam.borrow_mut().fisheye_fov = pr.borrow().fisheye_fov_rad();
        } else if key == "show-welcome" {
            let sw_on = pr.borrow().show_welcome;
            app.set_show_welcome(sw_on);
            if let Some(sw) = sw_weak.upgrade() { sw.set_show_welcome(sw_on); }
        } else if key == "eq-preset" || key == "loudness-norm" || key == "primary-audio-delay-ms" {
            let pb = pr.borrow();
            if let Some(sw) = sw_weak.upgrade() {
                sw.set_eq_preset_idx(pb.eq_preset_idx);
                sw.set_loudness_norm(pb.loudness_norm);
                sw.set_primary_audio_delay_ms(pb.primary_audio_delay_ms);
            }
            if let Some(aw) = aw_weak.upgrade() {
                aw.set_eq_preset_idx(pb.eq_preset_idx);
                aw.set_loudness_norm(pb.loudness_norm);
                aw.set_primary_audio_delay_ms(pb.primary_audio_delay_ms);
            }
        }
        // Resync all windows so indices changed via menus/settings agree.
        if let (Some(sw), Some(aw)) = (sw_weak.upgrade(), aw_weak.upgrade()) {
            sync_settings(&app, &sw, &aw, &p.borrow(), &s.borrow(), &pr.borrow());
        }
    });

    let (sc, weak, sw_weak) = (shortcuts.clone(), app.as_weak(), settings_win.as_weak());
    app.on_shortcut_edited(move |id, key| {
        let cleaned = key.trim().to_lowercase();
        if cleaned.is_empty() { return; }
        sc.borrow_mut().insert(id.to_string(), cleaned);
        extras::save_shortcuts(&sc.borrow());
        if let (Some(app), Some(sw)) = (weak.upgrade(), sw_weak.upgrade()) {
            sync_shortcuts(&app, &sw, &sc.borrow());
        }
    });
    let weak_app = app.as_weak();
    settings_win.on_shortcut_edited(move |id, key| {
        if let Some(app) = weak_app.upgrade() { app.invoke_shortcut_edited(id, key); }
    });

    let (sc, weak, sw_weak) = (shortcuts.clone(), app.as_weak(), settings_win.as_weak());
    app.on_shortcut_reset(move || {
        let mut map = sc.borrow_mut();
        map.clear();
        for (id, _, def) in extras::SHORTCUT_DEFAULTS {
            map.insert(id.to_string(), def.to_string());
        }
        extras::save_shortcuts(&map);
        if let (Some(app), Some(sw)) = (weak.upgrade(), sw_weak.upgrade()) {
            sync_shortcuts(&app, &sw, &map);
        }
    });
    let weak_app = app.as_weak();
    settings_win.on_shortcut_reset(move || {
        if let Some(app) = weak_app.upgrade() { app.invoke_shortcut_reset(); }
    });
    let weak_app = app.as_weak();
    settings_win.on_setting_changed(move |key, idx| {
        if let Some(app) = weak_app.upgrade() { app.invoke_setting_changed(key, idx); }
    });
    let weak_app = app.as_weak();
    settings_win.on_action(move |act| {
        if let Some(app) = weak_app.upgrade() { app.invoke_action(act); }
    });
    let (p, _s, pr, stream_saver) = (player.clone(), second.clone(), prefs.clone(), settings_saver.clone());
    settings_win.on_stream_opt_edited(move |key, val| {
        let mut prefs = pr.borrow_mut();
        let v = val.trim().to_string();
        match key.as_str() {
            "stream-ua" => {
                prefs.stream_user_agent = v.clone();
                p.borrow().command(&["set", "user-agent", &v]);
            }
            "stream-proxy" => {
                prefs.stream_proxy = v.clone();
                p.borrow().command(&["set", "http-proxy", &v]);
            }
            "stream-referer" => {
                prefs.stream_referer = v.clone();
                p.borrow().command(&["set", "referrer", &v]);
            }
            _ => {}
        }
        stream_saver.request();
    });
    let sw_weak = settings_win.as_weak();
    settings_win.on_close_requested(move || {
        if let Some(sw) = sw_weak.upgrade() { let _ = sw.hide(); }
    });
    let weak_app = app.as_weak();
    audio_win.on_setting_changed(move |key, idx| {
        if let Some(app) = weak_app.upgrade() { app.invoke_setting_changed(key, idx); }
    });
    let (pr_eq, p_eq, vs_eq, saver_eq) = (prefs.clone(), player.clone(), vsr_state.clone(), settings_saver.clone());
    audio_win.on_eq_band_changed(move |idx, val| {
        let mut pb = pr_eq.borrow_mut();
        if let Some(slot) = pb.eq_bands.get_mut(idx as usize) {
            *slot = val.clamp(-12.0, 12.0);
        }
        let vs_b = vs_eq.borrow();
        let gl_p = p_eq.borrow();
        let target = vs_b.player().unwrap_or(&gl_p);
        extras::apply_eq_bands(target, &pb.eq_bands, pb.loudness_norm);
        saver_eq.request();
    });
    let (pr_eq, p_eq, vs_eq, saver_eq, aw_weak_eq) = (prefs.clone(), player.clone(), vsr_state.clone(), settings_saver.clone(), audio_win.as_weak());
    audio_win.on_eq_reset(move || {
        let mut pb = pr_eq.borrow_mut();
        pb.eq_preset_idx = 0;
        pb.eq_bands = [0.0; 5];
        pb.primary_audio_delay_ms = 0;
        let vs_b = vs_eq.borrow();
        let gl_p = p_eq.borrow();
        let target = vs_b.player().unwrap_or(&gl_p);
        extras::apply_eq_bands(target, &pb.eq_bands, pb.loudness_norm);
        target.command(&["set", "audio-delay", "0"]);
        if let Some(aw) = aw_weak_eq.upgrade() {
            aw.set_eq_preset_idx(0);
            aw.set_eq_b0(0.0);
            aw.set_eq_b1(0.0);
            aw.set_eq_b2(0.0);
            aw.set_eq_b3(0.0);
            aw.set_eq_b4(0.0);
            aw.set_primary_audio_delay_ms(0);
        }
        saver_eq.request();
    });
    let (p_dg, vs_dg, pr_dg, sw_weak_dg, app_weak_dg) = (player.clone(), vsr_state.clone(), prefs.clone(), settings_win.as_weak(), app.as_weak());
    settings_win.on_refresh_diagnostics(move || {
        let Some(sw) = sw_weak_dg.upgrade() else { return };
        let vs_b = vs_dg.borrow();
        let gl_p = p_dg.borrow();
        let active = vs_b.player().unwrap_or(&gl_p);
        let r_name = extras::RENDERER_OPTS.get(pr_dg.borrow().renderer_idx.max(0) as usize).copied().unwrap_or("OpenGL");
        let vr_label = app_weak_dg.upgrade().map(|a| vr_pill_label(a.get_projection(), a.get_layout())).unwrap_or_default();
        let diag_txt = format!(
            "Renderer: {r_name}\nHwdec: {} (req: {})\nVideo: {} {}x{} {:.2} fps\nDropped frames: {}\nBuffer cache: {:.1} s\nBitrate: {:.0} kbps\nAudio: {} {} ch {} Hz\nVR mode: {vr_label}\nhw_detect: {}",
            active.text("hwdec-current"),
            active.text("hwdec"),
            active.text("video-codec"),
            active.number("width") as i32,
            active.number("height") as i32,
            active.number("estimated-vf-fps"),
            active.number("frame-drop-count") as i32,
            active.number("demuxer-cache-duration"),
            active.number("video-bitrate") / 1000.0,
            active.text("audio-codec-name"),
            active.number("audio-params/channel-count") as i32,
            active.number("audio-params/samplerate") as i32,
            hw_detect::detect_cached().summary,
        );
        sw.set_diagnostics_text(diag_txt.into());
        sw.set_console_log_text(diag::snapshot().into());
    });
    let aw_weak = audio_win.as_weak();
    audio_win.on_close_requested(move || {
        if let Some(aw) = aw_weak.upgrade() { let _ = aw.hide(); }
    });

    let (sc, weak) = (shortcuts.clone(), app.as_weak());
    app.on_custom_key(move |text, ctrl, alt, shift| {
        let pressed = combo_string(text.as_str(), ctrl, alt, shift);
        let action_id = sc.borrow().iter().find(|(_, v)| **v == pressed).map(|(k, _)| k.clone());
        let (Some(id), Some(app)) = (action_id, weak.upgrade()) else { return false };
        match id.as_str() {
            "fullscreen" => app.invoke_action("fullscreen".into()),
            "mute" => app.invoke_action("cycle mute".into()),
            "recenter" => app.invoke_recenter(),
            "bookmark" => app.invoke_action("bookmark".into()),
            "screenshot" => app.invoke_action("screenshot".into()),
            "sheet" => app.invoke_action("sheet".into()),
            "record-view" => app.invoke_action("record-view".into()),
            "record" => app.invoke_action("record".into()),
            "open-file" => app.invoke_open(),
            "open-url" => app.set_url(true),
            "open-folder" => app.invoke_open_folder(),
            "open-disc" => app.invoke_action("discnav menu".into()),
            _ => return false,
        }
        true
    });

    let (o, l, p, ps, cam, pr, vs, weak, sw_weak, aw_weak, action_saver) = (
        open.clone(), lib.clone(), player.clone(), panel_state.clone(),
        camera.clone(), prefs.clone(), vsr_state.clone(), app.as_weak(), settings_win.as_weak(), audio_win.as_weak(), settings_saver.clone(),
    );
    let s = second.clone();
    let (gp_h, gp_devs, gp_sel) = (gamepad_handle.clone(), gamepad_devices.clone(), gamepad_sel.clone());
    let sheet_flag = sheet_running.clone();
    let (found_list, sender) = (devices.clone(), found.clone());
    let (vol_drag, vol_hud, rec_clock, tst_hud_act) = (last_vol_drag.clone(), vol_osd.clone(), rec_started.clone(), toast_osd.clone());
    app.on_action(move |action| {
        let Some(app) = weak.upgrade() else { return };
        match action.as_str() {
            "previous" | "next" => {
                let step = if action.as_str() == "next" { 1 } else { -1 };
                let path = l.borrow().neighbour(step);
                if let Some(path) = path { o(path, None); }
            }
            "bookmark" => {
                let c = cam.borrow();
                l.borrow_mut().bookmark(p.borrow().number("time-pos"), app.get_projection(), c.yaw, c.pitch, c.fov);
                refresh(&app, &l.borrow(), &mut ps.borrow_mut());
            }
            "fullscreen" => app.window().set_fullscreen(!app.window().is_fullscreen()),
            "open-sub" => {
                if let Some(file) = rfd::FileDialog::new()
                    .add_filter("Subtitles", &["srt", "ass", "ssa", "vtt", "sub", "idx"])
                    .pick_file()
                {
                    let sub_path = file.to_string_lossy().into_owned();
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    active.command(&["sub-add", &sub_path]);
                    *tst_hud_act.borrow_mut() = Some(("Subtitle loaded".to_string(), Instant::now()));
                }
            }
            "screenshot" => {
                let file = stamp_in(&pr.borrow().capture_path(), "png");
                let vs_b = vs.borrow();
                let gl_p = p.borrow();
                let active = vs_b.player().unwrap_or(&gl_p);
                active.command(&["screenshot-to-file", &file, "video"]);
            }
            "record" => {
                let player = p.borrow();
                let starting = player.text("stream-record").is_empty();
                let file = if starting { stamp_in(&pr.borrow().capture_path(), "mkv") } else { String::new() };
                player.command(&["set", "stream-record", &file]);
                *rec_clock.borrow_mut() = if starting { Some(Instant::now()) } else { None };
                app.window().request_redraw();
                *tst_hud_act.borrow_mut() = Some((if starting { "Recording" } else { "Recording stopped" }.to_string(), Instant::now()));
            }
            "record-view" => {
                if vs.borrow().active() {
                    *tst_hud_act.borrow_mut() = Some(("Record view unavailable with embedded renderer".to_string(), Instant::now()));
                    return;
                }
                let path = p.borrow().text("path");
                let out_dir = pr.borrow().capture_path();
                let on = record::toggle(&path, &out_dir, true);
                *rec_clock.borrow_mut() = if on { Some(Instant::now()) } else { None };
                *tst_hud_act.borrow_mut() = Some((if on { "Recording view" } else { "View recording saved" }.to_string(), Instant::now()));
            }
            "pick-capture-dir" => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    let mut prefs = pr.borrow_mut();
                    prefs.capture_dir = dir.to_string_lossy().into_owned();
                    app.set_capture_dir_text(prefs.capture_dir.as_str().into());
                    if let Some(sw) = sw_weak.upgrade() { sw.set_capture_dir_text(prefs.capture_dir.as_str().into()); }
                    action_saver.request();
                }
            }
            "reset-capture-dir" => {
                let mut prefs = pr.borrow_mut();
                prefs.capture_dir = library::default_videos_dir().to_string_lossy().into_owned();
                app.set_capture_dir_text(prefs.capture_dir.as_str().into());
                if let Some(sw) = sw_weak.upgrade() { sw.set_capture_dir_text(prefs.capture_dir.as_str().into()); }
                action_saver.request();
            }
            "cycle audio" => {
                let vs_b = vs.borrow();
                let gl_p = p.borrow();
                let active = vs_b.player().unwrap_or(&gl_p);
                let msg = cycle_track_safe(active, "audio", "aid");
                *tst_hud_act.borrow_mut() = Some((msg, Instant::now()));
            }
            "cycle sub" => {
                let vs_b = vs.borrow();
                let gl_p = p.borrow();
                let active = vs_b.player().unwrap_or(&gl_p);
                let msg = cycle_track_safe(active, "sub", "sid");
                *tst_hud_act.borrow_mut() = Some((msg, Instant::now()));
            }
            "stop-recording" => {
                record::stop();
                p.borrow().command(&["set", "stream-record", ""]);
                *rec_clock.borrow_mut() = None;
                *tst_hud_act.borrow_mut() = Some(("Recording stopped".to_string(), Instant::now()));
            }
            "sheet" => {
                let path = {
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    vs_b.player().unwrap_or(&gl_p).text("path")
                };
                if path.is_empty() {
                    *tst_hud_act.borrow_mut() = Some(("No video open".to_string(), Instant::now()));
                    return;
                }
                let duration = {
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    vs_b.player().unwrap_or(&gl_p).number("duration")
                };
                if duration <= 0.0 { return; }
                if sheet_flag.load(std::sync::atomic::Ordering::Relaxed) {
                    *tst_hud_act.borrow_mut() = Some(("Thumbnail sheet already generating...".to_string(), Instant::now()));
                    return;
                }
                sheet_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                let sheet_flag = sheet_flag.clone();
                let dim = pr.borrow().grid_dim();
                let count = (dim * dim) as f64;
                let fps = (count / duration).max(0.01);
                let filter = format!("fps={fps:.5},scale=320:-1,tile={dim}x{dim}");
                let out_dir = pr.borrow().capture_path();
                let out_file = stamp_in(&out_dir, "jpg");
                eprintln!("sheet: generating {out_file} from {path}");
                *tst_hud_act.borrow_mut() = Some(("Generating thumbnail sheet...".to_string(), Instant::now()));
                std::thread::spawn(move || {
                    // Timeout: a hung ffmpeg must not leak this thread
                    // (and the single-flight flag) forever.
                    let spawned = extras::bg_cmd("ffmpeg")
                        .args(["-nostdin", "-v", "error", "-y", "-i", &path, "-vf", &filter, "-frames:v", "1", "-update", "1", &out_file])
                        .spawn();
                    let status = match spawned {
                        Ok(mut child) => {
                            let deadline = Instant::now() + std::time::Duration::from_secs(300);
                            loop {
                                match child.try_wait() {
                                    Ok(Some(s)) => break Ok(s),
                                    Ok(None) => {
                                        if Instant::now() >= deadline {
                                            let _ = child.kill();
                                            let _ = child.wait();
                                            break Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "sheet ffmpeg timeout"));
                                        }
                                        std::thread::sleep(std::time::Duration::from_millis(100));
                                    }
                                    Err(e) => break Err(e),
                                }
                            }
                        }
                        Err(e) => Err(e),
                    };
                    match status {
                        Ok(s) if s.success() => eprintln!("sheet: saved {out_file}"),
                        Ok(s) => eprintln!("sheet: ffmpeg exited with {s}"),
                        Err(e) => eprintln!("sheet: ffmpeg could not start: {e}"),
                    }
                    sheet_flag.store(false, std::sync::atomic::Ordering::Relaxed);
                });
            }
            "clear-history" => {
                l.borrow_mut().history_clear();
                sync_recent(&app, &l.borrow());
                refresh(&app, &l.borrow(), &mut ps.borrow_mut());
            }
            "lib-add-folder" => {
                app.set_panel(6);
                app.set_library_tab(1);
                app.invoke_panel_action("lib-add-folder".into());
            }
            "lib-rescan" => {
                app.set_panel(6);
                app.set_library_tab(1);
                app.invoke_panel_action("lib-rescan".into());
            }
            "toggle-pip" => {
                let on = !app.get_pip_mode();
                app.set_pip_mode(on);
                let size = if on {
                    slint::LogicalSize::new(420.0, 240.0)
                } else {
                    slint::LogicalSize::new(1180.0, 740.0)
                };
                app.window().set_size(size);
            }
            "toggle-stats" => {
                app.set_show_stats(!app.get_show_stats());
            }
            "toggle-hflip" => {
                let vs_b = vs.borrow();
                let gl_p = p.borrow();
                let active = vs_b.player().unwrap_or(&gl_p);
                let cur = active.text("vf");
                if cur.contains("hflip") {
                    active.command(&["set", "vf", ""]);
                } else {
                    if active.text("hwdec") == "auto" { active.command(&["set", "hwdec", "auto-copy"]); }
                    active.command(&["set", "vf", "hflip"]);
                }
            }
            "toggle-vflip" => {
                let vs_b = vs.borrow();
                let gl_p = p.borrow();
                let active = vs_b.player().unwrap_or(&gl_p);
                let cur = active.text("vf");
                if cur.contains("vflip") {
                    active.command(&["set", "vf", ""]);
                } else {
                    if active.text("hwdec") == "auto" { active.command(&["set", "hwdec", "auto-copy"]); }
                    active.command(&["set", "vf", "vflip"]);
                }
            }
            "refresh-about" => {
                let mpv_ver = p.borrow().text("mpv-version");
                let ff = if extras::has_tool("ffmpeg") { "Found" } else { "Missing" };
                let fp = if extras::has_tool("ffprobe") { "Found" } else { "Missing" };
                let info = format!(
                    "Engine: {mpv_ver}\nffmpeg: {ff}  |  ffprobe: {fp}\nRenderer: {}",
                    extras::RENDERER_OPTS.get(pr.borrow().renderer_idx.max(0) as usize).copied().unwrap_or("OpenGL")
                );
                app.set_about_text(info.into());
            }
            "open-audio-win" => {
                if let Some(aw) = aw_weak.upgrade() {
                    let pb = pr.borrow();
                    aw.set_eq_preset_opts(to_model(extras::EQ_PRESET_OPTS));
                    aw.set_eq_preset_idx(pb.eq_preset_idx);
                    aw.set_loudness_norm(pb.loudness_norm);
                    aw.set_primary_audio_delay_ms(pb.primary_audio_delay_ms);
                    let _ = aw.show();
                }
            }
            "reset-video" => {
                let vs_b = vs.borrow();
                let gl_p = p.borrow();
                let active = vs_b.player().unwrap_or(&gl_p);
                active.command(&["set", "video-aspect-override", "no"]);
                active.command(&["set", "video-aspect-method", "container"]);
                active.command(&["set", "keepaspect", "yes"]);
                active.command(&["set", "vf", ""]);
                active.command(&["set", "video-rotate", "0"]);
                active.command(&["set", "video-pan-x", "0"]);
                active.command(&["set", "video-pan-y", "0"]);
                active.command(&["set", "video-zoom", "0"]);
                *pad_px.borrow_mut() = 0;
                app.set_cur_aspect("-1".into());
                app.set_cur_crop("none".into());
                app.set_cur_extend("none".into());
                app.set_keep_aspect(true);
                *tst_hud_act.borrow_mut() = Some(("Video position reset".to_string(), Instant::now()));
            }
            other => {
                if other == "gamepad-off" {
                    if let Some(h) = gp_h.borrow_mut().take() { h.stop(); }
                    *gp_sel.borrow_mut() = -1;
                    app.set_gamepad_idx(-1);
                    return;
                }
                if other == "gamepad-rescan" {
                    let keep_id = {
                        let sel = *gp_sel.borrow();
                        if sel >= 0 {
                            gp_devs.borrow().get(sel as usize).map(|d| d.id.clone())
                        } else {
                            None
                        }
                    };
                    *gp_devs.borrow_mut() = gamepad::enumerate();
                    sync_gamepad_devices(&app, &gp_devs.borrow());
                    if let Some(id) = keep_id {
                        match gp_devs.borrow().iter().position(|d| d.id == id) {
                            Some(pos) => {
                                *gp_sel.borrow_mut() = pos as i32;
                                app.set_gamepad_idx(pos as i32);
                            }
                            None => {
                                if let Some(h) = gp_h.borrow_mut().take() { h.stop(); }
                                *gp_sel.borrow_mut() = -1;
                                app.set_gamepad_idx(-1);
                            }
                        }
                    }
                    return;
                }
                if let Some(v) = other.strip_prefix("gamepad-select ") {
                    if let Ok(idx) = v.parse::<usize>() {
                        let device = gp_devs.borrow().get(idx).cloned();
                        if let Some(device) = device {
                            if let Some(h) = gp_h.borrow_mut().take() { h.stop(); }
                            *gp_h.borrow_mut() = Some(gamepad::start(&device));
                            *gp_sel.borrow_mut() = idx as i32;
                            app.set_gamepad_idx(idx as i32);
                        }
                    }
                    return;
                }
                if let Some(v) = other.strip_prefix("set-vr-roll ") {
                    if let Ok(deg) = v.parse::<f32>() {
                        pr.borrow_mut().vr_roll_deg = deg;
                        cam.borrow_mut().roll = deg.to_radians();
                        action_saver.request();
                    }
                    return;
                }
                if let Some(v) = other.strip_prefix("set-vr-ipd ") {
                    if let Ok(ipd) = v.parse::<f32>() {
                        let clamped = ipd.clamp(-0.05, 0.05);
                        pr.borrow_mut().vr_ipd = clamped;
                        cam.borrow_mut().ipd = clamped;
                        action_saver.request();
                    }
                    return;
                }
                if let Some(mode) = other.strip_prefix("repeat ") {
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    match mode {
                        "one" => {
                            active.command(&["set", "loop-file", "inf"]);
                            active.command(&["set", "loop-playlist", "no"]);
                            app.set_repeat_mode(1);
                        }
                        "all" => {
                            active.command(&["set", "loop-file", "no"]);
                            active.command(&["set", "loop-playlist", "inf"]);
                            app.set_repeat_mode(2);
                        }
                        _ => {
                            active.command(&["set", "loop-file", "no"]);
                            active.command(&["set", "loop-playlist", "no"]);
                            app.set_repeat_mode(0);
                        }
                    }
                    return;
                }
                if let Some(ka) = other.strip_prefix("keepaspect ") {
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    active.command(&["set", "keepaspect", ka]);
                    app.set_keep_aspect(ka == "yes");
                    return;
                }
                if let Some(ext) = other.strip_prefix("extend ") {
                    if ext != "none" && app.get_projection() != 0 {
                        *tst_hud_act.borrow_mut() = Some(("Extend/Crop disabled in VR mode (keeps GPU speed)".to_string(), Instant::now()));
                        return;
                    }
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    if ext != "none" && active.text("hwdec") == "auto" {
                        active.command(&["set", "hwdec", "auto-copy"]);
                    }
                    let vf = match ext {
                        "4:3" => "lavfi=[pad=w='max(iw,ih*4/3)':h='max(ih,iw*3/4)':x=(ow-iw)/2:y=(oh-ih)/2]",
                        "16:9" => "lavfi=[pad=w='max(iw,ih*16/9)':h='max(ih,iw*9/16)':x=(ow-iw)/2:y=(oh-ih)/2]",
                        "16:10" => "lavfi=[pad=w='max(iw,ih*16/10)':h='max(ih,iw*10/16)':x=(ow-iw)/2:y=(oh-ih)/2]",
                        "1.85:1" => "lavfi=[pad=w='max(iw,ih*1.85)':h='max(ih,iw/1.85)':x=(ow-iw)/2:y=(oh-ih)/2]",
                        "2.35:1" => "lavfi=[pad=w='max(iw,ih*2.35)':h='max(ih,iw/2.35)':x=(ow-iw)/2:y=(oh-ih)/2]",
                        _ => "",
                    };
                    active.command(&["set", "vf", vf]);
                    app.set_cur_extend(ext.into());
                    app.set_cur_crop("none".into());
                    return;
                }
                if let Some(delta_s) = other.strip_prefix("extend-px ") {
                    if app.get_projection() != 0 {
                        *tst_hud_act.borrow_mut() = Some(("Extend/Crop disabled in VR mode (keeps GPU speed)".to_string(), Instant::now()));
                        return;
                    }
                    let delta: i32 = delta_s.parse().unwrap_or(0);
                    let mut px = pad_px.borrow_mut();
                    *px = (*px + delta).clamp(-400, 400);
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    if *px != 0 && active.text("hwdec") == "auto" {
                        active.command(&["set", "hwdec", "auto-copy"]);
                    }
                    let vf = if *px > 0 {
                        let p2 = *px * 2;
                        format!("pad=iw+{p2}:ih+{p2}:{px}:{px}")
                    } else if *px < 0 {
                        let c = -*px;
                        let c2 = c * 2;
                        format!("lavfi=[crop='max(iw-{c2},16)':'max(ih-{c2},16)':{c}:{c}]")
                    } else {
                        String::new()
                    };
                    active.command(&["set", "vf", &vf]);
                    return;
                }
                if let Some(a) = other.strip_prefix("aspect ") {
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    if a == "-1" {
                        active.command(&["set", "video-aspect-override", "no"]);
                        active.command(&["set", "video-aspect-method", "container"]);
                    } else {
                        active.command(&["set", "video-aspect-override", a]);
                    }
                    app.set_cur_aspect(a.into());
                    return;
                }
                if let Some(c) = other.strip_prefix("crop ") {
                    if c != "none" && app.get_projection() != 0 {
                        *tst_hud_act.borrow_mut() = Some(("Extend/Crop disabled in VR mode (keeps GPU speed)".to_string(), Instant::now()));
                        return;
                    }
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    if c != "none" && active.text("hwdec") == "auto" {
                        active.command(&["set", "hwdec", "auto-copy"]);
                    }
                    let vf = match c {
                        "4:3" => "lavfi=[crop=w='min(iw,ih*4/3)':h='min(ih,iw*3/4)']",
                        "16:9" => "lavfi=[crop=w='min(iw,ih*16/9)':h='min(ih,iw*9/16)']",
                        "16:10" => "lavfi=[crop=w='min(iw,ih*16/10)':h='min(ih,iw*10/16)']",
                        "1.85:1" => "lavfi=[crop=w='min(iw,ih*1.85)':h='min(ih,iw/1.85)']",
                        "2.35:1" => "lavfi=[crop=w='min(iw,ih*2.35)':h='min(ih,iw/2.35)']",
                        "1:1" => "lavfi=[crop=w='min(iw,ih)':h='min(ih,ih)']",
                        _ => "",
                    };
                    active.command(&["set", "vf", vf]);
                    app.set_cur_crop(c.into());
                    app.set_cur_extend("none".into());
                    return;
                }
                let switch = other.strip_prefix("switch-panel ");
                let toggle = other.strip_prefix("panel ");
                if let Some(n_str) = switch.or(toggle) {
                    let n = n_str.parse().unwrap_or(0);
                    if n == 4 {
                        if let (Some(sw), Some(aw)) = (sw_weak.upgrade(), aw_weak.upgrade()) {
                            sync_settings(&app, &sw, &aw, &p.borrow(), &s.borrow(), &pr.borrow());
                            sw.set_settings_page(app.get_settings_page());
                            let _ = sw.show();
                        }
                        return;
                    }
                    let next = if switch.is_some() {
                        n
                    } else if app.get_panel() == n {
                        0
                    } else {
                        n
                    };
                    app.set_panel(next);
                    app.set_panel_filter("".into());
                    refresh(&app, &l.borrow(), &mut ps.borrow_mut());
                    if next == 5 {
                        show_devices(&app, &found_list.borrow(), "Searching... (click here to stop casting)");
                        if !cast::discovering() {
                            let sender = sender.clone();
                            std::thread::spawn(move || { let _ = sender.send(cast::discover()); });
                        }
                    }
                } else {
                    if let Some(val) = other.strip_prefix("set volume ") {
                        *vol_drag.borrow_mut() = Some(Instant::now());
                        if let Ok(v) = val.parse::<f32>() {
                            *vol_hud.borrow_mut() = Some((format!("Volume: {:.0}%", v.clamp(0.0, 100.0)), Instant::now()));
                        }
                    }
                    let vs_b = vs.borrow();
                    let gl_p = p.borrow();
                    let active = vs_b.player().unwrap_or(&gl_p);
                    active.command(&other.split(' ').collect::<Vec<_>>());
                    if other == "cycle mute" {
                        let muted = active.text("mute") == "yes";
                        let msg = if muted { "Muted".to_string() } else { format!("Volume: {:.0}%", active.number("volume")) };
                        *vol_hud.borrow_mut() = Some((msg, Instant::now()));
                    }
                    if other.contains("sub-delay") || other.contains("sub-pos") {
                        action_saver.request();
                        if other.contains("sub-delay") {
                            app.set_sub_delay_sec(active.number("sub-delay") as f32);
                        }
                    }
                }
            }
        }
    });

    let (p, vs) = (player.clone(), vsr_state.clone());
    app.on_pause(move || {
        let vs = vs.borrow();
        if let Some(vp) = vs.player() { vp.command(&["cycle", "pause"]); }
        else { p.borrow().command(&["cycle", "pause"]); }
    });
    let (p, vs, sk_hud, sp2, sl2) = (player.clone(), vsr_state.clone(), seek_osd.clone(), seek_pending.clone(), seek_last.clone());
    app.on_seek(move |t| {
        // Throttle scrub seeks to ≥50 ms apart; timer flushes the latest.
        let now = Instant::now();
        let due = sl2.borrow().is_none_or(|x| x.elapsed().as_millis() >= 50);
        if due {
            *sl2.borrow_mut() = Some(now);
            *sp2.borrow_mut() = None;
            let vs = vs.borrow();
            let gl_p = p.borrow();
            let active = vs.player().unwrap_or(&gl_p);
            active.command(&["seek", &t.to_string(), "absolute"]);
            let dur = active.number("duration");
            *sk_hud.borrow_mut() = Some((format!("{} / {}", clock(t as f64), clock(dur)), Instant::now()));
        } else {
            *sp2.borrow_mut() = Some((t as f64, now));
            let dur = p.borrow().number("duration");
            *sk_hud.borrow_mut() = Some((format!("{} / {}", clock(t as f64), clock(dur)), Instant::now()));
        }
    });
    let (p, vs, sk_hud) = (player.clone(), vsr_state.clone(), seek_osd.clone());
    app.on_step(move |t| {
        let vs = vs.borrow();
        let gl_p = p.borrow();
        let active = vs.player().unwrap_or(&gl_p);
        let target = (active.number("time-pos") + t as f64).clamp(0.0, active.number("duration"));
        active.command(&["seek", &t.to_string(), "relative"]);
        *sk_hud.borrow_mut() = Some((format!("{} / {}", clock(target), clock(active.number("duration"))), Instant::now()));
    });
    let (p, vs, vol_drag, vol_hud) = (player.clone(), vsr_state.clone(), last_vol_drag.clone(), vol_osd.clone());
    app.on_volume_delta(move |delta| {
        let vs = vs.borrow();
        let target = vs.player();
        let gl_p = p.borrow();
        let active = target.unwrap_or(&gl_p);
        let next = (active.number("volume") as f32 + delta).clamp(0.0, 200.0);
        *vol_drag.borrow_mut() = Some(Instant::now());
        active.command(&["set", "volume", &format!("{next:.0}")]);
        *vol_hud.borrow_mut() = Some((format!("Volume: {:.0}%", next), Instant::now()));
    });
    let (c, pr) = (camera.clone(), prefs.clone());
    app.on_drag(move |dx, dy| {
        let mut c = c.borrow_mut();
        let prefs = pr.borrow();
        let speed = (c.fov / 900.0) * prefs.mouse_sens();
        c.yaw -= dx * speed;
        let y_sign = if prefs.invert_y { -1.0 } else { 1.0 };
        c.pitch = (c.pitch + dy * speed * y_sign).clamp(-1.5, 1.5);
    });
    let (c, weak) = (camera.clone(), app.as_weak());
    app.on_zoom(move |d| {
        let mut c = c.borrow_mut();
        c.fov = (c.fov - d * 0.002).clamp(0.5, 2.3);
        if let Some(app) = weak.upgrade() {
            app.set_cam_fov_text(format!("{}°", c.fov.to_degrees().round() as i32).into());
        }
    });
    let (c, pr, weak) = (camera.clone(), prefs.clone(), app.as_weak());
    app.on_recenter(move || {
        let prefs = pr.borrow();
        let mut cam = c.borrow_mut();
        cam.yaw = 0.0;
        cam.pitch = 0.0;
        cam.roll = prefs.vr_roll_deg.to_radians();
        cam.fov = prefs.fov_rad();
        cam.fisheye_fov = prefs.fisheye_fov_rad();
        cam.ipd = prefs.vr_ipd;
        cam.swap_eyes = prefs.swap_eyes;
        if let Some(app) = weak.upgrade() {
            app.set_cam_fov_text(format!("{}°", cam.fov.to_degrees().round() as i32).into());
        }
    });

    let (p, weak) = (player.clone(), app.as_weak());
    app.on_disc_mouse(move |x, y, click| {
        let Some(app) = weak.upgrade() else { return };
        let (vw, vh) = (app.get_view_w(), app.get_view_h());
        let player = p.borrow();
        let (dw, dh) = (player.number("dwidth"), player.number("dheight"));
        if vw < 1.0 || vh < 1.0 || dw < 1.0 || dh < 1.0 { return; }
        let px = (x / vw) as f64;
        let py = (y / vh) as f64;
        let screen_aspect = (vw / vh) as f64;
        let video_aspect = dw / dh;
        let (mut qx, mut qy) = (px - 0.5, py - 0.5);
        if screen_aspect > video_aspect { qx *= screen_aspect / video_aspect; }
        else { qy *= video_aspect / screen_aspect; }
        let (sx, sy) = (qx + 0.5, qy + 0.5);
        if (0.0..=1.0).contains(&sx) && (0.0..=1.0).contains(&sy) {
            let cmd = if click { "mouse-click" } else { "mouse-move" };
            player.command(&["discnav", cmd, &format!("{sx:.5}"), &format!("{sy:.5}")]);
        }
    });

    let render_dirty = Rc::new(std::cell::Cell::new(true));
    video::attach(&app, player.clone(), camera.clone(), render_dirty.clone())?;

    let act = last_activity.clone();
    app.on_user_activity(move || {
        *act.borrow_mut() = Instant::now();
    });

    let weak = app.as_weak();
    app.on_pip_resize(move |_dx, _dy| {
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
            use slint::platform::{PointerEventButton, WindowEvent};
            use slint::winit_030::{winit::window::ResizeDirection, WinitWindowAccessor};
            if let Some(app) = weak.upgrade() {
                // Release Slint's internal TouchArea grab before handing the
                // pointer grab to the compositor (Wayland/KWin never sends
                // PointerUp back to Slint after drag_resize_window).
                let _ = app.window().dispatch_event_with_result(WindowEvent::PointerReleased {
                    position: slint::LogicalPosition::new(0.0, 0.0),
                    button: PointerEventButton::Left,
                });
                app.window().with_winit_window(|w| {
                    let _ = w.drag_resize_window(ResizeDirection::SouthEast);
                });
            }
        });
    });

    let weak = app.as_weak();
    app.on_pip_drag_start(move || {
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
            use slint::platform::{PointerEventButton, WindowEvent};
            use slint::winit_030::WinitWindowAccessor;
            if let Some(app) = weak.upgrade() {
                let _ = app.window().dispatch_event_with_result(WindowEvent::PointerReleased {
                    position: slint::LogicalPosition::new(0.0, 0.0),
                    button: PointerEventButton::Left,
                });
                app.window().with_winit_window(|w| {
                    let _ = w.drag_window();
                });
            }
        });
    });

    let (drop_tx, drop_rx) = std::sync::mpsc::channel::<String>();
    {
        use slint::winit_030::{winit::event::WindowEvent as WinitEvent, EventResult, WinitWindowAccessor};
        let tx = drop_tx.clone();
        app.window().on_winit_window_event(move |_w, event| {
            if let WinitEvent::DroppedFile(path) = event {
                let s = path.to_string_lossy().into_owned();
                if !s.is_empty() {
                    let _ = tx.send(s);
                }
                return EventResult::PreventDefault;
            }
            EventResult::Propagate
        });
    }

    let (pv, p, weak, ptl) = (preview.clone(), player.clone(), app.as_weak(), preview_text_last.clone());
    app.on_hover(move |x| {
        let player = p.borrow();
        let path = player.text("path");
        let dur = player.number("duration");
        if path.is_empty() || dur <= 0.0 || !std::path::Path::new(&path).is_file() {
            return;
        }
        let target = x as f64 * dur;
        let txt = clock(target);
        if *ptl.borrow() != txt {
            *ptl.borrow_mut() = txt.clone();
            if let Some(app) = weak.upgrade() {
                app.set_preview_time_text(txt.into());
            }
        }
        pv.borrow_mut().request(&path, target);
    });

    let mut ticks = 0u32;
    let mut pending = first_arg;
    let mut ended = false;
    let mut consecutive_errors = 0usize;
    let mut last_vr_saved = (0i32, 0i32, 0i32);
    let mut last_vr_saved_path = String::new();
    let mut hook_state = vr_shader::HookState::default();
    let mut last_tracks_sig = String::new();
    let mut last_mpv_pl_count = 0usize;
    let mut last_speed_str = String::new();
    let mut last_sub_vis = true;
    let mut last_deint = false;
    let mut last_full = false;
    let mut last_vr_pill = String::new();
    let mut last_vsr_on = false;
    // Change-guards for Slint setters (Step 3a): NaN/None/Sentinel = unset.
    let mut last_duration = f32::NAN;
    let mut last_position = f32::NAN;
    let mut last_time_text = String::new();
    let mut last_time_key: Option<(u64, u64)> = None;
    let mut last_stats_text = String::new();
    let mut last_media = String::new();
    let mut last_paused: Option<bool> = None;
    let mut last_muted: Option<bool> = None;
    let mut last_disc_menu: Option<bool> = None;
    let mut last_cam_yaw_norm = f32::NAN;
    let mut last_cam_pitch_norm = f32::NAN;
    let mut last_cam_fov_deg = i32::MIN;
    let mut last_recording: Option<bool> = None;
    let mut last_rec_secs = u64::MAX;
    let mut last_casting: Option<bool> = None;
    let mut last_second_audio: Option<bool> = None;
    let mut last_toast_text = String::new();
    let mut last_vol_osd_text = String::new();
    let mut last_seek_osd_text = String::new();
    let mut last_chapter_key: (String, u64, usize) = (String::new(), 0, 0);
    let mut last_chapter_ticks: Vec<f32> = Vec::new();
    let mut last_bookmark_ticks: Vec<f32> = Vec::new();
    // Step 3b dirty snapshot (taken at tick end, after all mutations
    // incl. gamepad integration). Tuple of comparable values.
    let mut last_snapshot: Option<String> = None;
    let render_dirty_t = render_dirty.clone();
    let mut gp_state = gamepad::GamepadState::default();
    let mut controls_last_try: Option<Instant> = None;
    let mut gp_seen: Option<Instant> = None;
    let mut last_preview_file: Option<PathBuf> = None;
    let mut gp_last_tick = Instant::now();
    let mut vsr_candidate: Option<(bool, String, i32, String)> = None;
    let mut vsr_since = Instant::now();
    let mut vsr_stable = false;
    let mut vsr_fail_toast_key = String::new();
    let mut vsr_started_at: Option<(Instant, String)> = None;
    let timer = slint::Timer::default();
    let (weak, p, l, ps, o, cam, s, pr, vs, rec_clock, casting_flag, vol_hud, sk_hud, tst_hud, act, gp_h, pexp, adev, rdirty, saver, fp, sp, sl, libscan_flag_t, cast_busy_t) = (
        app.as_weak(), player.clone(), lib.clone(), panel_state.clone(), open.clone(),
        camera.clone(), second.clone(), prefs.clone(), vsr_state.clone(),
        rec_started.clone(), is_casting.clone(), vol_osd.clone(), seek_osd.clone(),
        toast_osd.clone(), last_activity.clone(), gamepad_handle.clone(), probe_expect.clone(), active_dev.clone(), render_dirty_t, settings_saver.clone(), filter_pending.clone(), seek_pending.clone(), seek_last.clone(), libscan_running.clone(), cast_busy.clone(),
    );
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(16), move || {
        let Some(app) = weak.upgrade() else { return };
        if let Ok(incoming) = ipc_rx.try_recv() {
            *tst_hud.borrow_mut() = Some((format!("Opened: {}", short(&incoming)), Instant::now()));
            o(incoming, None);
        }
        // Gamepad (only if the user selected a device in Tools -> Gamepad).
        // State expires if no event arrives for 150 ms, so a stale or
        // deflected stick can never drive the camera on its own.
        let gp_now = Instant::now();
        let gp_dt = gp_now.duration_since(gp_last_tick).as_secs_f32().clamp(0.0, 0.05);
        gp_last_tick = gp_now;
        {
            let mut gh = gp_h.borrow_mut();
            match gh.as_mut() {
                Some(h) => {
                    let mut any = false;
                    while let Ok(gs) = h.rx.try_recv() {
                        gp_state = gs;
                        any = true;
                    }
                    if any {
                        gp_seen = Some(gp_now);
                    }
                }
                None => {
                    gp_state = gamepad::GamepadState::default();
                    gp_seen = None;
                }
            }
        }
        if gp_seen.is_none_or(|t| t.elapsed().as_millis() > 150) {
            gp_state = gamepad::GamepadState::default();
        }
        if app.get_projection() != 0 && (gp_state.yaw != 0.0 || gp_state.pitch != 0.0 || gp_state.zoom != 0.0) {
            let mut c = cam.borrow_mut();
            let sens = pr.borrow().mouse_sens();
            // Rates match the old per-16ms-tick feel (2.19 / 1.56 / 1.25 per second).
            c.yaw -= gp_state.yaw * 2.19 * gp_dt * sens;
            c.yaw = (c.yaw + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI) - std::f32::consts::PI;
            c.pitch = (c.pitch - gp_state.pitch * 1.56 * gp_dt * sens).clamp(-1.5, 1.5);
            c.fov = (c.fov - gp_state.zoom * 1.25 * gp_dt).clamp(0.5, 2.3);
        }
        if !controls.ready() {
            // Back off: souvlaki init can fail persistently (no D-Bus);
            // retrying at 62 Hz would hammer the session bus forever.
            let due = controls_last_try.is_none_or(|t| t.elapsed().as_millis() >= 1000);
            if due {
                // Linux needs no HWND (native_hwnd is always None there);
                // requiring one made the retry dead off-Windows.
                controls_last_try = Some(Instant::now());
                let h = native_hwnd(&app);
                controls.attach_hwnd(h);
                if let Some(h) = h {
                    vs.borrow_mut().set_parent_hwnd(h);
                }
            }
        }
        if p.borrow().ready() {
            if let Some(path) = pending.take() { o(path, None); }
        }
        // Seamless OpenGL <-> embedded gpu-next / Vulkan / D3D11 / RTX VSR handoff (Windows).
        // D3D11 backends (3, 4) use Microsoft's legacy FXC HLSL compiler which crashes (X8000)
        // on branched VR shaders, so route VR/3D modes to the native OpenGL VR shader instead.
        let r_idx = pr.borrow().renderer_idx;
        let is_vr = app.get_projection() != 0 || app.get_layout() != 0 || app.get_output() != 0;
        let should_vsr = cfg!(target_os = "windows")
            && r_idx > 0
            && !(is_vr && r_idx >= 3)
            && !app.get_disc_menu()
            && !app.get_media().is_empty()
            && app.get_panel() != 4;
        // Debounce embedded-renderer transitions: gate flips (panel/disc
        // flicker) must not churn a second mpv instance on the UI thread.
        let vsr_path = if cfg!(target_os = "windows") && r_idx > 0 { p.borrow().text("path") } else { String::new() };
        let vsr_key = (should_vsr, vsr_path.clone(), r_idx, pr.borrow().vsr_scale().to_string());
        if vsr_candidate.as_ref() != Some(&vsr_key) {
            vsr_candidate = Some(vsr_key);
            vsr_since = Instant::now();
        }
        let vsr_ready = vsr_since.elapsed() >= std::time::Duration::from_millis(250);
        if vsr_ready {
            vsr_stable = should_vsr;
        }
        if vsr_stable {
            let scale = app.window().scale_factor();
            let rect = (
                (app.get_view_x() * scale) as i32,
                (app.get_view_y() * scale) as i32,
                (app.get_view_w() * scale) as i32,
                (app.get_view_h() * scale) as i32,
            );
            let mut v = vs.borrow_mut();
            let gl_p = p.borrow();
            let path = &vsr_path;
            let scale_str = pr.borrow().vsr_scale();
            if !v.active() || v.current_path() != Some(path.as_str()) || v.renderer_idx() != r_idx || v.scale() != scale_str {
                if !path.is_empty() {
                    let pos = gl_p.number("time-pos");
                    let paused = gl_p.flag("pause");
                    let snap = snapshot_player(&gl_p);
                    if v.start(path, pos, paused, r_idx, scale_str, rect) {
                        if let Some(vp) = v.player() {
                            apply_snapshot(vp, &snap);
                        }
                        hook_state.reset();
                        gl_p.command(&["set", "pause", "yes"]);
                        vsr_fail_toast_key.clear();
                        vsr_started_at = Some((Instant::now(), path.clone()));
                    } else {
                        // Break the retry/render loop by reverting to OpenGL (VR Shader).
                        {
                            let mut pb = pr.borrow_mut();
                            pb.renderer_idx = 0;
                            pb.rtx_vsr = false;
                        }
                        let key = format!("{path}|{r_idx}");
                        if key != vsr_fail_toast_key {
                            vsr_fail_toast_key = key;
                            *tst_hud.borrow_mut() = Some(("Embedded renderer failed — reverted to OpenGL (VR Shader)".to_string(), Instant::now()));
                        }
                    }
                }
            } else {
                v.set_rect(rect);
                v.set_visible(!app.get_overlay_open());
            }
            // VO timeout: a "successful" start whose video output never
            // configured is a black screen — fall back to GL.
            let mut vo_fallback: Option<Vec<(&'static str, String)>> = None;
            if let Some(vp) = v.player() {
                let timed_out = vsr_started_at.as_ref().is_some_and(|(t, pth)| {
                    pth == path && t.elapsed() >= std::time::Duration::from_secs(3) && !vp.flag("vo-configured")
                });
                if timed_out {
                    vo_fallback = Some(snapshot_player(vp));
                } else {
                    let c = cam.borrow();
                    let sa = (rect.2.max(1) as f32) / (rect.3.max(1) as f32);
                    hook_state.sync(
                        vp,
                        app.get_projection(),
                        app.get_layout(),
                        app.get_output(),
                        c.swap_eyes,
                        c.yaw,
                        c.pitch,
                        c.roll,
                        c.fov,
                        c.fisheye_fov,
                        c.ipd,
                        sa,
                    );
                }
            }
            if let Some(snap) = vo_fallback {
                v.note_failure();
                hook_state.reset();
                vsr_started_at = None;
                if let Some((pos, child_paused)) = v.stop() {
                    if pos > 0.0 {
                        gl_p.command(&["seek", &pos.to_string(), "absolute+exact"]);
                    }
                    apply_snapshot(&gl_p, &snap);
                    gl_p.command(&["set", "pause", if child_paused { "yes" } else { "no" }]);
                }
                {
                    let mut pb = pr.borrow_mut();
                    pb.renderer_idx = 0;
                    pb.rtx_vsr = false;
                }
                let key = format!("{path}|{r_idx}");
                if key != vsr_fail_toast_key {
                    vsr_fail_toast_key = key;
                    *tst_hud.borrow_mut() = Some(("Embedded renderer produced no video — reverted to OpenGL (VR Shader)".to_string(), Instant::now()));
                }
            }
        } else {
            let mut v = vs.borrow_mut();
            if v.active() {
                let snap = v.player().map(snapshot_player);
                hook_state.reset();
                vsr_started_at = None;
                if let Some((pos, child_paused)) = v.stop() {
                    let gl_p = p.borrow();
                    if pos > 0.0 {
                        gl_p.command(&["seek", &pos.to_string(), "absolute+exact"]);
                    }
                    if let Some(snap) = snap {
                        apply_snapshot(&gl_p, &snap);
                    }
                    gl_p.command(&["set", "pause", if child_paused { "yes" } else { "no" }]);
                }
            }
        }
        let (eof, load_err, duration, cur_path, cur_title, cur_paused, cur_pos, cur_speed) = {
            let gl_p = p.borrow();
            let mut errored = gl_p.poll();
            let v = vs.borrow();
            let active = v.player().unwrap_or(&gl_p);
            if v.active() { errored |= active.poll(); }
            let dur = active.number("duration");
            let pos = active.number("time-pos");
            let paused_now = active.flag("pause");
            let path_now = active.text("path");
            let buffering = active.flag("paused-for-cache")
                || active.flag("seeking")
                || (active.flag("core-idle") && !paused_now && !path_now.is_empty() && dur <= 0.0);
            if buffering != app.get_loading() {
                app.set_loading(buffering);
            }
            let dur_f = dur.max(1.0) as f32;
            if dur_f != last_duration {
                last_duration = dur_f;
                app.set_duration(dur_f);
            }
            let pos_f = pos as f32;
            if pos_f != last_position {
                last_position = pos_f;
                app.set_position(pos_f);
            }
            let time_key = (pos.max(0.0) as u64, dur.max(0.0) as u64);
            if last_time_key != Some(time_key) {
                last_time_key = Some(time_key);
                let time_text = format!("{} / {}", clock(pos), clock(dur));
                if time_text != last_time_text {
                    last_time_text = time_text.clone();
                    app.set_time_text(time_text.into());
                }
            }
            if ticks % 15 == 0 {
                let buf = active.number("demuxer-cache-duration").max(0.0) as f32;
                if (buf - app.get_buffered()).abs() > 0.25 {
                    app.set_buffered(buf);
                }
            }
            let title_now = active.text("media-title");
            if title_now != last_media {
                last_media = title_now.clone();
                app.set_media(title_now.clone().into());
            }
            let full = app.window().is_fullscreen();
            if full != last_full {
                app.set_full(full);
                last_full = full;
            }
            if last_paused != Some(paused_now) {
                last_paused = Some(paused_now);
                app.set_paused(paused_now);
            }
            let muted_now = active.flag("mute");
            if last_muted != Some(muted_now) {
                last_muted = Some(muted_now);
                app.set_muted(muted_now);
            }
            let drag_recent = last_vol_drag.borrow().is_some_and(|t| t.elapsed().as_millis() < 300);
            if !drag_recent {
                let vol = active.number("volume") as f32;
                if (vol - app.get_volume()).abs() > 0.5 {
                    app.set_volume(vol);
                }
            }
            let disc_now = gl_p.flag("disc-menu-active");
            if last_disc_menu != Some(disc_now) {
                last_disc_menu = Some(disc_now);
                app.set_disc_menu(disc_now);
            }
            let vr_pill = vr_pill_label(app.get_projection(), app.get_layout());
            if vr_pill != last_vr_pill {
                app.set_vr_pill_text(vr_pill.as_str().into());
                last_vr_pill = vr_pill;
            }
            let vsr_on = v.active();
            if vsr_on != last_vsr_on {
                app.set_rtx_vsr_on(vsr_on);
                let badge = match r_idx {
                    1 => "gpu-next",
                    2 => "Vulkan",
                    3 => "D3D11",
                    _ => "RTX VSR",
                };
                app.set_renderer_badge(badge.into());
                last_vsr_on = vsr_on;
            }
            let spd = active.number("speed");
            let spd_str = if (spd - 0.5).abs() < 0.02 { "0.5" }
                else if (spd - 1.0).abs() < 0.02 { "1" }
                else if (spd - 1.5).abs() < 0.02 { "1.5" }
                else if (spd - 2.0).abs() < 0.02 { "2" }
                else if (spd - 2.5).abs() < 0.02 { "2.5" }
                else if (spd - 4.0).abs() < 0.02 { "4" }
                else { "" };
            if spd_str != last_speed_str {
                app.set_cur_speed(spd_str.into());
                last_speed_str = spd_str.to_string();
            }
            let sub_vis = active.flag("sub-visibility");
            if sub_vis != last_sub_vis {
                app.set_cur_sub_vis(sub_vis);
                last_sub_vis = sub_vis;
            }
            let deint = active.flag("deinterlace");
            if deint != last_deint {
                app.set_cur_deint(deint);
                last_deint = deint;
            }
            (active.flag("eof-reached"), errored, dur, path_now, title_now, paused_now, pos, spd)
        };

        // Compass / FOV radar HUD update (guarded; snapshot also feeds
        // Step 3b dirty detection below via last_* comparisons).
        {
            let c = cam.borrow();
            let yaw_norm = ((c.yaw / std::f32::consts::PI) * 0.5 + 0.5).rem_euclid(1.0);
            let pitch_norm = (0.5 - (c.pitch / 1.5) * 0.5).clamp(0.0, 1.0);
            if (yaw_norm - last_cam_yaw_norm).abs() > 0.001 || last_cam_yaw_norm.is_nan() {
                last_cam_yaw_norm = yaw_norm;
                app.set_cam_yaw_norm(yaw_norm);
            }
            if (pitch_norm - last_cam_pitch_norm).abs() > 0.001 || last_cam_pitch_norm.is_nan() {
                last_cam_pitch_norm = pitch_norm;
                app.set_cam_pitch_norm(pitch_norm);
            }
            let fov_deg = c.fov.to_degrees().round() as i32;
            if fov_deg != last_cam_fov_deg {
                last_cam_fov_deg = fov_deg;
                app.set_cam_fov_text(format!("{fov_deg}°").into());
            }
        }

        if let Some(err) = crate::record::take_error() {
            *tst_hud.borrow_mut() = Some((err, Instant::now()));
        }

        // Active status badges
        match *rec_clock.borrow() {
            Some(started) if crate::record::is_recording() => {
                if last_recording != Some(true) {
                    last_recording = Some(true);
                    app.set_recording(true);
                }
                let secs = started.elapsed().as_secs();
                if secs != last_rec_secs {
                    last_rec_secs = secs;
                    app.set_rec_time_text(format!("{:02}:{:02}", secs / 60, secs % 60).into());
                }
            }
            _ => {
                if last_recording != Some(false) {
                    last_recording = Some(false);
                    app.set_recording(false);
                }
            }
        }
        let casting_now = *casting_flag.borrow();
        if last_casting != Some(casting_now) {
            last_casting = Some(casting_now);
            app.set_casting(casting_now);
        }
        let second_audio_now = s.borrow().device.is_some();
        if last_second_audio != Some(second_audio_now) {
            last_second_audio = Some(second_audio_now);
            app.set_second_audio_on(second_audio_now);
        }
        inhibitor.set_active(!app.get_paused() && !app.get_media().is_empty());

        // Auto-save per-video VR settings when changed manually
        let vr_now = (app.get_projection(), app.get_layout(), app.get_output());
        if vr_now.0 != 0 && (app.get_cur_extend() != "none" || app.get_cur_crop() != "none") {
            let vs_b = vs.borrow();
            let gl_p = p.borrow();
            let active = vs_b.player().unwrap_or(&gl_p);
            active.command(&["set", "vf", ""]);
            app.set_cur_extend("none".into());
            app.set_cur_crop("none".into());
            *tst_hud.borrow_mut() = Some(("Cleared Extend/Crop filter for VR playback".to_string(), Instant::now()));
        }
        if !cur_path.is_empty() {
            if cur_path != last_vr_saved_path {
                // File just changed: sync baseline without writing to vr_prefs,
                // so the previous file's VR mode never poisons the new file.
                last_vr_saved_path = cur_path.clone();
                last_vr_saved = vr_now;
            } else if vr_now != last_vr_saved {
                last_vr_saved = vr_now;
                l.borrow_mut().set_vr_pref(&cur_path, vr_now.0, vr_now.1, vr_now.2);
            }
        }

        // Auto-expiring toast pill (2.2s)
        {
            let mut th = tst_hud.borrow_mut();
            let desired: &str = match &*th {
                Some((msg, at)) if at.elapsed().as_millis() < 2200 => msg.as_str(),
                Some(_) => {
                    *th = None;
                    ""
                }
                None => "",
            };
            if desired != last_toast_text {
                last_toast_text = desired.to_string();
                app.set_toast_text(desired.into());
            }
        }

        // Auto-hide top & bottom bars after 2.5s idle during active playback
        // (always visible when stopped/welcome, paused, hovering a bar, or an overlay is open).
        let hud_vis = app.get_media().is_empty()
            || app.get_overlay_open()
            || app.get_paused()
            || app.get_bar_hover()
            || act.borrow().elapsed().as_millis() < 2500;
        if hud_vis != app.get_hud_visible() {
            app.set_hud_visible(hud_vis);
        }

        // Media Info / Stats overlay update (~0.5s while visible)
        if ticks % 30 == 0 && app.get_show_stats() {
            let gl_p = p.borrow();
            let v = vs.borrow();
            let active = v.player().unwrap_or(&gl_p);
            let txt = format!(
                "Video: {}  {}×{}  {:.2} fps\nHwdec: {}  Dropped: {}\nBitrate: {:.0} kbps  Primaries: {}\nAudio: {}  {} ch  {} Hz",
                active.text("video-codec"),
                active.number("width") as i32,
                active.number("height") as i32,
                active.number("estimated-vf-fps"),
                active.text("hwdec-current"),
                active.number("frame-drop-count") as i32,
                active.number("video-bitrate") / 1000.0,
                active.text("video-params/primaries"),
                active.text("audio-codec-name"),
                active.number("audio-params/channel-count") as i32,
                active.number("audio-params/samplerate") as i32,
            );
            if txt != last_stats_text {
                last_stats_text = txt.clone();
                app.set_stats_text(txt.into());
            }
        }

        // Auto-expiring volume and seek OSD pills (1.5s)
        {
            let mut vh = vol_hud.borrow_mut();
            let desired: &str = match &*vh {
                Some((msg, at)) if at.elapsed().as_millis() < 1500 => msg.as_str(),
                Some(_) => {
                    *vh = None;
                    ""
                }
                None => "",
            };
            if desired != last_vol_osd_text {
                last_vol_osd_text = desired.to_string();
                app.set_vol_osd_text(desired.into());
            }
        }
        {
            let mut sh = sk_hud.borrow_mut();
            let desired: &str = match &*sh {
                Some((msg, at)) if at.elapsed().as_millis() < 1500 => msg.as_str(),
                Some(_) => {
                    *sh = None;
                    ""
                }
                None => "",
            };
            if desired != last_seek_osd_text {
                last_seek_osd_text = desired.to_string();
                app.set_seek_osd_text(desired.into());
            }
        }

        // Refresh chapter ticks, bookmark ticks, and audio/sub track lists (~0.5s)
        if ticks % 30 == 0 {
            if duration > 0.0 {
                // Gate the chapter-list fetch+parse on (path, duration, marks)
                // changing; bookmarks are computed locally either way.
                let marks_len = l.borrow().marks.iter().filter(|m| m.path == cur_path).count();
                let key = (cur_path.clone(), duration.to_bits(), marks_len);
                if key != last_chapter_key {
                    last_chapter_key = key;
                    let ct = chapter_ticks(&p.borrow(), duration);
                    if ct != last_chapter_ticks {
                        last_chapter_ticks = ct.clone();
                        app.set_chapter_ticks(slint::ModelRc::new(slint::VecModel::from(ct)));
                    }
                    let bt: Vec<f32> = l.borrow().marks.iter()
                        .filter(|m| m.path == cur_path)
                        .map(|m| (m.time / duration) as f32)
                        .filter(|&t| t >= 0.0 && t <= 1.0)
                        .collect();
                    if bt != last_bookmark_ticks {
                        last_bookmark_ticks = bt.clone();
                        app.set_bookmark_ticks(slint::ModelRc::new(slint::VecModel::from(bt)));
                    }
                }
            }
            let gl_p = p.borrow();
            let v = vs.borrow();
            let active = v.player().unwrap_or(&gl_p);
            let pl_count = active.number("playlist-count") as usize;
            if pl_count > 1 && pl_count != last_mpv_pl_count {
                last_mpv_pl_count = pl_count;
                let entries = extras::mpv_playlist(active);
                if entries.len() > 1 {
                    let mut lib = l.borrow_mut();
                    lib.replace_from_stream(entries);
                    if app.get_panel() == 0 {
                        app.set_panel(1);
                    }
                    refresh(&app, &lib, &mut ps.borrow_mut());
                }
            }
            let raw_tracks = active.text("track-list");
            let a_tracks = extras::tracks_from_raw(&raw_tracks, "audio");
            let s_tracks = extras::tracks_from_raw(&raw_tracks, "sub");
            let sig = format!("{a_tracks:?}|{s_tracks:?}");
            if sig != last_tracks_sig {
                last_tracks_sig = sig;
                app.set_audio_track_labels(slint::ModelRc::new(slint::VecModel::from(a_tracks.iter().map(|(_, l, _)| l.as_str().into()).collect::<Vec<slint::SharedString>>())));
                app.set_audio_track_ids(slint::ModelRc::new(slint::VecModel::from(a_tracks.iter().map(|(id, _, _)| *id).collect::<Vec<i32>>())));
                app.set_audio_track_sel(slint::ModelRc::new(slint::VecModel::from(a_tracks.iter().map(|(_, _, sel)| *sel).collect::<Vec<bool>>())));
                app.set_sub_track_labels(slint::ModelRc::new(slint::VecModel::from(s_tracks.iter().map(|(_, l, _)| l.as_str().into()).collect::<Vec<slint::SharedString>>())));
                app.set_sub_track_ids(slint::ModelRc::new(slint::VecModel::from(s_tracks.iter().map(|(id, _, _)| *id).collect::<Vec<i32>>())));
                app.set_sub_track_sel(slint::ModelRc::new(slint::VecModel::from(s_tracks.iter().map(|(_, _, sel)| *sel).collect::<Vec<bool>>())));
            }
        }

        if duration > 0.0 {
            consecutive_errors = 0;
        }
        if load_err {
            let max_tries = l.borrow().playlist.len().min(20);
            if max_tries > 1 && consecutive_errors < max_tries {
                consecutive_errors += 1;
                let next = l.borrow().neighbour(1);
                if let Some(next) = next {
                    *tst_hud.borrow_mut() = Some(("Failed to load — skipping to next...".to_string(), Instant::now()));
                    o(next, Some(0.0));
                }
            }
        } else if eof && !ended {
            if pr.borrow().keep_history && duration > 0.0 && !cur_path.is_empty() {
                l.borrow_mut().remember_with_duration(duration, duration);
            }
            let next = l.borrow().neighbour(1).or_else(|| {
                if app.get_repeat_mode() == 2 {
                    l.borrow().playlist.first().cloned()
                } else {
                    None
                }
            });
            if let Some(path) = next { o(path, Some(0.0)); }
        }
        if ticks % 300 == 0 && pr.borrow().keep_history && !cur_paused && cur_pos > 1.0 && duration > 0.0 && !cur_path.is_empty() {
            l.borrow_mut().remember_with_duration(cur_pos, duration);
        }
        ended = eof;
        // Debounced filter rebuild (120 ms after last keystroke).
        let fp_due = (*fp.borrow()).is_some_and(|t| t.elapsed() >= std::time::Duration::from_millis(120));
        if fp_due {
            *fp.borrow_mut() = None;
            refresh(&app, &l.borrow(), &mut ps.borrow_mut());
        }
        // Throttled scrub-seek flush (latest target, ≥50 ms between sends).
        let sp_val = *sp.borrow();
        if let Some((target, _)) = sp_val {
            let due = sl.borrow().is_none_or(|t| t.elapsed().as_millis() >= 50);
            if due {
                *sp.borrow_mut() = None;
                *sl.borrow_mut() = Some(Instant::now());
                let v = vs.borrow();
                let gl_p = p.borrow();
                let active = v.player().unwrap_or(&gl_p);
                active.command(&["seek", &target.to_string(), "absolute"]);
            }
        }
        while let Ok(path) = drop_rx.try_recv() {
            o(path, None);
        }
        // Background library scan results.
        while let Ok((kind, entries)) = libscan_rx.try_recv() {
            libscan_flag_t.store(false, std::sync::atomic::Ordering::Relaxed);
            match kind {
                0 => l.borrow_mut().playlist_add_entries(entries),
                _ => l.borrow_mut().apply_rescan(entries),
            }
            refresh(&app, &l.borrow(), &mut ps.borrow_mut());
        }
        // Async ffprobe result: apply only if this load is still current
        // and the user hasn't touched projection/layout since.
        while let Ok((gen, path, probed_proj, probed_layout)) = probe_rx.try_recv() {
            let expect = pexp.borrow().clone();
            if let Some((egen, epath, eproj, elayout, filename_zero, default_zero)) = expect {
                if egen == gen {
                    *pexp.borrow_mut() = None;
                    if epath == path && app.get_projection() == eproj && app.get_layout() == elayout {
                        if filename_zero && default_zero && probed_proj != 0 {
                            app.set_projection(probed_proj);
                        }
                        if probed_layout != 0 {
                            app.set_layout(probed_layout);
                        }
                    }
                }
            }
        }
        while let Ok((kind, res)) = cast_rx.try_recv() {
            cast_busy_t.store(false, std::sync::atomic::Ordering::Relaxed);
            match res {
                Ok(()) => {
                    if kind == 1 {
                        *casting_flag.borrow_mut() = true;
                    }
                }
                Err(e) => {
                    eprintln!("cast: {e}");
                    if kind == 1 {
                        *adev.borrow_mut() = None;
                        *casting_flag.borrow_mut() = false;
                    }
                    if app.get_panel() == 5 {
                        show_devices(&app, &devices.borrow(), "Casting failed, see terminal");
                    }
                }
            }
        }
        if let Ok(list) = scan.try_recv() {
            if app.get_panel() == 5 {
                let status = if list.is_empty() {
                    "No DLNA devices found (click to retry)".to_string()
                } else {
                    format!("Found {} device(s) — click to stop", list.len())
                };
                show_devices(&app, &list, &status);
            }
            *devices.borrow_mut() = list;
        }
        while let Ok(action) = controls.events.try_recv() { app.invoke_action(action.into()); }
        if ticks % 30 == 0 {
            controls.update(&cur_title, cur_paused);
        }
        ticks = ticks.wrapping_add(1);
        if ticks % 4 == 0 { s.borrow().sync(&p.borrow(), &cur_path, cur_paused, cur_pos, cur_speed); }
        if let Some(file) = preview.borrow_mut().take() {
            if last_preview_file.as_ref() != Some(&file) {
                last_preview_file = Some(file.clone());
                if let Ok(image) = slint::Image::load_from_path(&file) { app.set_preview(image); }
            }
        }
        // Coalesce settings TSV writes; at most once per 500 ms.
        saver.flush_if_due(&p.borrow(), &s.borrow(), &pr.borrow(), false);

        // Conditional redraw/render: only when playing or when the
        // end-of-tick snapshot changed (camera incl. gamepad input,
        // projection/layout/output, view geometry, position, overlays).
        let playing = !cur_paused && !cur_path.is_empty();
        if playing {
            // Snapshot would be same cost every tick for no benefit here.
            rdirty.set(true);
            app.window().request_redraw();
        } else {
            let snap_key = {
                let c = cam.borrow();
                format!(
                    "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}|{}|{}|{}|{:?}",
                    c.yaw.to_bits(), c.pitch.to_bits(), c.roll.to_bits(), c.fov.to_bits(),
                    c.fisheye_fov.to_bits(), c.ipd.to_bits(), c.swap_eyes,
                    app.get_projection(), app.get_layout(), app.get_output(),
                    app.get_view_w().to_bits(), app.get_view_h().to_bits(),
                    app.get_view_x().to_bits(), app.get_view_y().to_bits(),
                    cur_pos.to_bits(), cur_paused,
                    last_toast_text, last_vol_osd_text, last_seek_osd_text,
                    last_disc_menu.unwrap_or(false), app.get_panel(),
                    app.get_preview_visible(), app.get_preview_x(),
                )
            };
            if last_snapshot.as_ref() != Some(&snap_key) {
                rdirty.set(true);
                app.window().request_redraw();
            }
            last_snapshot = Some(snap_key);
        }
    });
    app.run()?;
    // Force a last settings flush before exit (timer stop may otherwise
    // leave a dirty value in memory for <500 ms).
    settings_saver.flush_if_due(&player.borrow(), &second.borrow(), &prefs.borrow(), true);
    vsr_state.borrow_mut().stop();
    record::stop();
    if prefs.borrow().clear_history_on_exit {
        lib.borrow_mut().history_clear();
    } else {
        let p = player.borrow();
        if prefs.borrow().keep_history {
            lib.borrow_mut().remember_with_duration(p.number("time-pos"), p.number("duration"));
        }
    }
    // Auto-clear active playlist queue on every exit; use Import/Export .m3u8 for saved playlists.
    lib.borrow_mut().playlist_clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{detect, proj_name, vr_pill_label};

    #[test]
    fn detect_vr_and_stereo_tags() {
        assert_eq!(detect("clip_360_sbs.mp4"), (1, 1));
        assert_eq!(detect("clip_vr180_tb.mkv"), (2, 2));
        assert_eq!(detect("clip_180.mp4"), (2, 1)); // 180 defaults to SBS
        assert_eq!(detect("lens_fisheye.mp4"), (3, 0));
        assert_eq!(detect("pano_cubemap_ou.mp4"), (4, 2));
        assert_eq!(detect("scene_cylindrical.mp4"), (5, 0));
        assert_eq!(detect("youtube_eac_lr.mp4"), (6, 1));
        assert_eq!(detect("movie.mkv"), (0, 0));
    }

    #[test]
    fn labels_match_modes() {
        assert_eq!(proj_name(6), "EAC 3×2");
        assert_eq!(vr_pill_label(2, 1), "180° · SBS");
        assert_eq!(vr_pill_label(0, 0), "Flat");
    }
}
