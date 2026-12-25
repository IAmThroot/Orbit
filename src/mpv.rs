//! Minimal hand-written bindings for the parts of libmpv we use.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr::{null, null_mut};

#[repr(C)] struct Param { kind: c_int, data: *mut c_void }
#[repr(C)] struct GlInit { get: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void, ctx: *mut c_void }
#[repr(C)] struct Fbo { fbo: c_int, w: c_int, h: c_int, format: c_int }
#[repr(C)] struct Event { id: c_int, error: c_int, userdata: u64, data: *mut c_void }

extern "C" {
    fn mpv_create() -> *mut c_void;
    fn mpv_initialize(h: *mut c_void) -> c_int;
    fn mpv_set_option_string(h: *mut c_void, n: *const c_char, v: *const c_char) -> c_int;
    fn mpv_command(h: *mut c_void, args: *const *const c_char) -> c_int;
    fn mpv_get_property(h: *mut c_void, name: *const c_char, format: c_int, data: *mut c_void) -> c_int;
    fn mpv_get_property_string(h: *mut c_void, n: *const c_char) -> *mut c_char;
    fn mpv_free(p: *mut c_void);
    fn mpv_wait_event(h: *mut c_void, timeout: f64) -> *const Event;
    fn mpv_render_context_create(out: *mut *mut c_void, h: *mut c_void, p: *mut Param) -> c_int;
    fn mpv_render_context_render(c: *mut c_void, p: *mut Param) -> c_int;
    fn mpv_render_context_free(c: *mut c_void);
}

type Loader<'a> = &'a dyn Fn(&CStr) -> *const c_void;

