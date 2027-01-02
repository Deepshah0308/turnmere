//! Internet radio: finds stations in the free list of radio-browser.info, and plays their endless streams.
use crate::{library, Failure, News, Tune};
use serde_json::{json, Value};
use std::{collections::{HashSet, VecDeque}, io::{self, Read, Seek, SeekFrom}, sync::{mpsc::{Receiver, Sender}, Arc, Condvar, Mutex}, time::Duration};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Station { pub id: String, pub name: String, pub detail: String, pub url: String, pub picture: String, pub kind: String,
    /// bytes in a second
    pub speed: usize }

/// The kind of a station that comes in pieces, see pieces.rs.
const PIECES: &str = "pieces";
const LISTS: [&str; 2] = ["https://all.api.radio-browser.info", "https://de1.api.radio-browser.info"];
/// More is not kept: a station goes on forever, the phone's memory does not.
const TANK: usize = 1 << 20;

fn web(url: &str) -> bool { url.starts_with("http://") || url.starts_with("https://") }

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().user_agent("radio-player/1.0").timeout_connect(Some(Duration::from_secs(10))).timeout_recv_response(Some(Duration::from_secs(15))).build().into()
}

/// Reads an entry of the list, and one `card` wrote.
pub fn station(v: &Value) -> Option<Station> {
    let text = |k: &str| v[k].as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let (kind, url) = (text("codec").to_lowercase(), text("url_resolved"));
    // what this player can read: no AAC+. Pieces often are a film's with the radio's sound
    let pieces = v["hls"].as_i64() == Some(1);
    let kind = if pieces && ["aac", "aac,h.264"].contains(&kind.as_str()) { PIECES.into() } else { kind };
    if !(if pieces { kind == PIECES } else { ["mp3", "aac"].contains(&kind.as_str()) }) || !web(&url) || text("name").is_empty() { return None }
    let first = text("tags").split(',').next().unwrap_or_default().trim().to_string();
    let detail = [text("country"), first].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    Some(Station { id: text("stationuuid"), name: text("name"), detail, url, picture: Some(text("favicon")).filter(|p| web(p)).unwrap_or_default(), kind,
        speed: v["bitrate"].as_u64().filter(|b| (16..=640).contains(b)).unwrap_or(128) as usize * 125 })
}

pub fn card(s: &Station) -> Value {
    json!({ "stationuuid": s.id, "name": s.name, "country": s.detail, "url_resolved": s.url, "favicon": s.picture, "codec": if s.kind == PIECES { "aac" } else { &s.kind }, "hls": (s.kind == PIECES) as i32, "bitrate": s.speed / 125 })
}

/// "language:" and a language finds what is spoken and sung in it.
pub const LANGUAGE: &str = "language:";

/// Stations with these words in their name, then in their country or style. Without words: the ones most people listen to.
fn find(words: &str) -> Option<Vec<Station>> {
    let agent = agent();
    LISTS.iter().find_map(|list| {
        let (mut all, mut seen, mut reached) = (vec![], HashSet::new(), false);
        let (words, ways) = match words.strip_prefix(LANGUAGE) { Some(l) => (l, &["language"][..]), None if words.is_empty() => (words, &["name"][..]), None => (words, &["name", "country", "tag"][..]) };
        for by in ways {
            let answer = agent.get(format!("{list}/json/stations/search")).query(by, words).query("hidebroken", "true").query("order", "clickcount").query("reverse", "true").query("limit", "100").call();
            let Ok(found) = answer.and_then(|mut a| a.body_mut().with_config().limit(4 << 20).read_json::<Vec<Value>>()) else { continue };
            reached = true;
            all.extend(found.iter().filter_map(station).filter(|s| seen.insert(s.url.clone())));
        }
        reached.then_some(all)
    })
}

/// Looks for words as they are typed: only the newest count.
pub fn run(asked: Receiver<String>, news: Sender<News>) {
    std::thread::spawn(move || while let Ok(mut words) = asked.recv() {
        while let Ok(newer) = asked.recv_timeout(Duration::from_millis(if words.is_empty() { 0 } else { 600 })) { words = newer }
        if news.send(News::Stations(words.clone(), find(&words))).is_err() { return }
    });
}

#[derive(Default)]
struct Tank { bytes: VecDeque<u8>, over: bool }
type Shared = Arc<(Mutex<Tank>, Condvar)>;

/// Tells how much of a station is waiting to be played.
pub struct Flow { shared: Shared, speed: usize }
impl Flow {
    /// seconds that are there, and whether no more will come
    pub fn ahead(&self) -> (f32, bool) { let t = self.shared.0.lock().unwrap(); (t.bytes.len() as f32 / self.speed as f32, t.over) }
}
impl Drop for Flow { fn drop(&mut self) { self.shared.0.lock().unwrap().over = true; self.shared.1.notify_all() } }

struct Live { shared: Shared, at: u64 }

impl Live {
    fn fill(mut from: impl Read + Send + 'static, speed: usize) -> (Live, Flow) {
        let shared = Shared::default();
        let mine = shared.clone();
        std::thread::spawn(move || {
            let mut part = [0; 8 << 10];
            loop {
                let n = from.read(&mut part).unwrap_or(0);
                let mut t = mine.1.wait_while(mine.0.lock().unwrap(), |t| t.bytes.len() > TANK && !t.over).unwrap();
                if n == 0 { t.over = true }
                if t.over { mine.1.notify_all(); return }
                t.bytes.extend(&part[..n]);
                mine.1.notify_all();
            }
        });
        (Live { shared: shared.clone(), at: 0 }, Flow { shared, speed })
    }
}

