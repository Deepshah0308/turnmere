//! Lets a browser in the same Wi-Fi add songs to the phone and delete them. Only runs while it is switched on, and needs the code from the phone's screen.
use crate::library;
use std::{fs, io::{self, BufRead, BufReader, Read, Write}, net::{TcpListener, TcpStream, UdpSocket}, path::{Component, Path, PathBuf},
    sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Arc, Mutex}, time::Duration};

pub const PORT: u16 = 8080;
/// Stays free: without it the phone could not save its settings any more, or would run out of memory.
pub const SPARE: u64 = 64 << 20;
const PAGE: &str = include_str!("share.html");

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Space { pub total: u64, pub free: u64,
    /// on the phone's storage, and not only in its memory
    pub lasting: bool }

pub fn space(folder: &Path) -> Space {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else { return Space::default() };
    // Safe: both calls only fill in the plain struct they are given, and it is used only when they say so
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        let mut kind: libc::statfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 || libc::statfs(path.as_ptr(), &mut kind) != 0 { return Space::default() }
        let memory = kind.f_type as i64 == libc::TMPFS_MAGIC as i64;
        Space { total: s.f_blocks as u64 * s.f_frsize as u64, free: s.f_bavail as u64 * s.f_frsize as u64, lasting: !memory }
    }
}

pub fn size(bytes: u64) -> String { if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9) } else { format!("{} MB", bytes.div_ceil(1_000_000)) } }

/// The phone's own address in the Wi-Fi. Nothing is sent for this: it only asks which way out would be taken.
pub fn address() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| ip.to_string())
}

/// Six digits nobody can guess ahead.
pub fn code() -> io::Result<String> {
    let mut b = [0; 4];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(format!("{:06}", u32::from_le_bytes(b) % 1_000_000))
}

fn decode(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        if b[i] == b'%' { out.push(u8::from_str_radix(std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?, 16).ok()?); i += 3 }
        else { out.push(b[i]); i += 1 }
    }
    String::from_utf8(out).ok()
}

/// The place for an upload, like "Album/01 Song.mp3". Never outside the music folder, never a hidden file, only songs and album pictures.
fn place(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(name);
    let parts: Vec<_> = path.components().collect();
    let fine = |c: &Component| matches!(c, Component::Normal(n) if n.to_str().is_some_and(|n| !n.starts_with('.') && n.len() <= 200 && !n.chars().any(|c| c.is_control() || c == '\\')));
    let file = path.file_name()?.to_str()?.to_lowercase();
    let wanted = library::is_song(&path) || ["cover.jpg", "cover.png", "folder.jpg"].contains(&file.as_str());
    (wanted && (1..=4).contains(&parts.len()) && parts.iter().all(fine)).then_some(path)
}

struct Share { music: PathBuf, code: String, on: Arc<AtomicBool>, wrong: Mutex<()>, count: AtomicUsize }

fn answer(to: &mut TcpStream, status: &str, kind: &str, body: &str) -> io::Result<()> {
    write!(to, "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; img-src data:\r\n\r\n{body}", body.len())
}

