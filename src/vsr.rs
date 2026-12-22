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
        fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, new_long: isize) -> isize;
        fn CallWindowProcW(proc: isize, hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize;
        fn PostMessageW(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> i32;
        fn GetWindowRect(hwnd: *mut c_void, rect: *mut Rect) -> i32;
        fn ScreenToClient(hwnd: *mut c_void, point: *mut Point) -> i32;
        fn IsWindow(hwnd: *mut c_void) -> i32;
    }

    #[repr(C)]
    struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
    #[repr(C)]
    struct Point { x: i32, y: i32 }

    const GWLP_WNDPROC: i32 = -4;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_MBUTTONDOWN: u32 = 0x0207;
    const WM_MBUTTONUP: u32 = 0x0208;
    const WM_MOUSEWHEEL: u32 = 0x020A;
    const WM_MOUSEHWHEEL: u32 = 0x020E;

    // Single embedded child at a time: globals are sufficient.
    static OLD_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static PARENT_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    pub static HIDDEN_BY_HOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// Forwards mouse input to the Slint parent (with client-coordinate
    /// translation) so drag/scroll/right-click work over the video, and
    /// hides the child immediately on right-button-down so the context
    /// popup Slint is about to draw is not painted underneath us.
    /// Paint/other messages go to the original STATIC proc (mpv owns it).
    unsafe extern "system" fn child_wnd_proc(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> isize {
        let forward = matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP);
        let wheel = matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
        if forward || wheel {
            let parent = PARENT_HWND.load(std::sync::atomic::Ordering::Relaxed) as *mut c_void;
            if !parent.is_null() && IsWindow(parent) != 0 {
                if msg == WM_RBUTTONDOWN {
                    HIDDEN_BY_HOOK.store(true, std::sync::atomic::Ordering::Relaxed);
                    ShowWindow(hwnd, SW_HIDE);
                }
                let mut l2 = l;
                if forward {
                    // lParam holds child-client coords; translate to
                    // parent-client coords and repack.
                    let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
                    let mut pt = Point { x: rect.left, y: rect.top };
                    if GetWindowRect(hwnd, &mut rect) != 0 {
                        pt.x = rect.left;
                        pt.y = rect.top;
                        if ScreenToClient(parent, &mut pt) != 0 {
                            let cx = (l & 0xFFFF) as i16 as i32;
                            let cy = ((l >> 16) & 0xFFFF) as i16 as i32;
                            let nx = (pt.x + cx) as u16 as u32;
                            let ny = (pt.y + cy) as u16 as u32;
                            l2 = ((ny << 16) | nx) as isize;
                        }
                    }
                }
                // Wheel lParam is screen coords — forward unchanged.
                // PostMessageW avoids re-entrant window mutation/destruction on the child proc stack.
                PostMessageW(parent, msg, w, l2);
                return 0;
            }
        }
        let old = OLD_PROC.load(std::sync::atomic::Ordering::Relaxed);
        if old != 0 {
            CallWindowProcW(old, hwnd, msg, w, l)
        } else {
            0
        }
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
                // Subclass to forward mouse input to the Slint parent
                // (the child otherwise hit-tests first and Slint never
                // sees drag/right-click/scroll over the video).
                PARENT_HWND.store(parent as usize, std::sync::atomic::Ordering::Relaxed);
                let orig = unsafe { GetWindowLongPtrW(hwnd, GWLP_WNDPROC) };
                OLD_PROC.store(orig, std::sync::atomic::Ordering::Release);
                let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, child_wnd_proc as *const () as isize) };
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
                if IsWindow(self.0) != 0 {
                    let old = OLD_PROC.swap(0, std::sync::atomic::Ordering::Relaxed);
                    if old != 0 {
                        SetWindowLongPtrW(self.0, GWLP_WNDPROC, old);
                    }
                    DestroyWindow(self.0);
                }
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
    next_retry: Option<std::time::Instant>,
    fail_count: u32,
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
            next_retry: None,
            fail_count: 0,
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
        if self.next_retry.is_some_and(|t| std::time::Instant::now() < t) {
            return false;
        }
        if renderer_idx == 4 && !crate::hw_detect::detect_cached().rtx_vsr_capable {
            eprintln!("renderer: RTX VSR requires an NVIDIA RTX GPU; falling back to OpenGL");
            self.note_fail();
            return false;
        }
        let Some(parent) = self.parent_hwnd else {
            self.note_fail();
            return false;
        };
        let Some(child) = win32::ChildHwnd::new(parent, rect.0, rect.1, rect.2, rect.3) else {
            eprintln!("renderer: failed to create child HWND");
            self.note_fail();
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
            self.note_fail();
            return false;
        };
        self.next_retry = None;
        self.fail_count = 0;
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

    fn note_fail(&mut self) {
        // Exponential backoff 0.5s → 8s: a persistently failing embedded
        // renderer must not stall the UI thread twice a second forever.
        let shift = self.fail_count.min(4);
        let delay = std::time::Duration::from_millis(500u64 << shift);
        self.next_retry = Some(std::time::Instant::now() + delay);
        self.fail_count = (self.fail_count + 1).min(16);
    }

    pub fn current_path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn stop(&mut self) -> Option<(f64, bool)> {
        let pos = self.player.as_ref().map(|p| (p.number_fast("time-pos"), p.flag("pause")));
        self.player = None;
        self.path = None;
        self.child = None;
        self.visible = false;
        pos
    }

    pub fn renderer_idx(&self) -> i32 { self.renderer_idx }
    pub fn scale(&self) -> &str { &self.scale }
    pub fn note_failure(&mut self) { self.note_fail(); }

    pub fn set_rect(&mut self, rect: (i32, i32, i32, i32)) {
        if self.last_rect != rect {
            self.last_rect = rect;
            if let Some(child) = &self.child {
                child.set_rect(rect.0, rect.1, rect.2, rect.3);
            }
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        if win32::HIDDEN_BY_HOOK.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.visible = false;
        }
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
    pub fn stop(&mut self) -> Option<(f64, bool)> {
        None
    }
    pub fn renderer_idx(&self) -> i32 { 0 }
    pub fn scale(&self) -> &str { "" }
    pub fn note_failure(&mut self) {}
    pub fn set_rect(&mut self, _rect: (i32, i32, i32, i32)) {}
    pub fn set_visible(&mut self, _visible: bool) {}
}
