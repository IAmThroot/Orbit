//! Asynchronous cached video frame thumbnail generator using ffmpeg.
//!
//! A small bounded worker pool (3 threads) generates thumbnails, so
//! opening a large library can never spawn hundreds of ffmpeg
//! processes. Jobs write to a `.part` file renamed into place on
//! success, so a killed/failed run never poisons the cache with a
//! partial image. Failures are negative-cached for 10 minutes.
use crate::library::data_dir;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const WORKERS: usize = 3;
const MAX_PENDING: usize = 256;
const JOB_TIMEOUT: Duration = Duration::from_secs(10);
const FAIL_TTL: Duration = Duration::from_secs(600);

struct Job {
    src: String,
    dst: PathBuf,
    seek: f64,
}

fn pending() -> &'static Mutex<HashSet<PathBuf>> {
    static SET: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn failed() -> &'static Mutex<HashMap<PathBuf, Instant>> {
    static MAP: OnceLock<Mutex<HashMap<PathBuf, Instant>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn queue() -> &'static Sender<Job> {
    static QUEUE: OnceLock<Sender<Job>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..WORKERS {
            let rx = rx.clone();
            std::thread::spawn(move || loop {
                let job = {
                    let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                    guard.recv()
                };
                let Ok(job) = job else { break };
                run_job(job);
            });
        }
        tx
    })
}

fn run_job(job: Job) {
    let tmp = PathBuf::from(format!("{}.part", job.dst.to_string_lossy()));
    let ss = format!("{:.1}", job.seek);
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin", "-v", "error", "-y",
        "-ss", &ss, "-i", &job.src,
        "-frames:v", "1", "-vf", "scale=240:-1",
        "-q:v", "5",
    ])
    .arg(&tmp)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let mut ok = false;
    if let Ok(mut child) = cmd.spawn() {
        let deadline = Instant::now() + JOB_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    ok = status.success();
                    break;
                }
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
    }
    if ok && tmp.is_file() {
        if std::fs::rename(&tmp, &job.dst).is_err() {
            let _ = std::fs::remove_file(&tmp);
            mark_failed(&job.dst);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
        mark_failed(&job.dst);
    }
    if let Ok(mut set) = pending().lock() {
        set.remove(&job.dst);
    }
}

fn mark_failed(dst: &Path) {
    if let Ok(mut map) = failed().lock() {
        map.insert(dst.to_path_buf(), Instant::now());
    }
}

fn recently_failed(dst: &Path) -> bool {
    if let Ok(mut map) = failed().lock() {
        if let Some(t) = map.get(dst) {
            if t.elapsed() < FAIL_TTL {
                return true;
            }
            map.remove(dst);
        }
    }
    false
}

fn cache_dir() -> PathBuf {
    let dir = data_dir().join("thumbs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn key_path(path: &str, at_sec: Option<f64>) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    if let Some(t) = at_sec {
        (t.round() as i64).hash(&mut h);
    }
    let hash = h.finish();
    cache_dir().join(format!("{hash:016x}.jpg"))
}

/// Returns the cached thumbnail path if it already exists, otherwise
/// queues ffmpeg generation in the bounded worker pool.
pub fn get_or_request(path: &str, at_sec: Option<f64>) -> Option<PathBuf> {
    if path.is_empty() || path.starts_with("http://") || path.starts_with("https://") {
        return None;
    }
    if !Path::new(path).is_file() {
        return None;
    }
    let out = key_path(path, at_sec);
    if out.is_file() {
        return Some(out);
    }
    if recently_failed(&out) {
        return None;
    }
    let should_spawn = {
        let mut set = pending().lock().ok()?;
        // Bound total queued+running work; excess requests retry on
        // the next refresh once slots free up.
        if set.len() >= MAX_PENDING {
            return None;
        }
        set.insert(out.clone())
    };
    if should_spawn {
        let _ = queue().send(Job {
            src: path.to_string(),
            dst: out,
            seek: at_sec.unwrap_or(5.0).max(0.0),
        });
    }
    None
}
