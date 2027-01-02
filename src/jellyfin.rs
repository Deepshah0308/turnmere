//! Talks to a Jellyfin server: signs in, lists its songs and streams them.
use crate::library::{Found, Source};
use serde_json::{json, Value};
use std::{io::{self, Read, Seek, SeekFrom}, sync::{Arc, Condvar, Mutex}, time::Duration};

#[derive(Clone, Debug)]
pub struct Server { pub base: String, pub name: String, pub user: String, pub token: String, pub device: String, agent: ureq::Agent }

#[derive(Debug, PartialEq)]
pub enum Trouble { Refused, Unreachable, Strange }

impl Trouble {
    pub fn text(&self) -> &'static str {
        match self {
            Trouble::Refused => "Wrong user name or password",
            Trouble::Unreachable => "Can't reach this server",
            Trouble::Strange => "This is not a Jellyfin server",
        }
    }
}

impl From<ureq::Error> for Trouble {
    fn from(e: ureq::Error) -> Self {
        match e {
            ureq::Error::StatusCode(401 | 403) => Trouble::Refused,
            ureq::Error::StatusCode(502..=504) => Trouble::Unreachable,
            ureq::Error::StatusCode(_) | ureq::Error::Json(_) => Trouble::Strange,
            _ => Trouble::Unreachable,
        }
    }
}

/// "music.example.org/" becomes "https://music.example.org". A password only travels over plain http if you type http:// yourself.
pub fn address(typed: &str) -> Option<String> {
    let t = typed.trim().trim_end_matches('/');
    let (scheme, rest) = t.split_once("://").unwrap_or(("https", t));
    let scheme = scheme.to_lowercase();
    let fine = !rest.is_empty() && !rest.starts_with('/') && !rest.ends_with(':') && !rest.contains(|c: char| c.is_whitespace() || c.is_control() || "@?#\"\\".contains(c));
    (fine && (scheme == "https" || scheme == "http")).then(|| format!("{scheme}://{rest}"))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build().into()
}

pub fn id(v: &Value) -> Option<String> {
    // ids go into addresses, so nothing but letters, digits and dashes
    v.as_str().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).map(Into::into)
}

impl Server {
    pub fn new(base: String, name: String, user: String, token: String, device: String) -> Self { Server { base, name, user, token, device, agent: agent() } }

    pub fn sign_in(base: &str, name: &str, password: &str, device: &str) -> Result<Server, Trouble> {
        let mut server = Server::new(base.into(), name.into(), String::new(), String::new(), device.into());
        let answer: Value = server.agent.post(format!("{base}/Users/AuthenticateByName")).header("Authorization", server.card())
            .send_json(json!({ "Username": name, "Pw": password }))?.body_mut().read_json()?;
        server.token = id(&answer["AccessToken"]).ok_or(Trouble::Strange)?;
        server.user = id(&answer["User"]["Id"]).ok_or(Trouble::Strange)?;
        Ok(server)
    }

    /// The server forgets this phone's key.
    pub fn sign_out(&self) { let _ = self.agent.post(format!("{}/Sessions/Logout", self.base)).header("Authorization", self.card()).send_empty(); }

    fn card(&self) -> String {
        let token = if self.token.is_empty() { String::new() } else { format!(", Token=\"{}\"", self.token) };
        format!("MediaBrowser Client=\"Turnmere\", Device=\"iPhone 5S\", DeviceId=\"{}\", Version=\"{}\"{token}", self.device, env!("CARGO_PKG_VERSION"))
    }

