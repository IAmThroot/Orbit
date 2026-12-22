//! Embedded D3D11 child mpv for in-player NVIDIA RTX Video Super Resolution (Windows).
//!
//! When RTX VSR is enabled for flat video on Windows, Orbit hosts an mpv instance
//! configured with `vo=gpu-next`, `gpu-api=d3d11`, `hwdec=d3d11va`, and
//! `vf=d3d11vpp=scale=<scale>:scaling-mode=nvidia` inside a native child HWND
//! aligned over the Slint video viewport. On VR projections or non-Windows platforms,
//! playback stays on the OpenGL shader path.

use crate::mpv::Mpv;

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;

    extern "system" {
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: *mut c_void,
            menu: *mut c_void,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> *mut c_void;
        fn MoveWindow(hwnd: *mut c_void, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
        fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
        fn DestroyWindow(hwnd: *mut c_void) -> i32;
    }

    pub struct ChildHwnd(pub *mut c_void);

    impl ChildHwnd {
        pub fn new(parent: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title: Vec<u16> = "OrbitVSR\0".encode_utf16().collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                    x,
                    y,
                    w.max(1),
                    h.max(1),
                    parent,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if hwnd.is_null() {
                None
            } else {
                Some(ChildHwnd(hwnd))
            }
        }

        pub fn set_rect(&self, x: i32, y: i32, w: i32, h: i32) {
            unsafe {
                MoveWindow(self.0, x, y, w.max(1), h.max(1), 1);
            }
        }

        pub fn set_visible(&self, visible: bool) {
            unsafe {
                ShowWindow(self.0, if visible { SW_SHOW } else { SW_HIDE });
            }
        }
    }

    impl Drop for ChildHwnd {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub struct Vsr {
    parent_hwnd: Option<*mut std::ffi::c_void>,
    child: Option<win32::ChildHwnd>,
    player: Option<Mpv>,
    renderer_idx: i32,
    scale: String,
    visible: bool,
    last_rect: (i32, i32, i32, i32),
    last_fail: Option<std::time::Instant>,
    path: Option<String>,
}

#[cfg(target_os = "windows")]
impl Vsr {
    pub fn new(parent_hwnd: Option<*mut std::ffi::c_void>) -> Self {
        Vsr {
            parent_hwnd,
            child: None,
            player: None,
            renderer_idx: 0,
            scale: "2".into(),
            visible: false,
            last_rect: (0, 0, 0, 0),
            last_fail: None,
            path: None,
        }
    }

    pub fn set_parent_hwnd(&mut self, hwnd: *mut std::ffi::c_void) {
        self.parent_hwnd = Some(hwnd);
    }

    pub fn active(&self) -> bool {
        self.player.is_some()
    }

    pub fn player(&self) -> Option<&Mpv> {
        self.player.as_ref()
    }

    pub fn start(&mut self, path: &str, start_pos: f64, paused: bool, renderer_idx: i32, scale: &str, rect: (i32, i32, i32, i32)) -> bool {
        if self.player.is_some() && self.renderer_idx == renderer_idx && self.scale == scale && self.path.as_deref() == Some(path) {
            self.set_rect(rect);
            self.set_visible(true);
            return true;
        }
        self.stop();
        // Backoff: callers retry start() every UI tick; without this a
        // persistently failing start spins queries + log spam at 62 Hz.
        if self.last_fail.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500)) {
            return false;
        }
        let Some(parent) = self.parent_hwnd else {
            self.last_fail = Some(std::time::Instant::now());
            return false;
        };
        let Some(child) = win32::ChildHwnd::new(parent, rect.0, rect.1, rect.2, rect.3) else {
            eprintln!("renderer: failed to create child HWND");
            self.last_fail = Some(std::time::Instant::now());
            return false;
        };
        let wid = (child.0 as isize).to_string();
        let mpv_opt = match renderer_idx {
            1 => Mpv::try_with(&[
                ("wid", &wid),
                ("vo", "gpu-next"),
                ("gpu-api", "opengl"),
                ("hwdec", "auto"),
                ("keep-open", "yes"),
                ("disc-menu", "no"),
            ]),
            2 => Mpv::try_with(&[
                ("wid", &wid),
                ("vo", "gpu-next"),
                ("gpu-api", "vulkan"),
                ("hwdec", "auto"),
                ("keep-open", "yes"),
                ("disc-menu", "no"),
            ]),
            3 => {
                let vf = format!("d3d11vpp=scale={scale}");
                Mpv::try_with(&[
                    ("wid", &wid),
                    ("vo", "gpu-next"),
                    ("gpu-api", "d3d11"),
                    ("hwdec", "d3d11va"),
                    ("vf", &vf),
                    ("keep-open", "yes"),
                    ("disc-menu", "no"),
                ])
            }
            _ => {
                let vf = format!("d3d11vpp=scale={scale}:scaling-mode=nvidia");
                Mpv::try_with(&[
                    ("wid", &wid),
                    ("vo", "gpu-next"),
                    ("gpu-api", "d3d11"),
                    ("hwdec", "d3d11va"),
                    ("vf", &vf),
                    ("keep-open", "yes"),
                    ("disc-menu", "no"),
                ])
            }
        };
        let Some(mpv) = mpv_opt else {
            eprintln!("renderer: mpv creation failed");
            self.last_fail = Some(std::time::Instant::now());
            return false;
        };
        self.last_fail = None;
        if start_pos > 0.5 {
            mpv.command(&["set", "start", &format!("{start_pos:.3}")]);
        }
        mpv.command(&["loadfile", path]);
        mpv.command(&["set", "pause", if paused { "yes" } else { "no" }]);
        self.renderer_idx = renderer_idx;
        self.scale = scale.to_string();
        self.last_rect = rect;
        self.visible = true;
        self.path = Some(path.to_string());
        self.child = Some(child);
        self.player = Some(mpv);
        true
    }

    pub fn current_path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn stop(&mut self) -> Option<f64> {
        let pos = self.player.as_ref().map(|p| p.number("time-pos"));
        self.player = None;
        self.path = None;
        self.child = None;
        self.visible = false;
        pos
    }

    pub fn set_rect(&mut self, rect: (i32, i32, i32, i32)) {
        if self.last_rect != rect {
            self.last_rect = rect;
            if let Some(child) = &self.child {
                child.set_rect(rect.0, rect.1, rect.2, rect.3);
            }
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            if let Some(child) = &self.child {
                child.set_visible(visible);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub struct Vsr;

#[cfg(not(target_os = "windows"))]
impl Vsr {
    pub fn new(_parent_hwnd: Option<*mut std::ffi::c_void>) -> Self {
        Vsr
    }
    pub fn set_parent_hwnd(&mut self, _hwnd: *mut std::ffi::c_void) {}
    pub fn active(&self) -> bool {
        false
    }
    pub fn player(&self) -> Option<&Mpv> {
        None
    }
    pub fn start(&mut self, _path: &str, _start_pos: f64, _paused: bool, _renderer_idx: i32, _scale: &str, _rect: (i32, i32, i32, i32)) -> bool {
        false
    }
    pub fn current_path(&self) -> Option<&str> {
        None
    }
    pub fn stop(&mut self) -> Option<f64> {
        None
    }
    pub fn set_rect(&mut self, _rect: (i32, i32, i32, i32)) {}
    pub fn set_visible(&mut self, _visible: bool) {}
}