impl Share {
    fn save(&self, path: &Path, size: u64, from: &mut impl Read) -> Result<(), &'static str> {
        if size == 0 { return Err("This file is empty") }
        if space(&self.music).free < size.saturating_add(SPARE) { return Err("Not enough room on the phone") }
        let to = self.music.join(path);
        if to.exists() { return Err("Already on the phone") }
        let trouble = |e: io::Error| { eprintln!("cannot save a song: {e}"); "The phone could not save it" };
        fs::create_dir_all(to.parent().unwrap()).map_err(trouble)?;
        // hidden until it is complete, so half a song never shows up
        let part = self.music.join(format!(".upload-{}", self.count.fetch_add(1, Ordering::SeqCst)));
        let done = (|| {
            let mut file = fs::File::create(&part)?;
            let got = io::copy(&mut from.take(size), &mut file)?;
            if got != size || !self.on.load(Ordering::SeqCst) { return Err(io::ErrorKind::UnexpectedEof.into()) }
            file.sync_all()?;
            fs::rename(&part, &to)
        })();
        if done.is_err() { let _ = fs::remove_file(&part); }
        done.map_err(trouble)
    }

    fn list(&self) -> String {
        let room = space(&self.music);
        let songs: Vec<_> = library::listing(&self.music).into_iter().filter_map(|(p, size, _)| Some(serde_json::json!({ "name": p.strip_prefix(&self.music).ok()?.to_str()?, "size": size }))).collect();
        serde_json::json!({ "total": room.total, "free": room.free.saturating_sub(SPARE), "lasting": room.lasting, "songs": songs }).to_string()
    }

    fn delete(&self, name: &str) -> bool {
        let wanted = self.music.join(name);
        // only what the list shows, whatever the name looks like
        let Some((path, ..)) = library::listing(&self.music).into_iter().find(|(p, ..)| *p == wanted) else { return false };
        let gone = fs::remove_file(&path).is_ok();
        // an album folder without songs goes too; fails when something is left in it
        if let Some(dir) = path.parent().filter(|d| *d != self.music) { let _ = fs::remove_dir(dir); }
        gone
    }

    fn talk(&self, stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        stream.set_write_timeout(Some(Duration::from_secs(20)))?;
        let (mut to, mut from) = (stream.try_clone()?, BufReader::with_capacity(64 << 10, stream));
        let (mut head, mut lines) = ((&mut from).take(16 << 10), vec![]);
        loop {
            let mut line = String::new();
            if head.read_line(&mut line)? == 0 { return Ok(()) }
            let line = line.trim_end();
            if line.is_empty() { break }
            lines.push(line.to_string());
        }
        let field = |name: &str| lines.iter().skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
        let mut first = lines.first().map_or("", |l| l).split(' ');
        let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
        if (method, target) == ("GET", "/") { return answer(&mut to, "200 OK", "text/html", PAGE) }
        // a browser sends this header only from this very page, so other websites cannot use the phone either
        if field("X-Code") != Some(&self.code) {
            // one wrong code each second, however many ask at once
            let _wait = self.wrong.lock();
            std::thread::sleep(Duration::from_secs(1));
            return answer(&mut to, "403 Forbidden", "text/plain", "Wrong code");
        }
        let name = target.strip_prefix("/songs/").and_then(decode);
        match (method, name) {
            ("GET", None) if target == "/songs" => answer(&mut to, "200 OK", "application/json", &self.list()),
            ("PUT", Some(name)) => {
                let result = match (place(&name), field("Content-Length").and_then(|n| n.parse().ok())) {
                    (Some(path), Some(size)) => self.save(&path, size, &mut from),
                    _ => Err("Not a kind of file the phone plays"),
                };
                match result { Ok(()) => answer(&mut to, "201 Created", "text/plain", "Saved"), Err(why) => answer(&mut to, "409 Conflict", "text/plain", why) }
            }
            ("DELETE", Some(name)) => if self.delete(&name) { answer(&mut to, "200 OK", "text/plain", "Deleted") } else { answer(&mut to, "404 Not Found", "text/plain", "Not on the phone") },
            _ => answer(&mut to, "404 Not Found", "text/plain", "Nothing here"),
        }
    }
}

