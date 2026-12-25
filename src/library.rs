//! Playlist, history, bookmarks, and JSON media library index.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MEDIA: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "m4v", "ts", "m2ts", "mp3", "flac", "m4a"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaEntry {
    pub path: String,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub vcodec: String,
    #[serde(default)]
    pub acodec: String,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub probe: crate::probe::MediaProbe,
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct MediaIndex {
    pub folders: Vec<String>,
    pub items: Vec<MediaEntry>,
}

#[derive(Clone, Debug)]
pub struct BrowserItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct Bookmark {
    pub path: String,
    pub time: f64,
    pub projection: i32,
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
    pub note: String,
}

#[derive(Default)]
pub struct Library {
    pub playlist: Vec<String>,
    pub titles: std::collections::HashMap<String, String>,
    pub index: usize,
    pub current: Option<String>,
    pub history: Vec<(String, f64)>,
    pub history_durations: std::collections::HashMap<String, f64>,
    pub marks: Vec<Bookmark>,
    pub media_index: MediaIndex,
    pub vr_prefs: std::collections::HashMap<String, (i32, i32, i32)>,
}

pub fn data_dir() -> PathBuf {
    use std::sync::OnceLock;
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        #[cfg(target_os = "windows")]
        let base = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .filter(|v| !v.is_empty())
                    .map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
            })
            .unwrap_or_else(|| PathBuf::from("."));
        #[cfg(not(target_os = "windows"))]
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|p| PathBuf::from(p).join(".local/share"))
            })
            .unwrap_or_else(|| PathBuf::from("."));
        let dir = base.join("orbit");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("orbit: failed to create data dir {}: {e}", dir.display());
        }
        dir
    })
    .clone()
}

/// Atomic-ish write: writes to a unique sibling temp file, then renames over
/// the target so a crash mid-write can't leave a torn file. Cleans up the temp
/// file on failure and returns any I/O error.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = PathBuf::from(format!(
        "{}.tmp-{}-{}",
        path.to_string_lossy(),
        std::process::id(),
        n
    ));
    let res = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

fn write_atomic_log(path: &Path, text: &str) {
    if let Err(e) = write_atomic(path, text) {
        eprintln!("orbit: failed to save {}: {e}", path.display());
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_videos_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_VIDEOS_DIR") {
        let p = PathBuf::from(xdg);
        if p.is_dir() {
            return p;
        }
    }
    let candidate = home_dir().join("Videos");
    if candidate.is_dir() {
        return candidate;
    }
    data_dir()
}

fn is_media(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|x| MEDIA.contains(&x.to_string_lossy().to_lowercase().as_str()))
}

fn collect_media_recursive(dir: &Path, out: &mut Vec<MediaEntry>, depth: u32, visited: &mut std::collections::HashSet<PathBuf>) {
    if depth > 6 {
        return;
    }
    // Symlinked dirs otherwise multiply walks exponentially (depth cap
    // alone doesn't prevent re-walking the same subtree many times).
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !visited.insert(canon) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_media_recursive(&path, out, depth + 1, visited);
        } else if is_media(&path) {
            let size = entry.metadata().map_or(0, |m| m.len());
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_uppercase())
                .unwrap_or_default();
            out.push(MediaEntry {
                path: path.to_string_lossy().into_owned(),
                name,
                size,
                duration: 0.0,
                width: 0,
                height: 0,
                vcodec: String::new(),
                acodec: String::new(),
                ext,
                probe: crate::probe::MediaProbe::default(),
            });
        }
    }
}

/// Pure recursive scan (safe to run on a background thread).
pub fn scan_dir_recursive(dir: &Path) -> Vec<MediaEntry> {
    let mut out = Vec::new();
    let mut visited = std::collections::HashSet::new();
    collect_media_recursive(dir, &mut out, 0, &mut visited);
    out
}

/// Pure scan of several folders (background-thread safe).
pub fn scan_folders(folders: &[String]) -> Vec<MediaEntry> {
    let mut out = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for f in folders {
        collect_media_recursive(Path::new(f), &mut out, 0, &mut visited);
    }
    out
}

pub fn browse_dir(dir: &Path) -> Vec<BrowserItem> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let full = path.to_string_lossy().into_owned();
        if path.is_dir() {
            dirs.push(BrowserItem { path: full, name, is_dir: true });
        } else if is_media(&path) {
            files.push(BrowserItem { path: full, name, is_dir: false });
        }
    }
    dirs.sort_by_cached_key(|i| i.name.to_lowercase());
    files.sort_by_cached_key(|i| i.name.to_lowercase());
    dirs.extend(files);
    dirs
}

