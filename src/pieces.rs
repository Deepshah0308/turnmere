//! Radio that comes in pieces of a few seconds (HLS), as All India Radio sends it: joins the pieces into one endless AAC stream.
use std::{io::{self, Read}, time::Duration};
use ureq::ResponseExt;

/// Larger than any piece of a radio station.
const LARGEST: u64 = 8 << 20;

pub struct Pieces { agent: ureq::Agent, list: String, /** the number of the next piece */ next: Option<u64>, waiting: Vec<(u64, String)>, sound: io::Cursor<Vec<u8>> }

/// What a list says: other lists with how much they need, or pieces with their numbers.
#[derive(Debug, PartialEq)]
enum List { Lists(Vec<(u64, String)>), Pieces(Vec<(u64, String)>) }

fn join(base: &str, to: &str) -> Option<String> {
    let scheme = base.find("://")? + 3;
    let host = base[scheme..].find('/').map_or(base.len(), |n| n + scheme);
    let path = base.split(['?', '#']).next()?;
    let url = if to.contains("://") { to.to_string() } else if to.starts_with("//") { format!("{}:{to}", &base[..scheme - 3]) }
        else if to.starts_with('/') { format!("{}{to}", &base[..host]) } else { format!("{}/{to}", path[..path.rfind('/').filter(|&n| n >= host).unwrap_or(host)].trim_end_matches('/')) };
    (url.starts_with("http://") || url.starts_with("https://")).then_some(url)
}

fn read_list(text: &str, base: &str) -> Option<List> {
    // locked pieces, and another kind of file
    if !text.trim_start_matches('\u{feff}').starts_with("#EXTM3U") || text.contains("#EXT-X-MAP") || text.lines().any(|l| l.starts_with("#EXT-X-KEY") && !l.contains("METHOD=NONE")) { return None }
    let number = |l: &str, name: &str| l.split([':', ',']).find_map(|p| p.trim().strip_prefix(name)?.parse::<u64>().ok());
    let first = text.lines().find_map(|l| l.strip_prefix("#EXT-X-MEDIA-SEQUENCE:")?.trim().parse().ok()).unwrap_or(0u64);
    let links = || text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| join(base, l));
    if text.contains("#EXT-X-STREAM-INF") {
        let needs = text.lines().filter(|l| l.starts_with("#EXT-X-STREAM-INF")).map(|l| number(l, "BANDWIDTH=").unwrap_or(u64::MAX));
        return Some(List::Lists(needs.zip(links()).filter_map(|(n, l)| Some((n, l?))).collect()))
    }
    Some(List::Pieces(links().zip(first..).filter_map(|(l, n)| Some((n, l?))).collect()))
}

/// The AAC in a piece: either it is that already, with a label in front, or it sits in the packets of a "transport stream".
fn sound(piece: Vec<u8>) -> Vec<u8> {
    if piece.first() != Some(&0x47) {
        let mut at = 0;
        // the size of an ID3 label is in 4 times 7 bits
        while piece[at..].starts_with(b"ID3") && piece.len() >= at + 10 { at = (at + 10 + piece[at + 6..at + 10].iter().fold(0, |n, &b| n << 7 | (b & 127) as usize)).min(piece.len()) }
        return piece[at..].to_vec()
    }
    let (mut table, mut aac, mut out) = (None, None, vec![]);
    for p in piece.chunks_exact(188).filter(|p| p[0] == 0x47) {
        let (starts, id) = (p[1] & 0x40 != 0, (p[1] as u16 & 31) << 8 | p[2] as u16);
        let from = 4 + if p[3] & 0x20 != 0 { 1 + p[4] as usize } else { 0 };
        let Some(body) = p.get(from..).filter(|b| p[3] & 0x10 != 0 && !b.is_empty()) else { continue };
        // the two tables start after a pointer: the first tells where the second is, the second which packets are AAC
        let part = || body.get(1 + body[0] as usize..);
        let pair = |t: &[u8], n: usize| Some(((*t.get(n)? as u16 & 31) << 8) | *t.get(n + 1)? as u16);
        if id == 0 && starts { table = part().and_then(|t| pair(t, 10)).or(table) }
        else if Some(id) == table && starts {
            let Some(t) = part() else { continue };
            let (Some(length), Some(skip)) = (pair(t, 1).map(|n| n as usize & 0xfff), pair(t, 10).map(|n| n as usize & 0xfff)) else { continue };
            let mut n = 12 + skip;
            while n + 5 <= (length + 3).saturating_sub(4).min(t.len()) {
                if t[n] == 0x0f { aac = pair(t, n + 1); break }
                n += 5 + ((t[n + 3] as usize & 15) << 8 | t[n + 4] as usize);
            }
        }
        else if Some(id) == aac {
            // a new block has a head of its own
            let head = if starts { 9 + *body.get(8).unwrap_or(&0) as usize } else { 0 };
            out.extend_from_slice(body.get(head..).unwrap_or_default());
        }
    }
    out
}