    fn get(&self, path: &str) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        self.agent.get(format!("{}{path}", self.base)).header("Authorization", self.card()).call()
    }

    /// Every song in every music library this user may see, whatever folder the server keeps it in.
    pub fn songs(&self) -> Result<Vec<Found>, Trouble> {
        const PAGE: usize = 1000;
        let mut all = vec![];
        loop {
            let path = format!("/Items?userId={}&includeItemTypes=Audio&recursive=true&enableUserData=true&enableImages=true&imageTypeLimit=1&enableImageTypes=Primary&sortBy=Album,ParentIndexNumber,IndexNumber,SortName&startIndex={}&limit={PAGE}", self.user, all.len());
            let answer: Value = self.get(&path)?.body_mut().with_config().limit(64 << 20).read_json()?;
            let items = answer["Items"].as_array().ok_or(Trouble::Strange)?;
            all.extend(items.iter().filter_map(song));
            // a page with unusable entries still counts as a full page
            if items.len() < PAGE || all.len() >= 50_000 { return Ok(all) }
        }
    }

    /// The album's picture as a file, or nothing if it has none.
    pub fn cover(&self, album: &str, size: u32) -> Option<Vec<u8>> {
        self.get(&format!("/Items/{album}/Images/Primary?fillWidth={size}&fillHeight={size}&quality=88&format=Jpg")).ok()?
            .body_mut().with_config().limit(8 << 20).read_to_vec().ok()
    }

    /// Gives a song a heart, or takes it away.
    pub fn love(&self, song: &str, on: bool) -> Result<(), Trouble> {
        // the second address is the one older servers know
        let ask = |path: String| { let url = format!("{}{path}", self.base); if on { self.agent.post(url).header("Authorization", self.card()).send_empty() } else { self.agent.delete(url).header("Authorization", self.card()).call() } };
        match ask(format!("/UserFavoriteItems/{song}?userId={}", self.user)) { Err(ureq::Error::StatusCode(404 | 405)) => ask(format!("/Users/{}/FavoriteItems/{song}", self.user)), r => r }.map(|_| ()).map_err(Trouble::from)
    }

    /// Starts to fetch a song, and tells how long it is if the server does. `converted` asks for MP3, for the kinds this player cannot read itself.
    pub fn fetch(&self, song: &str, converted: bool, limit: Option<Duration>) -> Result<(impl Read + Send + 'static, Option<u64>), Trouble> {
        let path = if converted { format!("/Audio/{song}/stream.mp3?audioCodec=mp3&audioBitRate=256000&deviceId={}", self.device) }
            else { format!("/Audio/{song}/stream?static=true&deviceId={}", self.device) };
        let answer = self.agent.get(format!("{}{path}", self.base)).config().timeout_recv_body(limit).build().header("Authorization", self.card()).call()?;
        let length = answer.body().content_length().filter(|&l| l > 0);
        Ok((answer.into_body().into_reader(), length))
    }

    /// A song that plays while it arrives.
    pub fn open(&self, song: &str, converted: bool) -> Result<Stream, Trouble> {
        let (from, length) = self.fetch(song, converted, None)?;
        Ok(Stream::fill(from, length))
    }
}

/// A song the way the server writes it, so that `song` reads it again.
pub fn card(f: &Found) -> Value {
    json!({ "Id": crate::keep::id(f), "Name": f.title, "Artists": [f.artist], "Album": f.album, "AlbumArtist": f.owner, "AlbumId": f.group, "AlbumPrimaryImageTag": f.picture.then_some("yes"),
        "ParentIndexNumber": f.order.0, "IndexNumber": f.order.1, "RunTimeTicks": f.seconds as u64 * 10_000_000 })
}

pub fn song(v: &Value) -> Option<Found> {
    let text = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let artist = v["Artists"].as_array().map(|a| a.iter().filter_map(text).collect::<Vec<_>>().join(", ")).filter(|s| !s.is_empty())
        .or_else(|| text(&v["AlbumArtist"])).unwrap_or("Unknown artist".into());
    let album = id(&v["AlbumId"]);
    Some(Found {
        source: Source::Remote(id(&v["Id"])?),
        title: text(&v["Name"]).unwrap_or("Unknown song".into()),
        album: text(&v["Album"]).unwrap_or("Unknown album".into()),
        owner: text(&v["AlbumArtist"]).unwrap_or_else(|| artist.clone()),
        order: (v["ParentIndexNumber"].as_u64().unwrap_or(1) as u32, v["IndexNumber"].as_u64().unwrap_or(0) as u32),
        seconds: (v["RunTimeTicks"].as_u64().unwrap_or(0) / 10_000_000).clamp(1, 1 << 30) as i32,
        // without a picture there is nothing to fetch, but the songs still belong together
        picture: v["AlbumPrimaryImageTag"].is_string(),
        group: album.unwrap_or_default(),
        loved: v["UserData"]["IsFavorite"] == true,
        artist,
    })
}

#[derive(Default)]
struct Bytes { got: Vec<u8>, done: bool, failed: bool, unwanted: bool }

/// A song that plays while it is still arriving. Reading waits for bytes that are not there yet.
pub struct Stream { shared: Arc<(Mutex<Bytes>, Condvar)>, at: u64, pub length: Option<u64> }