/// TSV field escaping (v2 format). Files written by this version start
/// with a `#orbit-tsv-v2` marker line; readers without the marker treat
/// fields literally (pre-v2 files, incl. `C:\temp\...`, load unchanged),
/// readers with it unescape. Single-pass both ways (no replace chains).
pub const TSV_HEADER: &str = "#orbit-tsv-v2";

pub fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

pub fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

pub fn is_v2(content: &str) -> bool {
    content.lines().next() == Some(TSV_HEADER)
}

fn read(name: &str) -> Vec<(String, f64)> {
    let content = std::fs::read_to_string(data_dir().join(name)).unwrap_or_default();
    let v2 = is_v2(&content);
    content.lines()
        .filter_map(|l| l.rsplit_once('\t').and_then(|(p, t)| {
            let p = if v2 { unescape_field(p) } else { p.to_string() };
            Some((p, t.parse().ok()?))
        }))
        .collect()
}

fn write(name: &str, rows: &[(String, f64)]) {
    let mut text = format!("{TSV_HEADER}\n");
    for (p, t) in rows {
        text.push_str(&format!("{}\t{t}\n", escape_field(p)));
    }
    write_atomic_log(&data_dir().join(name), &text);
}

pub fn short(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(path.into())
}

pub fn clock(t: f64) -> String {
    let s = t as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn read_marks() -> Vec<Bookmark> {
    let content = std::fs::read_to_string(data_dir().join("bookmarks.tsv")).unwrap_or_default();
    let v2 = is_v2(&content);
    let un = |s: &str| if v2 { unescape_field(s) } else { s.to_string() };
    content
        .lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 6 {
                Some(Bookmark {
                    path: un(parts[0]),
                    time: parts[1].parse().ok()?,
                    projection: parts[2].parse().unwrap_or(0),
                    yaw: parts[3].parse().unwrap_or(0.0),
                    pitch: parts[4].parse().unwrap_or(0.0),
                    fov: parts[5].parse().unwrap_or(1.57),
                    note: parts.get(6).map(|s| un(s)).unwrap_or_default(),
                })
            } else if parts.len() == 2 {
                Some(Bookmark {
                    path: un(parts[0]),
                    time: parts[1].parse().ok()?,
                    projection: 0,
                    yaw: 0.0,
                    pitch: 0.0,
                    fov: 1.57,
                    note: String::new(),
                })
            } else {
                None
            }
        })
        .collect()
}

fn write_marks(marks: &[Bookmark]) {
    let mut text = format!("{TSV_HEADER}\n");
    for m in marks {
        text.push_str(&format!(
            "{}\t{}\t{}\t{:.4}\t{:.4}\t{:.4}\t{}\n",
            escape_field(&m.path),
            m.time,
            m.projection,
            m.yaw,
            m.pitch,
            m.fov,
            escape_field(&m.note),
        ));
    }
    write_atomic_log(&data_dir().join("bookmarks.tsv"), &text);
}