unsafe extern "C" fn load(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    // ctx points at a heap-stable Box<&dyn Fn> owned by Mpv (see init_gl).
    let f = &**(ctx as *const Box<&'static dyn Fn(&CStr) -> *const c_void>);
    f(CStr::from_ptr(name)) as *mut c_void
}

pub struct Mpv {
    h: *mut c_void,
    rc: *mut c_void,
    // Boxed fat pointer to the GL proc-address loader. The box gives ctx
    // a stable heap address even if Mpv moves. Slint's loader borrows
    // its renderer and is only guaranteed alive during the rendering
    // setup callback; mpv invokes the loader synchronously during
    // render-context creation (inside init_gl, while that callback is
    // still alive) to load its GL function table — the same assumption
    // every libmpv GL example makes. The 'static transmute only
    // extends the reference stored in the box; see init_gl.
    loader: Option<Box<&'static dyn Fn(&CStr) -> *const c_void>>,
}

impl Mpv {
    pub fn try_new() -> Option<Self> {
        // On Linux (especially Wayland/KDE), libmpv's OpenGL render context
        // lacks a native WL_DISPLAY/X11_DISPLAY handle for zero-copy VAAPI/CUDA
        // interop, so `hwdec=auto-copy` is required for reliable 2K/4K/8K HW decoding.
        let default_hwdec = if cfg!(target_os = "linux") { "auto-copy" } else { "auto" };
        Self::try_with(&[
            ("vo", "libmpv"),
            ("hwdec", default_hwdec),
            ("hwdec-codecs", "all"),
            ("vd-lavc-threads", "0"),
            ("audio-buffer", "0.5"),
            ("video-sync", "audio"),
            ("framedrop", "vo"),
            ("keep-open", "yes"),
            ("disc-menu", "yes"),
            ("volume-max", "200"),
        ])
    }
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::try_new().expect("mpv_create/mpv_initialize failed")
    }
    #[allow(dead_code)]
    pub fn with(options: &[(&str, &str)]) -> Self {
        Self::try_with(options).expect("mpv_create/mpv_initialize failed")
    }
    pub fn try_with(options: &[(&str, &str)]) -> Option<Self> {
        unsafe {
            // libmpv requires the C numeric locale; Rust leaves it as "C".
            let h = mpv_create();
            if h.is_null() {
                eprintln!("mpv: mpv_create failed");
                return None;
            }
            for &(n, v) in options.iter().chain(&[("terminal", "yes"), ("msg-level", "all=warn")]) {
                let (Ok(cn), Ok(cv)) = (CString::new(n), CString::new(v)) else {
                    eprintln!("mpv: skipping option with interior NUL: {n}");
                    continue;
                };
                let r = mpv_set_option_string(h, cn.as_ptr(), cv.as_ptr());
                if r < 0 {
                    eprintln!("mpv: failed to set option {n}={v} (err {r})");
                }
            }
            if mpv_initialize(h) < 0 {
                eprintln!("mpv: mpv_initialize failed");
                extern "C" { fn mpv_terminate_destroy(h: *mut c_void); }
                mpv_terminate_destroy(h);
                return None;
            }
            Some(Mpv { h, rc: null_mut(), loader: None })
        }
    }
    /// Creates the GL render context. Returns false (without panicking)
    /// if creation fails; the caller should skip rendering then.
    pub fn init_gl(&mut self, loader: Loader) -> bool {
        unsafe {
            // A previous context is freed first, before its loader box
            // is replaced (the free may still invoke the loader).
            if !self.rc.is_null() {
                mpv_render_context_free(self.rc);
                self.rc = null_mut();
            }
            // SAFETY: extends the loader reference's lifetime to 'static
            // for storage in the box. Sound only under the documented
            // assumption (struct field comment) that mpv calls the
            // loader synchronously during creation below, while the
            // caller's (Slint's) closure is still alive.
            let loader_static: &'static dyn Fn(&CStr) -> *const c_void = std::mem::transmute(loader);
            self.loader = Some(Box::new(loader_static));
            // ctx points at the Box allocation (stable across Mpv moves).
            let ctx = self.loader.as_ref().unwrap() as *const _ as *mut c_void;
            let mut init = GlInit { get: load, ctx };
            let mut p = [
                Param { kind: 1, data: b"opengl\0".as_ptr() as *mut c_void },
                Param { kind: 2, data: &mut init as *mut _ as *mut c_void },
                Param { kind: 0, data: null_mut() },
            ];
            let r = mpv_render_context_create(&mut self.rc, self.h, p.as_mut_ptr());
            if r < 0 {
                eprintln!("mpv: could not create GL render context: {r}");
                self.rc = null_mut();
                return false;
            }
            true
        }
    }
    /// True once the video renderer exists; loading earlier loses the video.
    pub fn ready(&self) -> bool { !self.rc.is_null() }
    pub fn render(&self, fbo: u32, w: i32, h: i32) {
        if self.rc.is_null() { return; }
        let mut target = Fbo { fbo: fbo as c_int, w, h, format: 0 };
        let mut block: c_int = 0;
        let mut p = [
            Param { kind: 3, data: &mut target as *mut _ as *mut c_void },
            Param { kind: 12, data: &mut block as *mut _ as *mut c_void },
            Param { kind: 0, data: null_mut() },
        ];
        unsafe { mpv_render_context_render(self.rc, p.as_mut_ptr()); }
    }
    pub fn free_gl(&mut self) {
        if !self.rc.is_null() {
            unsafe { mpv_render_context_free(self.rc) };
            self.rc = null_mut();
        }
    }
    pub fn command(&self, args: &[&str]) {
        if args.iter().any(|a| a.contains('\0')) {
            eprintln!("mpv: refusing command with interior NUL: {args:?}");
            return;
        }
        let owned: Vec<CString> = args.iter().filter_map(|a| CString::new(*a).ok()).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|a| a.as_ptr()).collect();
        ptrs.push(null());
        let r = unsafe { mpv_command(self.h, ptrs.as_ptr()) };
        if r < 0 {
            eprintln!("mpv: command {:?} failed (err {r})", args);
        }
    }
    pub fn number(&self, name: &str) -> f64 {
        self.number_fast(name)
    }
    /// Typed DOUBLE get: avoids the STRING alloc + parse of `text()`.
    /// MPV_FORMAT_DOUBLE = 5 (mpv/client.h). Falls back to 0.0.
    pub fn number_fast(&self, name: &str) -> f64 {
        let name = match CString::new(name) {
            Ok(n) => n,
            Err(_) => return 0.0,
        };
        let mut v: f64 = 0.0;
        let r = unsafe { mpv_get_property(self.h, name.as_ptr(), 5, &mut v as *mut f64 as *mut c_void) };
        if r < 0 { 0.0 } else { v }
    }
    /// Typed FLAG get (MPV_FORMAT_FLAG = 3). Falls back to false.
    pub fn flag(&self, name: &str) -> bool {
        let name = match CString::new(name) {
            Ok(n) => n,
            Err(_) => return false,
        };
        let mut v: c_int = 0;
        let r = unsafe { mpv_get_property(self.h, name.as_ptr(), 3, &mut v as *mut c_int as *mut c_void) };
        r >= 0 && v != 0
    }
    pub fn text(&self, name: &str) -> String {
        let name = CString::new(name).unwrap();
        unsafe {
            let s = mpv_get_property_string(self.h, name.as_ptr());
            if s.is_null() { return String::new(); }
            let v = CStr::from_ptr(s).to_string_lossy().into_owned();
            mpv_free(s as *mut c_void);
            v
        }
    }
    /// Drains events so mpv's queue never fills. Returns true if a file ended with an error.
    pub fn poll(&self) -> bool {
        let mut errored = false;
        let mut budget = 1024;
        unsafe {
            loop {
                if budget == 0 {
                    break;
                }
                budget -= 1;
                let ev_ptr = mpv_wait_event(self.h, 0.0);
                // libmpv returns an MPV_EVENT_NONE event (not NULL) on
                // timeout for a valid handle; check anyway.
                if ev_ptr.is_null() {
                    break;
                }
                let ev = &*ev_ptr;
                if ev.id == 0 {
                    break;
                }
                // MPV_EVENT_END_FILE == 7; mpv_event_end_file { reason: c_int, error: c_int, ... }
                // MPV_END_FILE_REASON_ERROR == 4
                if ev.id == 7 && !ev.data.is_null() {
                    let reason = *(ev.data as *const c_int);
                    let err = *((ev.data as *const c_int).add(1));
                    if reason == 4 || err < 0 {
                        errored = true;
                    }
                }
            }
        }
        errored
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        extern "C" { fn mpv_terminate_destroy(h: *mut c_void); }
        unsafe {
            // Order matters: free the render context (may invoke the GL
            // loader) BEFORE terminating, and drop the loader box after
            // (struct fields drop after this body returns). Previously
            // a live rc leaked the whole handle.
            if !self.rc.is_null() {
                mpv_render_context_free(self.rc);
                self.rc = null_mut();
            }
            if !self.h.is_null() {
                mpv_terminate_destroy(self.h);
                self.h = null_mut();
            }
        }
    }
}