/// Tells how much of a song has arrived.
#[derive(Clone)]
pub struct Arrival { shared: Arc<(Mutex<Bytes>, Condvar)>, length: u64 }
impl Arrival {
    /// bytes so far, and whether no more will come
    pub fn got(&self) -> (usize, bool) { let b = self.shared.0.lock().unwrap(); (b.got.len(), b.done || b.failed) }
    /// 0 to 1
    pub fn part(&self) -> f32 { self.got().0 as f32 / self.length.max(1) as f32 }
    /// The connection broke before the end.
    pub fn lost(&self) -> bool { self.shared.0.lock().unwrap().failed }
    /// Nobody waits for the rest any more.
    pub fn cancel(&self) { let mut b = self.shared.0.lock().unwrap(); b.unwanted = true; b.failed = !b.done; self.shared.1.notify_all() }
}

const LARGEST: usize = 300 << 20;

impl Stream {
    fn fill(mut from: impl Read + Send + 'static, length: Option<u64>) -> Stream {
        let shared = Arc::new((Mutex::new(Bytes::default()), Condvar::new()));
        let mine = shared.clone();
        std::thread::spawn(move || {
            let mut part = vec![0; 64 << 10];
            loop {
                let n = from.read(&mut part);
                let mut b = mine.0.lock().unwrap();
                match n {
                    _ if b.unwanted => return,
                    Ok(0) => { b.failed = length.is_some_and(|l| b.got.len() as u64 != l); b.done = !b.failed }
                    Ok(n) if b.got.len() + n <= LARGEST => b.got.extend_from_slice(&part[..n]),
                    _ => b.failed = true,
                }
                mine.1.notify_all();
                if b.done || b.failed { return }
            }
        });
        Stream { shared, at: 0, length }
    }
    pub fn arrival(&self) -> Arrival { Arrival { shared: self.shared.clone(), length: self.length.unwrap_or(0) } }
    /// Waits for the end and tells how long it is.
    pub fn whole(&mut self) -> io::Result<u64> {
        let (lock, more) = &*self.shared;
        let b = more.wait_while(lock.lock().unwrap(), |b| !b.done && !b.failed).unwrap();
        if b.failed { return Err(io::ErrorKind::ConnectionAborted.into()) }
        self.length = Some(b.got.len() as u64);
        Ok(b.got.len() as u64)
    }
}