impl Library {
    pub fn load() -> Self {
        let playlist = read("playlist.tsv").into_iter().map(|(p, _)| p).collect();
        let media_index = std::fs::read_to_string(data_dir().join("library.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let vr_content = std::fs::read_to_string(data_dir().join("vr_prefs.tsv")).unwrap_or_default();
        let vr_v2 = is_v2(&vr_content);
        let vr_prefs = vr_content
            .lines()
            .filter_map(|line| {
                let p: Vec<&str> = line.split('\t').collect();
                if p.len() >= 4 {
                    let path = if vr_v2 { unescape_field(p[0]) } else { p[0].to_string() };
                    Some((
                        path,
                        (p[1].parse().ok()?, p[2].parse().ok()?, p[3].parse().ok()?),
                    ))
                } else {
                    None
                }
            })
            .collect();
        let mut history = Vec::new();
        let mut history_durations = std::collections::HashMap::new();
        let hist_content = std::fs::read_to_string(data_dir().join("history.tsv")).unwrap_or_default();
        let hist_v2 = is_v2(&hist_content);
        for line in hist_content.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 2 {
                if let Ok(pos) = parts[1].parse::<f64>() {
                    let p = if hist_v2 { unescape_field(parts[0]) } else { parts[0].to_string() };
                    if parts.len() >= 3 {
                        if let Ok(dur) = parts[2].parse::<f64>() {
                            if dur > 0.0 {
                                history_durations.insert(p.clone(), dur);
                            }
                        }
                    }
                    history.push((p, pos));
                }
            }
        }
        // Coherent caps: newest 100 kept; durations pruned to exactly
        // those paths (anything else is dead weight re-saved forever).
        // NOTE: truncation is destructive once any later save happens.
        history.truncate(100);
        {
            let keep: std::collections::HashSet<&str> = history.iter().map(|(p, _)| p.as_str()).collect();
            history_durations.retain(|p, _| keep.contains(p.as_str()));
        }
        Library {
            playlist,
            history,
            history_durations,
            marks: read_marks(),
            media_index,
            vr_prefs,
            ..Default::default()
        }
    }
    fn save_playlist(&self) {
        let rows: Vec<(String, f64)> = self.playlist.iter().map(|p| (p.clone(), 0.0)).collect();
        write("playlist.tsv", &rows);
    }
    fn save_history(&self) {
        let mut text = format!("{TSV_HEADER}\n");
        for (p, t) in &self.history {
            let d = self.history_durations.get(p).copied().unwrap_or(0.0);
            text.push_str(&format!("{}\t{t}\t{d}\n", escape_field(p)));
        }
        write_atomic_log(&data_dir().join("history.tsv"), &text);
    }
    fn save_marks(&self) {
        write_marks(&self.marks);
    }
    fn save_media_index(&self) {
        if let Ok(json) = serde_json::to_string(&self.media_index) {
            write_atomic_log(&data_dir().join("library.json"), &json);
        }
    }
    /// A folder becomes a playlist of its media files; anything else is added to the list.
    pub fn choose(&mut self, path: &str) -> Option<String> {
        if Path::new(path).is_dir() {
            let mut files: Vec<String> = std::fs::read_dir(path).ok()?.flatten().map(|e| e.path())
                .filter(|p| is_media(p))
                .map(|p| p.to_string_lossy().into_owned()).collect();
            files.sort();
            let first = files.first().cloned()?;
            self.playlist = files;
            self.index = 0;
            self.save_playlist();
            return Some(first);
        }
        self.index = self.playlist.iter().position(|p| p == path).unwrap_or_else(|| {
            self.playlist.push(path.to_string());
            self.save_playlist();
            self.playlist.len() - 1
        });
        Some(path.to_string())
    }
    pub fn playlist_add(&mut self, path: &str) {
        if !self.playlist.iter().any(|p| p == path) {
            self.playlist.push(path.to_string());
            self.save_playlist();
        }
    }
    /// Applies entries collected (possibly on a background thread) by `scan_dir_recursive`.
    pub fn playlist_add_entries(&mut self, mut entries: Vec<MediaEntry>) {
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let mut seen: std::collections::HashSet<String> = self.playlist.iter().cloned().collect();
        let mut changed = false;
        for e in entries {
            // Insert as we push so intra-batch duplicates (e.g. via
            // symlinked dirs) are also caught.
            if !seen.contains(e.path.as_str()) {
                seen.insert(e.path.clone());
                self.playlist.push(e.path);
                changed = true;
            }
        }
        if changed {
            self.save_playlist();
        }
    }
    pub fn playlist_shuffle(&mut self) {
        let len = self.playlist.len();
        if len < 2 {
            return;
        }
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9e37_79b9_7f4a_7c15, |d| d.as_nanos() as u64 ^ 0x517c_c1b7_2722_0a95);
        for i in (1..len).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let j = (seed as usize) % (i + 1);
            self.playlist.swap(i, j);
        }
        if let Some(cur) = self.current.as_deref() {
            if let Some(pos) = self.playlist.iter().position(|p| p == cur) {
                self.index = pos;
            }
        }
        self.save_playlist();
    }
    pub fn playlist_sort(&mut self) {
        if self.playlist.len() < 2 {
            return;
        }
        let keys: std::collections::HashMap<String, String> = self
            .playlist
            .iter()
            .map(|p| (p.clone(), self.display_name(p).to_lowercase()))
            .collect();
        self.playlist.sort_by(|a, b| keys.get(a).cmp(&keys.get(b)));
        if let Some(cur) = self.current.as_deref() {
            if let Some(pos) = self.playlist.iter().position(|p| p == cur) {
                self.index = pos;
            }
        }
        self.save_playlist();
    }
    pub fn playlist_remove(&mut self, idx: usize) {
        if idx >= self.playlist.len() {
            return;
        }
        self.playlist.remove(idx);
        if self.playlist.is_empty() {
            self.index = 0;
        } else if idx < self.index || self.index >= self.playlist.len() {
            self.index = self.index.saturating_sub(1);
        }
        self.save_playlist();
    }
    pub fn playlist_move(&mut self, idx: usize, delta: isize) {
        let Some(target) = idx.checked_add_signed(delta) else { return };
        if idx >= self.playlist.len() || target >= self.playlist.len() {
            return;
        }
        self.playlist.swap(idx, target);
        if self.index == idx {
            self.index = target;
        } else if self.index == target {
            self.index = idx;
        }
        self.save_playlist();
    }
    pub fn display_name(&self, path: &str) -> String {
        if let Some(t) = self.titles.get(path) {
            if !t.is_empty() {
                return t.clone();
            }
        }
        short(path)
    }
    pub fn replace_from_stream(&mut self, entries: Vec<(String, String)>) {
        self.playlist.clear();
        self.titles.clear();
        for (title, url) in entries {
            if !title.is_empty() {
                self.titles.insert(url.clone(), title);
            }
            self.playlist.push(url);
        }
        self.index = 0;
        self.save_playlist();
    }
    pub fn playlist_clear(&mut self) {
        self.playlist.clear();
        self.titles.clear();
        self.index = 0;
        self.save_playlist();
    }
    pub fn import_m3u(&mut self, path: &Path) -> usize {
        let Ok(content) = std::fs::read_to_string(path) else { return 0 };
        let parsed = parse_m3u(&content);
        let count = parsed.len();
        if count > 0 {
            self.replace_from_stream(parsed);
        }
        count
    }
    pub fn export_m3u(&self, path: &Path) -> std::io::Result<()> {
        let content = format_m3u(&self.playlist, &self.titles);
        std::fs::write(path, content)
    }
    pub fn neighbour(&self, step: isize) -> Option<String> {
        self.playlist.get(self.index.checked_add_signed(step)?).cloned()
    }
    pub fn remember_with_duration(&mut self, position: f64, duration: f64) {
        let Some(path) = self.current.clone() else { return };
        if duration > 0.0 {
            self.history_durations.insert(path.clone(), duration);
        }
        self.history.retain(|(p, _)| *p != path);
        self.history.insert(0, (path, position));
        self.history.truncate(100);
        {
            let keep: std::collections::HashSet<&str> = self.history.iter().map(|(p, _)| p.as_str()).collect();
            self.history_durations.retain(|p, _| keep.contains(p.as_str()));
        }
        self.save_history();
    }
    pub fn history_remove(&mut self, idx: usize) {
        if idx < self.history.len() {
            self.history.remove(idx);
            self.save_history();
        }
    }
    pub fn history_clear(&mut self) {
        self.history.clear();
        self.save_history();
    }
    pub fn resume(&self, path: &str) -> f64 {
        self.history.iter().find(|(p, _)| p == path).map_or(0.0, |(_, t)| *t)
    }
    pub fn set_vr_pref(&mut self, path: &str, proj: i32, layout: i32, output: i32) {
        if path.is_empty() { return; }
        self.vr_prefs.insert(path.to_string(), (proj, layout, output));
        let mut text = format!("{TSV_HEADER}\n");
        for (p, (pr, l, o)) in &self.vr_prefs {
            text.push_str(&format!("{}\t{pr}\t{l}\t{o}\n", escape_field(p)));
        }
        write_atomic_log(&data_dir().join("vr_prefs.tsv"), &text);
    }
    pub fn get_vr_pref(&self, path: &str) -> Option<(i32, i32, i32)> {
        self.vr_prefs.get(path).copied()
    }
    pub fn bookmark(&mut self, position: f64, projection: i32, yaw: f32, pitch: f32, fov: f32) {
        if let Some(path) = self.current.clone() {
            self.marks.push(Bookmark { path, time: position, projection, yaw, pitch, fov, note: String::new() });
            self.save_marks();
        }
    }
    pub fn bookmark_remove(&mut self, idx: usize) {
        if idx < self.marks.len() {
            self.marks.remove(idx);
            self.save_marks();
        }
    }
    pub fn bookmark_clear(&mut self) {
        self.marks.clear();
        self.save_marks();
    }
    pub fn add_library_folder(&mut self, dir: &str) {
        let p = Path::new(dir);
        if !p.is_dir() {
            return;
        }
        let norm = dir.to_string();
        if !self.media_index.folders.iter().any(|f| f == &norm) {
            self.media_index.folders.push(norm);
        }
        // NOTE: rescanning is the caller's job now (background thread
        // via scan_folders + apply_rescan), to keep the UI responsive.
        self.save_media_index();
    }
    /// Removes a folder and its items from the library index.
    pub fn remove_library_folder(&mut self, dir: &str) {
        self.media_index.folders.retain(|f| f != dir);
        self.media_index.items.retain(|i| !i.path.starts_with(dir));
        self.save_media_index();
    }
    /// Applies items collected (possibly on a background thread) by `scan_folders`,
    /// preserving any previously cached media metadata for unchanged paths.
    pub fn apply_rescan(&mut self, mut items: Vec<MediaEntry>) {
        let old: std::collections::HashMap<String, crate::probe::MediaProbe> = self
            .media_index
            .items
            .iter()
            .filter(|i| i.probe.probed)
            .map(|i| (i.path.clone(), i.probe.clone()))
            .collect();
        for it in &mut items {
            if !it.probe.probed {
                if let Some(prev) = old.get(&it.path) {
                    if prev.size == it.size {
                        it.probe = prev.clone();
                        it.duration = prev.duration;
                        it.width = prev.width;
                        it.height = prev.height;
                        it.vcodec = prev.vcodec.clone();
                        it.acodec = prev.acodec.clone();
                    }
                }
            }
        }
        items.sort_by_cached_key(|i| i.name.to_lowercase());
        items.dedup_by(|a, b| a.path == b.path);
        self.media_index.items = items;
        self.save_media_index();
    }
    #[allow(dead_code)]
    pub fn update_entry_probe(&mut self, path: &str, p: crate::probe::MediaProbe) {
        if let Some(it) = self.media_index.items.iter_mut().find(|i| i.path == path) {
            it.duration = p.duration;
            it.width = p.width;
            it.height = p.height;
            it.vcodec = p.vcodec.clone();
            it.acodec = p.acodec.clone();
            it.probe = p;
            self.save_media_index();
        }
    }
}

