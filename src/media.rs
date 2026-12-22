//! OS media keys and now-playing info (Linux MPRIS and Windows SMTC via souvlaki).
use std::sync::mpsc::Receiver;

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub struct Controls {
    inner: Option<souvlaki::MediaControls>,
    pub events: Receiver<&'static str>,
    tx: std::sync::mpsc::Sender<&'static str>,
    last: (String, bool),
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Controls {
    pub fn new(hwnd: Option<*mut std::ffi::c_void>) -> Self {
        let (tx, events) = std::sync::mpsc::channel();
        let mut me = Controls {
            inner: None,
            events,
            tx,
            last: Default::default(),
        };
        #[cfg(target_os = "linux")]
        me.init(hwnd);
        #[cfg(target_os = "windows")]
        if hwnd.is_some() {
            me.init(hwnd);
        }
        me
    }

    pub fn ready(&self) -> bool {
        self.inner.is_some()
    }

    pub fn attach_hwnd(&mut self, hwnd: Option<*mut std::ffi::c_void>) {
        #[cfg(target_os = "windows")]
        if hwnd.is_none() {
            return;
        }
        if self.inner.is_none() {
            self.init(hwnd);
        }
    }

    fn init(&mut self, hwnd: Option<*mut std::ffi::c_void>) {
        use souvlaki::{MediaControlEvent as E, MediaControls, PlatformConfig};
        let mut inner = MediaControls::new(PlatformConfig {
            dbus_name: "orbit",
            display_name: "Orbit",
            hwnd,
        })
        .ok();
        let tx = self.tx.clone();
        if let Some(c) = &mut inner {
            let _ = c.attach(move |event| {
                let action = match event {
                    E::Play => "set pause no",
                    E::Pause | E::Stop => "set pause yes",
                    E::Toggle => "cycle pause",
                    E::Next => "next",
                    E::Previous => "previous",
                    _ => return,
                };
                let _ = tx.send(action);
            });
        }
        self.inner = inner;
    }

    pub fn update(&mut self, title: &str, paused: bool) {
        use souvlaki::{MediaMetadata, MediaPlayback};
        if self.last.0 == title && self.last.1 == paused {
            return;
        }
        self.last = (title.into(), paused);
        let Some(c) = &mut self.inner else { return };
        let _ = c.set_metadata(MediaMetadata {
            title: Some(title),
            ..Default::default()
        });
        let _ = c.set_playback(if paused {
            MediaPlayback::Paused { progress: None }
        } else {
            MediaPlayback::Playing { progress: None }
        });
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct Controls {
    pub events: Receiver<&'static str>,
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl Controls {
    pub fn new(_hwnd: Option<*mut std::ffi::c_void>) -> Self {
        Controls {
            events: std::sync::mpsc::channel().1,
        }
    }
    pub fn ready(&self) -> bool {
        true
    }
    pub fn attach_hwnd(&mut self, _hwnd: Option<*mut std::ffi::c_void>) {}
    pub fn update(&mut self, _title: &str, _paused: bool) {}
}
