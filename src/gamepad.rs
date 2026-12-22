//! Manual gamepad look/zoom input.
//!
//! Nothing is read at startup. The user picks a device in
//! Tools -> Gamepad; only then is a reader thread spawned for that
//! one device. Selecting another device (or Off) stops the thread.
//! Linux reads the joystick API (`/dev/input/jsN`); Windows polls
//! XInput directly (dynamically loaded, no extra crate).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

#[derive(Default, Clone, Copy)]
pub struct GamepadState {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

/// A selectable device. `id` is the Linux device path (`/dev/input/js0`)
/// or `xinput:<index>` on Windows; `label` is shown in the menu.
#[derive(Clone)]
pub struct GamepadDevice {
    pub id: String,
    pub label: String,
}

/// Live reader for one selected device. Dropping it (after `stop`)
/// ends the thread; `stop()` asks it to exit promptly.
pub struct Handle {
    pub rx: Receiver<GamepadState>,
    stop: Arc<AtomicBool>,
}

impl Handle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
    }
}

const DEADZONE: f32 = 0.18;

fn apply_deadzone(v: f32) -> f32 {
    let a = v.abs().min(1.0);
    if a < DEADZONE {
        0.0
    } else {
        v.signum() * (a - DEADZONE) / (1.0 - DEADZONE)
    }
}

fn spawn<F>(f: F) -> Handle
where
    F: FnOnce(mpsc::Sender<GamepadState>, Arc<AtomicBool>) + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    std::thread::spawn(move || f(tx, stop_thread));
    Handle { rx, stop }
}

// ---------------------------------------------------------------- Linux

#[cfg(target_os = "linux")]
pub fn enumerate() -> Vec<GamepadDevice> {
    let mut out = Vec::new();
    for i in 0..16 {
        let path = format!("/dev/input/js{i}");
        if !std::path::Path::new(&path).exists() {
            continue;
        }
        let name = std::fs::read_to_string(format!("/sys/class/input/js{i}/device/name"))
            .map(|s| s.trim().to_string())
            .ok()
            .filter(|s| !s.is_empty());
        let label = match name {
            Some(n) => format!("js{i} — {n}"),
            None => format!("js{i}"),
        };
        out.push(GamepadDevice { id: path, label });
    }
    out
}

#[cfg(target_os = "linux")]
pub fn start(device: &GamepadDevice) -> Handle {
    let path = device.id.clone();
    spawn(move |tx, stop| {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK so the loop can notice `stop` promptly.
        const O_NONBLOCK: i32 = 0o4000;
        let mut state = GamepadState::default();
        let mut last_send = std::time::Instant::now();
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 128];
        'outer: loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let mut file = match std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(O_NONBLOCK)
                .open(&path)
            {
                Ok(f) => f,
                Err(_) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    continue;
                }
            };
            loop {
                if stop.load(Ordering::Relaxed) {
                    break 'outer;
                }
                match file.read(&mut chunk) {
                    Ok(0) => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        // Periodic resend: the consumer expires state
                        // after 150 ms without events, so a held stick
                        // (no new axis events) must keep reporting.
                        if last_send.elapsed() >= std::time::Duration::from_millis(50) {
                            last_send = std::time::Instant::now();
                            if tx.send(state).is_err() {
                                break 'outer;
                            }
                        }
                    }
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        while buf.len() >= 8 {
                            let ev: [u8; 8] = buf[..8].try_into().unwrap();
                            buf.drain(..8);
                            let value = i16::from_le_bytes([ev[4], ev[5]]) as f32 / 32767.0;
                            let ev_type = ev[6];
                            let number = ev[7];
                            // Skip kernel initial-state events (0x80):
                            // they report resting positions of whatever
                            // device owns this node, not live input.
                            if ev_type & 0x80 != 0 || ev_type & 0x7f != 0x02 {
                                continue;
                            }
                            let v = apply_deadzone(value);
                            match number {
                                3 => state.yaw = v,
                                4 => state.pitch = v,
                                1 => state.zoom = -v,
                                _ => {}
                            }
                            last_send = std::time::Instant::now();
                            if tx.send(state).is_err() {
                                break 'outer;
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        if last_send.elapsed() >= std::time::Duration::from_millis(50) {
                            last_send = std::time::Instant::now();
                            if tx.send(state).is_err() {
                                break 'outer;
                            }
                        }
                    }
                    Err(_) => break, // reopen (device may have been replugged)
                }
            }
        }
        let _ = tx.send(GamepadState::default());
    })
}

// ---------------------------------------------------------------- Windows

#[cfg(target_os = "windows")]
mod win {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    #[derive(Default)]
    pub struct Pad {
        pub buttons: u16,
        pub lt: u8,
        pub rt: u8,
        pub lx: i16,
        pub ly: i16,
        pub rx: i16,
        pub ry: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct State {
        pub packet: u32,
        pub pad: Pad,
    }

    pub type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;

    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }

    pub fn load_get_state() -> Option<GetState> {
        for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
            let wide: Vec<u16> = OsStr::new(dll).encode_wide().chain(Some(0)).collect();
            let module = unsafe { LoadLibraryW(wide.as_ptr()) };
            if module.is_null() {
                continue;
            }
            let proc = unsafe { GetProcAddress(module, b"XInputGetState\0".as_ptr() as *const _) };
            if !proc.is_null() {
                return Some(unsafe { std::mem::transmute::<*mut c_void, GetState>(proc) });
            }
        }
        None
    }

    pub fn connected(get: GetState, index: u32) -> bool {
        let mut state = State::default();
        unsafe { get(index, &mut state) == 0 }
    }
}

#[cfg(target_os = "windows")]
pub fn enumerate() -> Vec<GamepadDevice> {
    let mut out = Vec::new();
    if let Some(get) = win::load_get_state() {
        for i in 0..4u32 {
            if win::connected(get, i) {
                out.push(GamepadDevice {
                    id: format!("xinput:{i}"),
                    label: format!("Gamepad {} (XInput)", i + 1),
                });
            }
        }
    }
    out
}

#[cfg(target_os = "windows")]
pub fn start(device: &GamepadDevice) -> Handle {
    let index: u32 = device.id.strip_prefix("xinput:").and_then(|s| s.parse().ok()).unwrap_or(0);
    spawn(move |tx, stop| {
        let get = match win::load_get_state() {
            Some(g) => g,
            None => return,
        };
        while !stop.load(Ordering::Relaxed) {
            let mut state = GamepadState::default();
            let mut raw = win::State::default();
            if unsafe { get(index, &mut raw) } == 0 {
                let dz = apply_deadzone;
                state.yaw = dz(raw.pad.rx as f32 / 32767.0);
                // XInput Y is up-positive; Linux joystick Y is down-positive.
                state.pitch = -dz(raw.pad.ry as f32 / 32767.0);
                let trig = |v: u8| {
                    let t = v as f32 / 255.0;
                    if t < 0.15 { 0.0 } else { (t - 0.15) / 0.85 }
                };
                state.zoom = trig(raw.pad.rt) - trig(raw.pad.lt);
            }
            if tx.send(state).is_err() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let _ = tx.send(GamepadState::default());
    })
}

// ---------------------------------------------------------------- other

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn enumerate() -> Vec<GamepadDevice> {
    Vec::new()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn start(_device: &GamepadDevice) -> Handle {
    spawn(|_tx, stop| {
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    })
}