impl Drop for Stream { fn drop(&mut self) { self.shared.0.lock().unwrap().unwanted = true } }

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let (lock, more) = &*self.shared;
        let b = more.wait_while(lock.lock().unwrap(), |b| b.got.len() as u64 <= self.at && !b.done && !b.failed).unwrap();
        let rest = b.got.get(self.at as usize..).unwrap_or_default();
        if rest.is_empty() && b.failed { return Err(io::ErrorKind::ConnectionAborted.into()) }
        let n = rest.len().min(out.len());
        out[..n].copy_from_slice(&rest[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Stream {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => { let l = match self.length { Some(l) => l, None => self.whole()? }; l.checked_add_signed(n) }
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener};

    /// Gives its parts one by one, then ends.
    struct Slow(Vec<Vec<u8>>);
    impl Read for Slow {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(20));
            if self.0.is_empty() { return Ok(0) }
            let part = self.0.remove(0);
            out[..part.len()].copy_from_slice(&part);
            Ok(part.len())
        }
    }

    #[test]
    fn addresses() {
        for (typed, want) in [(" music.example.org/ ", Some("https://music.example.org")), ("HTTP://10.0.0.5:8096", Some("http://10.0.0.5:8096")), ("https://a.b/jellyfin/", Some("https://a.b/jellyfin")),
            ("", None), ("https://", None), ("ftp://a.b", None), ("me@a.b", None), ("a b", None), ("file:///etc/passwd", None)] {
            assert_eq!(address(typed).as_deref(), want, "{typed}");
        }
    }

    #[test]
    fn a_stream_waits_seeks_and_reports_a_lost_connection() {
        let mut s = Stream::fill(Slow(vec![b"abc".into(), b"defg".into()]), Some(7));
        s.seek(SeekFrom::Start(5)).unwrap();
        let mut two = [0; 2];
        s.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"fg");
        assert_eq!(s.read(&mut two).unwrap(), 0);
        s.seek(SeekFrom::End(-7)).unwrap();
        let mut all = String::new();
        s.read_to_string(&mut all).unwrap();
        assert_eq!(all, "abcdefg");
        assert_eq!((s.arrival().got(), s.arrival().part(), s.arrival().lost()), ((7, true), 1., false));
        // it promised more than it sent
        let mut cut = Stream::fill(Slow(vec![b"abc".into()]), Some(7));
        assert!(cut.read_to_end(&mut vec![]).is_err() && cut.arrival().lost());
        // the server converts, so the length is only known at the end
        let mut open = Stream::fill(Slow(vec![b"abc".into()]), None);
        assert_eq!(open.seek(SeekFrom::End(0)).unwrap(), 3);
    }

    /// Answers each request in turn with a status line and a body.
    pub fn pretend(answers: Vec<(&'static str, String)>) -> String {
        let listen = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listen.local_addr().unwrap());
        std::thread::spawn(move || for (status, body) in answers {
            let (mut c, _) = listen.accept().unwrap();
            let (mut head, mut b) = (vec![], [0]);
            while !head.ends_with(b"\r\n\r\n") { if c.read(&mut b).unwrap() == 0 { break } head.push(b[0]) }
            let head = String::from_utf8_lossy(&head).to_lowercase();
            let long: usize = head.lines().find_map(|l| l.strip_prefix("content-length: ")).map_or(0, |l| l.trim().parse().unwrap());
            c.read_exact(&mut vec![0; long]).unwrap();
            write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        at
    }

    #[test]
    fn signs_in_lists_and_explains_trouble() {
        let at = pretend(vec![("200 OK", r#"{"AccessToken":"k1","User":{"Id":"u1"}}"#.into()),
            ("200 OK", r#"{"Items":[{"Id":"s1","Name":"Aria","Artists":["Ann","Bob"],"Album":"Blue","AlbumId":"a1","AlbumArtist":"Ann","AlbumPrimaryImageTag":"t","IndexNumber":2,"RunTimeTicks":2675461220},{"Id":"../../etc","Name":"bad"},{"Id":"s2"}]}"#.into()),
            ("401 Unauthorized", String::new()), ("200 OK", "<html>".into())]);
        let server = Server::sign_in(&at, "ann", "secret", "d1").unwrap();
        assert!(server.card().contains("Token=\"k1\"") && !format!("{server:?}").contains("secret"));
        let songs = server.songs().unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!((songs[0].artist.as_str(), songs[0].seconds, songs[0].order, songs[0].picture), ("Ann, Bob", 267, (1, 2), true));
        assert_eq!((songs[1].title.as_str(), songs[1].album.as_str(), songs[1].seconds), ("Unknown song", "Unknown album", 1));
        assert_eq!(Server::sign_in(&at, "ann", "wrong", "d1").unwrap_err(), Trouble::Refused);
        assert_eq!(Server::sign_in(&at, "ann", "x", "d1").unwrap_err(), Trouble::Strange);
        assert_eq!(Server::sign_in("http://127.0.0.1:9", "ann", "x", "d1").unwrap_err(), Trouble::Unreachable);
    }

    #[test]
    fn hearts_reach_new_and_old_servers() {
        let at = pretend(vec![("200 OK", "{}".into()), ("404 Not Found", String::new()), ("200 OK", "{}".into()), ("404 Not Found", String::new()), ("404 Not Found", String::new())]);
        let server = Server::new(at, "ann".into(), "u1".into(), "k1".into(), "d1".into());
        assert_eq!((server.love("s1", true), server.love("s1", false), server.love("gone", true)), (Ok(()), Ok(()), Err(Trouble::Strange)));
    }

    /// Against Jellyfin's public demo server: cargo test -- --ignored
    #[test]
    #[ignore]
    fn the_public_demo_server() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let server = Server::sign_in("https://demo.jellyfin.org/stable", "demo", "", "turnmere-dev-test").unwrap();
        let songs = server.songs().unwrap();
        assert!(!songs.is_empty());
        let with = songs.iter().find(|s| s.picture).unwrap();
        assert!(server.cover(&with.group, 96).unwrap().starts_with(&[0xff, 0xd8]));
        for converted in [false, true] {
            let Source::Remote(id) = &with.source else { panic!() };
            let mut stream = server.open(id, converted).unwrap();
            assert!(stream.whole().unwrap() > 100_000);
        }
        server.sign_out();
        assert_eq!(server.songs().unwrap_err(), Trouble::Refused);
    }
}
