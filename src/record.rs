//! Records the rendered view (after panning and stereo output) through ffmpeg,
//! optionally muxing audio from the source file starting at the record position.
use glow::HasContext;
use std::{
    cell::RefCell,
    io::Write,
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    sync::mpsc::{sync_channel, SyncSender},
    time::{Duration, Instant},
};

const FPS: u64 = 30;
const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / FPS);

struct Job {
    frames: SyncSender<Vec<u8>>,
    thread: std::thread::JoinHandle<()>,
    size: (i32, i32),
    next_frame: Instant,
}

#[derive(Default)]
struct State {
    wanted: bool,
    source: Option<String>,
    out_dir: Option<std::path::PathBuf>,
    job: Option<Job>,
}

thread_local!(static STATE: RefCell<State> = RefCell::default());

/// Cross-thread mirror of `wanted` (toggle runs on the UI thread,
/// `frame()` on the render thread) so callers can skip work cheaply.
static RECORDING: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn set_error(msg: String) {
    eprintln!("record: {msg}");
    if let Ok(mut guard) = LAST_ERROR.lock() {
        *guard = Some(msg);
    }
}

pub fn take_error() -> Option<String> {
    LAST_ERROR.lock().ok().and_then(|mut g| g.take())
}

pub fn is_recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

fn finish(job: Job) {
    drop(job.frames); // closes ffmpeg's input so it can finalise the file
    let _ = job.thread.join();
}

fn finish_detached(job: Job) {
    // Finalizing can block if ffmpeg stalls; never do it on the
    // UI/render thread. Exit path uses synchronous finish() instead.
    std::thread::spawn(move || finish(job));
}

/// Starts or stops view recording. Returns true if recording is now on.
/// `detached=true` finalizes asynchronously (normal use);
/// `detached=false` blocks until ffmpeg exits (process exit path).
pub fn toggle(source_path: &str, out_dir: &Path, detached: bool) -> bool {
    STATE.with_borrow_mut(|s| {
        s.wanted = !s.wanted;
        if s.wanted {
            s.out_dir = Some(out_dir.to_path_buf());
            s.source = if !source_path.is_empty() && Path::new(source_path).is_file() {
                Some(source_path.to_string())
            } else {
                None
            };
        } else {
            s.source = None;
            s.out_dir = None;
            if let Some(job) = s.job.take() {
                if detached {
                    finish_detached(job);
                } else {
                    finish(job);
                }
            }
        }
        RECORDING.store(s.wanted, Ordering::Relaxed);
        s.wanted
    })
}

pub fn stop() {
    if STATE.with_borrow(|s| s.wanted) {
        // Synchronous: process is exiting, the file must be finalized.
        toggle("", &crate::library::default_videos_dir(), false);
    }
}

fn start(w: i32, h: i32, source: Option<&str>, out_dir: Option<&Path>, start_pos: f64) -> Option<Job> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let dir = out_dir.map(|p| p.to_path_buf()).unwrap_or_else(crate::library::default_videos_dir);
    let _ = std::fs::create_dir_all(&dir);
    // Unique per job: a detached finisher may still be writing the
    // previous file when a new recording starts within the same second.
    static JOB_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = JOB_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file = dir.join(format!("view-{secs}-{n}.mkv"));

    let mut cmd = crate::extras::bg_cmd("ffmpeg");
    cmd.args([
        "-v", "error", "-y",
        "-framerate", &FPS.to_string(),
        "-f", "rawvideo", "-pix_fmt", "rgba",
        "-s", &format!("{w}x{h}"),
        "-i", "-",
    ]);
    if let Some(src) = source {
        let seek = start_pos.max(0.0);
        cmd.args(["-ss", &format!("{seek:.3}"), "-i", src]);
        cmd.args(["-map", "0:v:0", "-map", "1:a:0?"]);
    }
    cmd.args([
        "-vf", "vflip,crop=trunc(iw/2)*2:trunc(ih/2)*2",
        "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p",
    ]);
    if source.is_some() {
        cmd.args(["-c:a", "aac", "-b:a", "192k", "-shortest"]);
    }
    let mut child = match cmd.arg(file).stdin(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => {
            set_error(format!("Recording failed to start (ffmpeg: {e})"));
            return None;
        }
    };

    let mut input = child.stdin.take()?;
    let (frames, queue) = sync_channel::<Vec<u8>>(4);
    let thread = std::thread::spawn(move || {
        for frame in queue {
            if input.write_all(&frame).is_err() {
                break;
            }
        }
        drop(input);
        match child.wait() {
            Ok(status) if !status.success() => {
                set_error(format!("Recording failed to finalize (ffmpeg exited with {status})"));
            }
            Err(e) => {
                set_error(format!("Recording wait failed: {e}"));
            }
            _ => {}
        }
    });
    Some(Job {
        frames,
        thread,
        size: (w, h),
        next_frame: Instant::now(),
    })
}

/// Call while the finished view's framebuffer is bound.
pub unsafe fn frame(gl: &glow::Context, w: i32, h: i32, current_pos: f64) {
    STATE.with_borrow_mut(|s| {
        if !s.wanted {
            return;
        }
        // A resize ends the current file and starts a new one aligned to current_pos.
        if s.job.as_ref().is_some_and(|j| j.size != (w, h)) {
            if let Some(j) = s.job.take() {
                finish_detached(j);
            }
        }
        if s.job.is_none() {
            s.job = start(w, h, s.source.as_deref(), s.out_dir.as_deref(), current_pos);
            if s.job.is_none() {
                s.wanted = false;
                RECORDING.store(false, Ordering::Relaxed);
                s.source = None;
                s.out_dir = None;
            }
        }
        let Some(job) = &mut s.job else { return };
        // Overflow-checked size BEFORE advancing frame timing, so an
        // absurd resolution can't spin-retry the allocation each frame.
        let Some(frame_bytes) = w.checked_mul(h).and_then(|n| (n as usize).checked_mul(4)) else {
            return;
        };
        let now = Instant::now();
        if now < job.next_frame {
            return;
        }
        job.next_frame += FRAME_INTERVAL;
        if job.next_frame < now {
            job.next_frame = now + FRAME_INTERVAL;
        }
        // NOTE: read_pixels is a synchronous GPU->CPU stall on the render
        // thread. Async PBO readback is a known non-goal of this step.
        let mut pixels = vec![0u8; frame_bytes];
        unsafe {
            gl.read_pixels(
                0,
                0,
                w,
                h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            )
        };
        let _ = job.frames.try_send(pixels); // drop frames rather than stall playback
    })
}