impl Read for Live {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // after ten seconds of nothing it ends, and the player connects again
        let (mut t, _) = self.shared.1.wait_timeout_while(self.shared.0.lock().unwrap(), Duration::from_secs(10), |t| t.bytes.is_empty() && !t.over).unwrap();
        let n = t.bytes.read(out)?;
        self.at += n as u64;
        self.shared.1.notify_all();
        Ok(n)
    }
}

/// The sound library asks for it, but nobody can go back in a live station.
impl Seek for Live {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if to == SeekFrom::Current(0) || to == SeekFrom::Start(self.at) { Ok(self.at) } else { Err(io::ErrorKind::Unsupported.into()) }
    }
}

pub fn open(s: &Station) -> Result<(Tune, Flow), Failure> {
    if s.kind == PIECES {
        let (live, flow) = Live::fill(crate::pieces::Pieces::open(agent(), &s.url)?, s.speed);
        return Ok((Box::new(rodio::Decoder::builder().with_data(live).with_hint("aac").build()?), flow))
    }
    let (live, flow) = Live::fill(agent().get(&s.url).call()?.into_body().into_reader(), s.speed);
    Ok((Box::new(rodio::Decoder::builder().with_data(live).with_hint(&s.kind).build()?), flow))
}

/// The station's own picture, unless it is too small to look good.
pub fn picture(s: &Station) -> Option<Vec<u8>> {
    if s.picture.is_empty() { return None }
    let data = agent().get(&s.picture).config().timeout_global(Some(Duration::from_secs(15))).build().call().ok()?.body_mut().with_config().limit(4 << 20).read_to_vec().ok()?;
    library::large_enough(&data).then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_and_keeps_only_what_plays() {
        let entry = |codec: &str, hls: i32, url: &str| json!({ "stationuuid": "1", "name": " Sea  FM ", "url_resolved": url, "codec": codec, "hls": hls, "bitrate": 64, "country": "Norway", "tags": "jazz,soul", "favicon": "data:x" });
        let s = station(&entry("MP3", 0, "https://a.b/c")).unwrap();
        assert_eq!((s.name.as_str(), s.detail.as_str(), s.speed, s.picture.as_str()), ("Sea FM", "Norway · jazz", 8000, ""));
        assert_eq!(station(&card(&s)).unwrap(), s);
        let p = station(&entry("AAC,H.264", 1, "https://a.b/c")).unwrap();
        assert_eq!((p.kind.as_str(), station(&card(&p))), (PIECES, Some(p.clone())));
        for (codec, hls, url) in [("AAC+", 0, "https://a.b"), ("AAC+", 1, "https://a.b"), ("MP3", 1, "https://a.b"), ("MP3", 0, "file:///etc/passwd"), ("MP3", 0, "")] { assert!(station(&entry(codec, hls, url)).is_none()) }
    }

    #[test]
    fn streams_without_end_or_growing() {
        let (mut live, flow) = Live::fill(io::repeat(7), 1000);
        let mut part = vec![0; 100_000];
        for _ in 0..40 { live.read_exact(&mut part).unwrap(); assert!(part.iter().all(|&b| b == 7)) }
        assert!(flow.ahead().0 <= (TANK + (8 << 10)) as f32 / 1000. && !flow.ahead().1);
        assert_eq!(live.stream_position().unwrap(), 4_000_000);
        assert!(live.seek(SeekFrom::Start(0)).is_err());
        // a station that stops: the rest plays, then it is over
        let (mut live, flow) = Live::fill(&b"bye"[..], 1000);
        let mut rest = vec![];
        live.read_to_end(&mut rest).unwrap();
        assert_eq!((rest.as_slice(), flow.ahead().1), (&b"bye"[..], true));
        // nobody listens any more: the one who fetches must not wait forever
        let (live, flow) = Live::fill(io::repeat(7), 1000);
        drop(flow);
        assert!(live.shared.0.lock().unwrap().over);
    }

    /// Against the real list and a real station: cargo test -- --ignored
    #[test]
    #[ignore]
    fn plays_a_real_station() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let all = find("jazz").unwrap();
        assert!(all.len() > 20);
        let played = all.iter().take(5).filter(|s| match open(s) { Ok((tune, _flow)) => tune.take(44100).count() == 44100, Err(e) => { eprintln!("{}: {e}", s.name); false } }).count();
        assert!(played >= 3, "{played} of 5");
        // All India Radio comes in pieces: longer than the first three
        let air: Vec<_> = find("language:hindi").unwrap().into_iter().filter(|s| s.kind == PIECES).collect();
        let played: Vec<_> = air.iter().take(8).filter(|s| match open(s) {
            Ok((tune, _flow)) => { let (rate, channels) = (tune.sample_rate(), tune.channels()); let (began, n) = (std::time::Instant::now(), rate as usize * channels as usize * 8); let ok = tune.take(n).filter(|v| v.abs() > 0.001).count() > n / 20; eprintln!("{}: {rate} Hz, {channels} channels, {ok}, {:?}", s.name, began.elapsed()); ok }
            Err(e) => { eprintln!("{}: {e}", s.name); false }
        }).collect();
        assert!(played.len() * 2 > air.len().min(8), "{} of {}", played.len(), air.len());
    }
}