pub fn parse_m3u(content: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut pending_title = String::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            pending_title = info.split_once(',').map_or("", |(_, t)| t.trim()).to_string();
        } else if !line.starts_with('#') {
            out.push((std::mem::take(&mut pending_title), line.to_string()));
        }
    }
    out
}

pub fn format_m3u(paths: &[String], titles: &std::collections::HashMap<String, String>) -> String {
    let mut out = String::from("#EXTM3U\n");
    for p in paths {
        let title = titles.get(p).filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| short(p));
        out.push_str(&format!("#EXTINF:-1,{title}\n{p}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{escape_field, format_m3u, parse_m3u, unescape_field};
    use std::collections::HashMap;

    #[test]
    fn tsv_escape_round_trip() {
        for s in [
            "C:\\temp\\movie.mkv",
            "C:\\test\\clip.mp4",
            "literal\\tname.mp4",
            "with\ttab.mkv",
            "with\nnewline.mp4",
            "trailing\\",
            "plain.mp4",
        ] {
            assert_eq!(unescape_field(&escape_field(s)), s, "round trip failed for {s:?}");
        }
        // Escaped form contains no literal tab/newline (TSV-safe).
        assert!(!escape_field("a\tb\nc").contains('\t'));
        assert!(!escape_field("a\tb\nc").contains('\n'));
        // Unknown escape sequences pass through literally (old files).
        assert_eq!(unescape_field(r"C:\movies\file.mp4"), r"C:\movies\file.mp4");
    }

    #[test]
    fn m3u_round_trip() {
        let sample = "#EXTM3U\n#EXTINF:-1,News HD\nhttps://example.com/news.m3u8\n#EXTINF:-1,Local\n/tmp/a.mp4\n";
        let parsed = parse_m3u(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], ("News HD".into(), "https://example.com/news.m3u8".into()));
        let paths: Vec<String> = parsed.iter().map(|(_, u)| u.clone()).collect();
        let mut titles = HashMap::new();
        for (t, u) in parsed { titles.insert(u, t); }
        let exported = format_m3u(&paths, &titles);
        assert!(exported.contains("#EXTINF:-1,News HD\nhttps://example.com/news.m3u8"));
        assert!(exported.contains("#EXTINF:-1,Local\n/tmp/a.mp4"));
    }
}
