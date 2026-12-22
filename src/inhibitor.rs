//! Prevents the OS from sleeping or dimming the display during video playback.

#[cfg(target_os = "linux")]
pub struct Inhibitor {
    child: Option<std::process::Child>,
    last_try: Option<std::time::Instant>,
}

#[cfg(target_os = "linux")]
impl Inhibitor {
    pub fn new() -> Self {
        Inhibitor { child: None, last_try: None }
    }
    pub fn set_active(&mut self, active: bool) {
        if active {
            // Reap a child that exited on its own; a zombie handle
            // previously counted as "inhibit held" forever.
            if let Some(child) = self.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(_)) => self.child = None,
                    Ok(None) => return,
                    Err(_) => self.child = None,
                }
            }
            if self.child.is_none() {
                // Latch spawn failures: retry at most once per 5 s
                // instead of fork+exec every 16 ms tick.
                let due = self.last_try.is_none_or(|t| t.elapsed().as_secs() >= 5);
                if !due {
                    return;
                }
                self.last_try = Some(std::time::Instant::now());
                use std::os::unix::process::CommandExt;
                let parent_pid = std::process::id() as i32;
                // SAFETY (pre_exec): only async-signal-safe calls
                // (prctl/getppid/_exit are direct syscalls via libc).
                unsafe {
                    self.child = std::process::Command::new("systemd-inhibit")
                        .args([
                            "--what=idle:sleep",
                            "--who=Orbit",
                            "--why=Video playback",
                            "sleep",
                            "infinity",
                        ])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .pre_exec(move || {
                            extern "C" {
                                fn prctl(option: i32, arg2: usize) -> i32;
                                fn getppid() -> i32;
                                fn _exit(status: i32) -> !;
                            }
                            // PR_SET_PDEATHSIG=1, SIGTERM=15: when Orbit
                            // dies (even SIGKILL) the kernel signals
                            // systemd-inhibit, releasing the sleep lock.
                            // NOTE: systemd-inhibit's own `sleep` child
                            // is orphaned and survives; only the lock is
                            // released. Accepted/documented residue.
                            prctl(1, 15);
                            // Race: parent may have died before prctl.
                            if getppid() != parent_pid {
                                _exit(1);
                            }
                            Ok(())
                        })
                        .spawn()
                        .ok();
                }
            }
        } else if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Inhibitor {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

#[cfg(target_os = "windows")]
pub struct Inhibitor {
    active: bool,
}

#[cfg(target_os = "windows")]
impl Inhibitor {
    pub fn new() -> Self {
        Inhibitor { active: false }
    }
    pub fn set_active(&mut self, active: bool) {
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
        extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        if self.active != active {
            self.active = active;
            unsafe {
                if active {
                    SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
                } else {
                    SetThreadExecutionState(ES_CONTINUOUS);
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for Inhibitor {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct Inhibitor;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl Inhibitor {
    pub fn new() -> Self {
        Inhibitor
    }
    pub fn set_active(&mut self, _active: bool) {}
}
