//! Lightweight single-instance IPC over loopback TCP.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

const ADDR: &str = "127.0.0.1:49321";

/// If another Orbit instance is already running, forwards `arg` to it and returns `None`.
/// Otherwise starts listening for future instances and returns the receiver.
pub fn init(arg: Option<&str>) -> Option<Receiver<String>> {
    match TcpListener::bind(ADDR) {
        Ok(listener) => {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                for incoming in listener.incoming() {
                    let stream = match incoming {
                        Ok(s) => s,
                        Err(e) => {
                            eprintln!("instance: accept error: {e}");
                            std::thread::sleep(Duration::from_millis(50));
                            continue;
                        }
                    };
                    // A silent connection must not wedge forwarding for
                    // everyone: bound the wait and the line length.
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    let read = reader.by_ref().take(64 * 1024).read_line(&mut line);
                    match read {
                        // Only forward complete, newline-terminated lines.
                        Ok(_) if line.ends_with('\n') => {
                            let path = line.trim().to_string();
                            if !path.is_empty() {
                                let _ = tx.send(path);
                            }
                        }
                        _ => {}
                    }
                }
            });
            Some(rx)
        }
        Err(_) => {
            if let Some(path) = arg {
                if let Ok(mut s) = TcpStream::connect_timeout(
                    &ADDR.parse().unwrap(),
                    Duration::from_millis(300),
                ) {
                    let _ = writeln!(s, "{path}");
                    return None;
                }
            }
            // Port occupied by something else or no arg; allow standalone run.
            Some(mpsc::channel().1)
        }
    }
}
