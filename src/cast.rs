//! Small DLNA sender: SSDP discovery, AVTransport control, one-file HTTP server.
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const SERVICE: &str = "urn:schemas-upnp-org:service:AVTransport:1";
static SERVER_STOP: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
static LIVE_STREAMS: Mutex<Vec<(SocketAddr, TcpStream)>> = Mutex::new(Vec::new());
static CONN_COUNT: AtomicUsize = AtomicUsize::new(0);
static CONN_CVAR: Condvar = Condvar::new();
const MAX_CONNECTIONS: usize = 8;
static DISCOVERING: AtomicBool = AtomicBool::new(false);

/// True while a discovery scan is running (single-flight guard).
pub fn discovering() -> bool {
    DISCOVERING.load(Ordering::Relaxed)
}

struct DiscoverGuard;
impl Drop for DiscoverGuard {
    fn drop(&mut self) {
        DISCOVERING.store(false, Ordering::Relaxed);
    }
}

fn stop_server() {
    if let Ok(mut guard) = SERVER_STOP.lock() {
        if let Some(flag) = guard.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
    if let Ok(mut live) = LIVE_STREAMS.lock() {
        for (_, s) in live.drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

#[derive(Clone)]
pub struct Device { pub name: String, host: String, control: String }

/// ASCII case-insensitive byte search. Never transfers indices between
/// differently-encoded copies (the old `to_lowercase()` approach could
/// panic or slice wrongly on characters like 'İ' whose lowercase form
/// changes byte length). Returned positions are at ASCII delimiters in
/// `s`, i.e. valid char boundaries.
fn find_ci(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
}

fn between_ci<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let start = find_ci(s.as_bytes(), a.as_bytes())? + a.len();
    let end = find_ci(&s.as_bytes()[start..], b.as_bytes())? + start;
    Some(&s[start..end])
}

fn http(host: &str, request: String) -> std::io::Result<String> {
    use std::io::ErrorKind;
    let deadline = Instant::now() + Duration::from_secs(5);
    let addrs: Vec<SocketAddr> = host.to_socket_addrs()?.collect();
    let mut last_err: Option<std::io::Error> = None;
    let mut stream = None;
    for addr in &addrs {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(addr, remaining.min(Duration::from_secs(3))) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let mut s = stream.ok_or_else(|| last_err.unwrap_or_else(|| std::io::Error::other("no address")))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    s.set_read_timeout(Some(Duration::from_secs(1)))?;
    s.write_all(request.as_bytes())?;
    let mut out: Vec<u8> = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > 256 * 1024 {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if Instant::now() >= deadline {
                    return Err(e);
                }
                // Idle so far but overall deadline not reached: keep
                // waiting (a trickling peer is still bounded by it).
            }
            Err(e) => return Err(e),
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn describe(url: &str) -> Option<Device> {
    let lower = url.to_lowercase();
    let rest = if lower.starts_with("http://") { &url[7..] } else { return None };
    let (host, path) = rest.split_once('/')?;
    let xml = http(host, format!("GET /{path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: Orbit/0.1 UPnP/1.0\r\n\r\n")).ok()?;
    let service = xml.split_once(SERVICE).map(|x| x.1).unwrap_or_else(|| {
        match find_ci(xml.as_bytes(), SERVICE.as_bytes()) {
            Some(pos) => &xml[pos + SERVICE.len()..],
            None => "",
        }
    });
    if service.is_empty() { return None; }
    let raw_control = between_ci(service, "<controlURL>", "</controlURL>")?.trim();
    let control = if raw_control.to_lowercase().starts_with("http://") {
        let ctrl_rest = &raw_control[7..];
        let (_, ctrl_path) = ctrl_rest.split_once('/')?;
        format!("/{ctrl_path}")
    } else if raw_control.starts_with('/') {
        raw_control.to_string()
    } else {
        let base_dir = path.rsplit_once('/').map_or("", |(d, _)| d);
        if base_dir.is_empty() {
            format!("/{raw_control}")
        } else {
            format!("/{base_dir}/{raw_control}")
        }
    };
    let name = between_ci(&xml, "<friendlyName>", "</friendlyName>").unwrap_or(host).trim();
    eprintln!("cast: discovered UPnP renderer '{}' at {host}{control}", name);
    Some(Device { name: name.into(), host: host.into(), control })
}

/// Blocks for about three seconds; call from a thread.
pub fn discover() -> Vec<Device> {
    if DISCOVERING.swap(true, Ordering::Relaxed) {
        return Vec::new();
    }
    let _guard = DiscoverGuard;
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        eprintln!("cast: failed to bind UDP socket for SSDP discovery");
        return Vec::new();
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(300)));
    let _ = socket.set_multicast_ttl_v4(4);
    let _ = socket.set_broadcast(true);
    let targets = [
        SERVICE,
        "urn:schemas-upnp-org:device:MediaRenderer:1",
        "ssdp:all",
    ];
    eprintln!("cast: starting UPnP/DLNA SSDP discovery on 239.255.255.250:1900");
    // Send two discovery bursts because UDP multicast packets can drop on Wi-Fi / Linux bridges.
    for burst in 0..2 {
        for st in targets {
            let search = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n"
            );
            let _ = socket.send_to(search.as_bytes(), "239.255.255.250:1900");
        }
        if burst == 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    let (start, mut urls, mut buf) = (Instant::now(), Vec::new(), [0u8; 4096]);
    while start.elapsed() < Duration::from_secs(3) {
        let Ok((n, _)) = socket.recv_from(&mut buf) else { continue };
        let reply = String::from_utf8_lossy(&buf[..n]);
        let url = reply.lines().find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case("location"))
                .map(|(_, v)| v.trim().to_string())
        });
        if let Some(url) = url {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    eprintln!("cast: {} SSDP location(s) responded", urls.len());
    if urls.is_empty() && cfg!(target_os = "linux") {
        eprintln!("cast: tip - check firewall rules for UDP port 1900 / incoming SSDP replies on your LAN interface");
    }
    // Bound the whole describe phase, not just each request.
    let describe_start = Instant::now();
    let mut devices = Vec::new();
    for u in &urls {
        if describe_start.elapsed() > Duration::from_secs(10) {
            break;
        }
        if let Some(d) = describe(u) {
            devices.push(d);
        }
    }
    devices
}

fn soap(d: &Device, action: &str, args: &str) -> std::io::Result<()> {
    let body = format!("<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{SERVICE}\"><InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>");
    let reply = http(&d.host, format!("POST {} HTTP/1.0\r\nHost: {}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nSOAPACTION: \"{SERVICE}#{action}\"\r\nContent-Length: {}\r\n\r\n{body}", d.control, d.host, body.len()))?;
    if reply.lines().next().is_some_and(|l| l.contains(" 200")) { Ok(()) }
    else { Err(std::io::Error::other(format!("{action} refused: {reply}"))) }
}

fn serve(mut stream: TcpStream, path: &str, mime: &str) -> std::io::Result<()> {
    // Header phase: short idle timeout + capped header read.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut lines = BufReader::new(stream.try_clone()?).take(16 * 1024).lines();
    let first = lines.next().unwrap_or(Ok(String::new()))?;
    if !first.contains("/orbit-media") { return stream.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n"); }
    let mut range = None;
    for (i, line) in lines.enumerate() {
        if i >= 64 { break; }
        let line = line?.to_lowercase();
        if line.is_empty() { break; }
        if let Some((a, b)) = line.strip_prefix("range: bytes=").and_then(|r| r.split_once('-')) {
            range = Some((a.parse::<u64>().unwrap_or(0), b.parse::<u64>().ok()));
        }
    }
    // Body phase: generous idle timeouts so slow receivers aren't aborted.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let (from, to) = range.map_or((0, size.saturating_sub(1)), |(a, b)| (a, b.unwrap_or(u64::MAX).min(size.saturating_sub(1))));
    let length = (to + 1).saturating_sub(from);
    let status = if range.is_some() { format!("206 Partial Content\r\nContent-Range: bytes {from}-{to}/{size}") } else { "200 OK".into() };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\ntransferMode.dlna.org: Streaming\r\ncontentFeatures.dlna.org: DLNA.ORG_OP=01\r\nConnection: close\r\n\r\n")?;
    if first.starts_with("HEAD") { return Ok(()); }
    file.seek(SeekFrom::Start(from))?;
    std::io::copy(&mut file.take(length), &mut stream)?;
    Ok(())
}

pub fn cast(d: &Device, path: String) -> std::io::Result<()> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let mime = match ext.as_str() { "mkv" => "video/x-matroska", "webm" => "video/webm", "mp3" => "audio/mpeg", _ => "video/mp4" };
    // Stop any previous local media server before starting a new cast.
    stop_server();
    // Web links go to the TV as they are; local files are served from here.
    let url = if path.starts_with("http") { path.clone() } else {
        let probe = UdpSocket::bind("0.0.0.0:0")?;
        probe.connect(d.host.as_str())?;
        let ip = probe.local_addr()?.ip();
        let listener = TcpListener::bind("0.0.0.0:0")?;
        listener.set_nonblocking(true)?;
        let url = format!("http://{ip}:{}/orbit-media.{ext}", listener.local_addr()?.port());
        let stopped = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = SERVER_STOP.lock() {
            *guard = Some(stopped.clone());
        }
        std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if CONN_COUNT.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                            drop(stream);
                            continue;
                        }
                        CONN_COUNT.fetch_add(1, Ordering::Relaxed);
                        if let Ok(peer) = stream.peer_addr() {
                            if let Ok(clone) = stream.try_clone() {
                                if let Ok(mut live) = LIVE_STREAMS.lock() {
                                    live.push((peer, clone));
                                }
                            }
                        }
                        let path = path.clone();
                        let peer = stream.peer_addr().ok();
                        std::thread::spawn(move || {
                            let _ = serve(stream, &path, mime);
                            if let Ok(mut live) = LIVE_STREAMS.lock() {
                                if let Some(p) = peer {
                                    live.retain(|(a, _)| *a != p);
                                }
                            }
                            CONN_COUNT.fetch_sub(1, Ordering::Relaxed);
                            CONN_CVAR.notify_all();
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => break,
                }
            }
        });
        url
    };
    let url = url.replace('&', "&amp;");
    let inner = url.replace("&amp;", "&amp;amp;");
    let didl = format!("&lt;DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"&gt;&lt;item id=\"0\" parentID=\"-1\" restricted=\"1\"&gt;&lt;dc:title&gt;Orbit&lt;/dc:title&gt;&lt;upnp:class&gt;object.item.videoItem&lt;/upnp:class&gt;&lt;res protocolInfo=\"http-get:*:{mime}:*\"&gt;{inner}&lt;/res&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;");
    let _ = soap(d, "Stop", "");
    let result = soap(d, "SetAVTransportURI", &format!("<CurrentURI>{url}</CurrentURI><CurrentURIMetaData>{didl}</CurrentURIMetaData>"))
        .and_then(|_| soap(d, "Play", "<Speed>1</Speed>"));
    if result.is_err() {
        // Don't leave the local file server running after a failed cast.
        stop_server();
    }
    result
}

pub fn stop(d: &Device) -> std::io::Result<()> {
    stop_server();
    soap(d, "Stop", "")
}

pub fn pause(d: &Device) -> std::io::Result<()> { soap(d, "Pause", "") }
pub fn resume(d: &Device) -> std::io::Result<()> { soap(d, "Play", "<Speed>1</Speed>") }
pub fn seek(d: &Device, time: &str) -> std::io::Result<()> {
    soap(d, "Seek", &format!("<Unit>REL_TIME</Unit><Target>{time}</Target>"))
}

#[cfg(test)]
mod tests {
    use super::between_ci;

    #[test]
    fn between_ci_survives_multibyte_lowercase_expansion() {
        // 'İ' (U+0130) lowercases to two chars; placing it before the
        // delimiters broke the old index-transfer implementation.
        let s = "İ<FriendlyName>Living Room TV</friendlyname>tail";
        assert_eq!(between_ci(s, "<friendlyName>", "</friendlyName>"), Some("Living Room TV"));
        let s2 = "café <controlURL>http://x/y</controlURL>";
        assert_eq!(between_ci(s2, "<controlURL>", "</controlURL>"), Some("http://x/y"));
        assert_eq!(between_ci("no tags here", "<a>", "</a>"), None);
    }
}