impl Pieces {
    pub fn open(agent: ureq::Agent, url: &str) -> Result<Pieces, ureq::Error> {
        let mut p = Pieces { agent, list: url.into(), next: None, waiting: vec![], sound: Default::default() };
        p.look()?;
        Ok(p)
    }
    /// Asks for the newest pieces.
    fn look(&mut self) -> Result<(), ureq::Error> {
        // a list of lists leads to a list
        for _ in 0..3 {
            let mut answer = self.agent.get(&self.list).call()?;
            let base = answer.get_uri().to_string();
            let text = answer.body_mut().with_config().limit(1 << 20).read_to_string()?;
            match read_list(&text, &base) {
                // the smallest is plenty for radio, and a film's picture is not wanted
                Some(List::Lists(all)) => match all.into_iter().min_by_key(|l| l.0) { Some((_, l)) => self.list = l, None => break },
                Some(List::Pieces(all)) => {
                    // the numbers start again when the station does
                    let newest = all.last().map_or(0, |l| l.0);
                    let next = self.next.filter(|&n| n <= newest + 1).unwrap_or((newest + 1).saturating_sub(3));
                    self.waiting = all.into_iter().filter(|p| p.0 >= next).collect();
                    return Ok(())
                }
                None => break,
            }
        }
        Err(io::Error::new(io::ErrorKind::InvalidData, "not a list of pieces").into())
    }
}

impl Read for Pieces {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut misses = 0;
        loop {
            let n = self.sound.read(out)?;
            if n > 0 || out.is_empty() { return Ok(n) }
            if self.waiting.is_empty() {
                let _ = self.look();
                if self.waiting.is_empty() {
                    misses += 1;
                    // half a minute without anything new: the station is gone
                    if misses > 15 { return Ok(0) }
                    std::thread::sleep(Duration::from_secs(2));
                    continue
                }
            }
            let (number, url) = self.waiting.remove(0);
            self.next = Some(number + 1);
            // a lost piece is a short gap
            match self.agent.get(&url).call().and_then(|mut a| a.body_mut().with_config().limit(LARGEST).read_to_vec()) {
                Ok(piece) => self.sound = io::Cursor::new(sound(piece)),
                Err(e) => { eprintln!("a piece of the station is missing: {e}"); misses += 1; if misses > 15 { return Ok(0) } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_its_way_through_lists() {
        for (base, to, url) in [("http://a.b/c/d.m3u8?x=/1", "e.ts", "http://a.b/c/e.ts"), ("https://a.b/c/d", "/e", "https://a.b/e"), ("https://a.b", "e", "https://a.b/e"), ("https://a.b/c", "//x.y/z", "https://x.y/z"), ("https://a.b/c", "http://x/y", "http://x/y")] { assert_eq!(join(base, to).as_deref(), Some(url)) }
        assert_eq!(join("https://a.b/c", "file:///etc/passwd"), None);
        assert_eq!(read_list("#EXTM3U\n#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=1,BANDWIDTH=900\nbig\n#EXT-X-STREAM-INF:BANDWIDTH=64,CODECS=\"a,b\"\nsmall\n", "http://a/l"), Some(List::Lists(vec![(900, "http://a/big".into()), (64, "http://a/small".into())])));
        assert_eq!(read_list("#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:10,\n1.ts\n\n#EXTINF:10,\n2.ts\n", "http://a/l"), Some(List::Pieces(vec![(41, "http://a/1.ts".into()), (42, "http://a/2.ts".into())])));
        assert_eq!((read_list("<html>", "http://a"), read_list("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128\n1.ts", "http://a")), (None, None));
    }

    #[test]
    fn takes_only_the_sound_out() {
        let packet = |id: u16, starts: bool, body: &[u8]| {
            // filled up in front, as the real ones
            let mut p = vec![0x47, (id >> 8) as u8 | if starts { 0x40 } else { 0 }, id as u8, 0x30, (183 - body.len()) as u8];
            p.resize(188 - body.len(), 0xff); p.extend(body); p
        };
        let pat = [0, 0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xe1, 0, 0, 0, 0, 0];
        // a film first, with two bytes about it, and then the AAC
        let pmt = [0, 2, 0xb0, 25, 0, 1, 0xc1, 0, 0, 0xe1, 1, 0xf0, 0, 0x1b, 0xe1, 1, 0xf0, 2, 9, 9, 0x0f, 0xe1, 2, 0xf0, 0, 0, 0, 0, 0];
        let ts = [packet(0, true, &pat), packet(256, true, &pmt), packet(257, true, b"picture"), packet(258, true, &[0, 0, 1, 0xc0, 0, 0, 0x80, 0x80, 2, 7, 7, b'a', b'b']), packet(258, false, b"cd"), packet(300, true, b"no")].concat();
        assert_eq!(sound(ts.clone()), b"abcd");
        assert_eq!(sound([&b"ID3\x04\0\0\0\0\0\x02xx"[..], &[0xff, 0xf1]].concat()), [0xff, 0xf1]);
        // broken ones must not stop the player
        for n in 0..ts.len() { sound(ts[n..].to_vec()); let mut t = ts.clone(); t[n] = 0xff; sound(t); }
        for bad in [&b""[..], b"ID3", b"ID3\x04\0\0\x7f\x7f\x7f\x7f"] { assert!(sound(bad.to_vec()).len() <= 3) }
    }
}