/// Runs until `on` turns false.
pub fn run(listener: TcpListener, music: PathBuf, code: String, on: Arc<AtomicBool>) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    // left behind when the phone stopped during an upload
    for e in fs::read_dir(&music)?.flatten() { if e.file_name().to_string_lossy().starts_with(".upload-") { let _ = fs::remove_file(e.path()); } }
    std::thread::spawn(move || {
        let share = Arc::new(Share { music, code, on: on.clone(), wrong: Mutex::new(()), count: AtomicUsize::new(0) });
        let busy = Arc::new(());
        while on.load(Ordering::SeqCst) {
            match listener.accept() {
                // the phone is small: more than this at once are turned away
                Ok((stream, _)) if Arc::strong_count(&busy) <= 8 => {
                    let (share, one) = (share.clone(), busy.clone());
                    std::thread::spawn(move || { let _one = one; let _ = stream.set_nonblocking(false).and_then(|_| share.talk(stream)); });
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_the_folder() {
        for good in ["a.mp3", "An album/01 Sång.FLAC", "a/b/c/d.ogg", "x/cover.jpg"] { assert!(place(good).is_some(), "{good}") }
        for bad in ["", "../a.mp3", "a/../../b.mp3", "/etc/a.mp3", ".hidden.mp3", "a/.b/c.mp3", "a.exe", "passwd", "a/b/c/d/e.mp3", "a\n.mp3", "..", "a\\b.mp3", ".turnmere"] { assert!(place(bad).is_none(), "{bad}") }
        assert_eq!(decode("a%20b%2Fc").as_deref(), Some("a b/c"));
        for bad in ["%", "%2", "%zz", "%ff"] { assert_eq!(decode(bad), None) }
    }

    /// To look at the page in a browser: cargo test serves_a_minute -- --ignored, then http://127.0.0.1:8080 with the code 123456
    #[test]
    #[ignore]
    fn serves_a_minute() {
        let music = std::env::temp_dir().join("turnmere-share-look");
        fs::create_dir_all(&music).unwrap();
        let on = Arc::new(AtomicBool::new(true));
        run(TcpListener::bind(("127.0.0.1", PORT)).unwrap(), music, "123456".into(), on).unwrap();
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn takes_lists_and_deletes_songs() {
        let music = std::env::temp_dir().join(format!("turnmere-share-{}", std::process::id()));
        fs::create_dir_all(&music).unwrap();
        fs::write(music.join(".turnmere"), "secret").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, on) = (listener.local_addr().unwrap(), Arc::new(AtomicBool::new(true)));
        run(listener, music.clone(), "123456".into(), on.clone()).unwrap();
        let ask = |head: &str, body: &str| {
            let mut s = TcpStream::connect(at).unwrap();
            write!(s, "{head}\r\n\r\n{body}").unwrap();
            s.shutdown(std::net::Shutdown::Write).unwrap();
            let mut text = String::new();
            let _ = s.read_to_string(&mut text);
            text
        };
        assert!(ask("GET / HTTP/1.1", "").contains("<!DOCTYPE html>"));
        assert!(ask("GET /songs HTTP/1.1", "").starts_with("HTTP/1.1 403"));
        assert!(ask("PUT /songs/a.mp3 HTTP/1.1\r\nX-Code: 000000\r\nContent-Length: 4", "song").starts_with("HTTP/1.1 403"));
        let code = "X-Code: 123456";
        assert!(ask(&format!("PUT /songs/An%20album/a.mp3 HTTP/1.1\r\nx-code: 123456\r\nContent-Length: 4"), "song").starts_with("HTTP/1.1 201"));
        assert_eq!(fs::read(music.join("An album/a.mp3")).unwrap(), b"song");
        // the same again, half a file, too much, and a file it must not touch
        assert!(ask(&format!("PUT /songs/An%20album/a.mp3 HTTP/1.1\r\n{code}\r\nContent-Length: 4"), "gone").contains("Already"));
        assert!(ask(&format!("PUT /songs/half.mp3 HTTP/1.1\r\n{code}\r\nContent-Length: 9"), "song").starts_with("HTTP/1.1 409"));
        assert!(ask(&format!("PUT /songs/big.mp3 HTTP/1.1\r\n{code}\r\nContent-Length: {}", u64::MAX), "").contains("Not enough room"));
        assert!(ask(&format!("PUT /songs/%2e%2e%2fx.mp3 HTTP/1.1\r\n{code}\r\nContent-Length: 1"), "x").starts_with("HTTP/1.1 409"));
        assert!(ask(&format!("DELETE /songs/.turnmere HTTP/1.1\r\n{code}"), "").starts_with("HTTP/1.1 404"));
        let list = ask(&format!("GET /songs HTTP/1.1\r\n{code}"), "");
        assert!(list.contains("An album/a.mp3") && !list.contains("half") && !list.contains(".turnmere"));
        assert!(ask(&format!("DELETE /songs/An%20album/a.mp3 HTTP/1.1\r\n{code}"), "").starts_with("HTTP/1.1 200"));
        assert_eq!(fs::read_dir(&music).unwrap().count(), 1);
        on.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(400));
        assert!(TcpStream::connect(at).is_err());
        fs::remove_dir_all(music).unwrap();
    }
}
