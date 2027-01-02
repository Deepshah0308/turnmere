//! Finds and joins Wi-Fi networks through wpa_supplicant's own socket.
use crate::News;
use std::{collections::HashMap, fs, io, os::unix::net::UnixDatagram, path::Path, sync::mpsc::{Receiver, RecvTimeoutError, Sender}, time::{Duration, Instant}};

pub enum Ask { Search(bool), Join(String, String) }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock { Open, Password, Other }

#[derive(Clone, Debug, PartialEq)]
pub struct Network { pub name: String, pub bars: i32, pub lock: Lock, pub known: bool, pub joined: bool }

// the phone's side answers to this path, so it must be the same inside and outside the player's small system
const HERE: &str = "/run/wpa/turnmere";
const THERE: &str = "/run/wpa/wlan0";

// what start-player.sh starts wpa_supplicant with
const KEPT: &str = "/etc/wpa.conf";

/// Adds a network to the file, in place of an older one with the same name. A full disk or an empty battery leaves the old file.
fn keep(file: &Path, name: &str, word: Option<&str>) -> io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let old = match fs::read_to_string(file) { Err(e) if e.kind() == io::ErrorKind::NotFound => String::from("ctrl_interface=/run/wpa\n"), r => r? };
    let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
    let (quoted, hexed) = (format!("ssid=\"{name}\""), format!("ssid={hex}"));
    let (mut text, mut block) = (String::new(), None::<String>);
    for line in old.lines() {
        if line.trim_start().starts_with("network={") { block = Some(String::new()) }
        let Some(b) = &mut block else { text += line; text.push('\n'); continue };
        *b += line; b.push('\n');
        if line.trim() == "}" {
            if !b.lines().any(|l| l.trim() == quoted || l.trim() == hexed) { text += b }
            block = None;
        }
    }
    let secret = word.map_or("key_mgmt=NONE".into(), |w| format!("psk=\"{w}\""));
    text += &format!("network={{\n {hexed}\n {secret}\n scan_ssid=1\n}}\n");
    let new = file.with_extension("new");
    let _ = fs::remove_file(&new);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::rename(new, file)
}

struct Radio(UnixDatagram);

impl Radio {
    fn open() -> io::Result<Radio> {
        let _ = fs::remove_file(HERE);
        let s = UnixDatagram::bind(HERE)?;
        s.connect(THERE)?;
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.set_write_timeout(Some(Duration::from_secs(3)))?;
        Ok(Radio(s))
    }
    fn ask(&self, what: &str) -> io::Result<String> {
        self.0.send(what.as_bytes())?;
        let mut answer = vec![0; 64 << 10];
        let n = self.0.recv(&mut answer)?;
        Ok(String::from_utf8_lossy(&answer[..n]).trim_end().into())
    }
    fn order(&self, what: &str) -> io::Result<()> { if self.ask(what)? == "OK" { Ok(()) } else { Err(io::ErrorKind::InvalidInput.into()) } }
    /// state, number and name of the network it is on
    fn status(&self) -> io::Result<(bool, String, String)> {
        let text = self.ask("STATUS")?;
        let field = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).unwrap_or("").to_string();
        Ok((field("wpa_state") == "COMPLETED", field("id"), plain(&field("ssid")).unwrap_or_default()))
    }
    fn networks(&self) -> io::Result<Vec<Network>> {
        let (on, _, joined) = self.status()?;
        let known: Vec<String> = self.ask("LIST_NETWORKS")?.lines().skip(1).filter_map(|l| plain(l.split('\t').nth(1)?)).collect();
        let mut best = found(&self.ask("SCAN_RESULTS")?);
        for n in &mut best { n.known = known.contains(&n.name); n.joined = on && n.name == joined }
        best.sort_by_key(|n| (!n.joined, !n.known, -n.bars, n.name.to_lowercase()));
        Ok(best)
    }
    fn join(&self, name: &str, word: &str, lock: Lock) -> io::Result<bool> {
        let list = self.ask("LIST_NETWORKS")?;
        let old: Vec<&str> = list.lines().skip(1).filter(|l| l.split('\t').nth(1).and_then(plain).as_deref() == Some(name)).filter_map(|l| l.split('\t').next()).collect();
        let fresh = old.is_empty() || !word.is_empty();
        let id = if fresh { self.ask("ADD_NETWORK")? } else { old[0].to_string() };
        if id.parse::<u32>().is_err() { return Err(io::ErrorKind::InvalidData.into()) }
        let result = (|| {
            if fresh {
                let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
                self.order(&format!("SET_NETWORK {id} ssid {hex}"))?;
                if lock == Lock::Open { self.order(&format!("SET_NETWORK {id} key_mgmt NONE"))? } else { self.order(&format!("SET_NETWORK {id} psk \"{word}\""))? }
            }
            self.order(&format!("SELECT_NETWORK {id}"))?;
            let began = Instant::now();
            while began.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(500));
                let (on, now, _) = self.status()?;
                if on && now == id { return Ok(true) }
            }
            Ok(false)
        })();
        let good = matches!(result, Ok(true));
        if fresh { if good { for o in old { self.order(&format!("REMOVE_NETWORK {o}"))? } } else { self.order(&format!("REMOVE_NETWORK {id}"))? } }
        // choosing one switched the others off; they are wanted again when this one is out of reach
        self.order("ENABLE_NETWORK all")?;
        // the phone's wpa_supplicant cannot save its networks, so this does
        if good && fresh { if let Err(e) = keep(Path::new(KEPT), name, (lock != Lock::Open).then_some(word)) { eprintln!("Wi-Fi network not saved: {e}") } }
        if good { fs::write(Path::new(HERE).with_file_name("renew"), "")? } else { let _ = self.order("REASSOCIATE"); }
        result
    }
}

/// wpa_supplicant writes unusual letters as \xNN. None for names that are not text.
fn plain(s: &str) -> Option<String> {
    let (mut out, mut it) = (vec![], s.bytes());
    while let Some(b) = it.next() {
        if b != b'\\' { out.push(b); continue }
        match it.next()? {
            b'x' => { let h = [it.next()?, it.next()?]; out.push(u8::from_str_radix(std::str::from_utf8(&h).ok()?, 16).ok()?) }
            c @ (b'\\' | b'"') => out.push(c),
            _ => return None,
        }
    }
    String::from_utf8(out).ok().filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
}

/// One line for each name, with its strongest sender.
fn found(text: &str) -> Vec<Network> {
    let mut best: HashMap<String, Network> = HashMap::new();
    for line in text.lines().skip(1) {
        let part: Vec<&str> = line.split('\t').collect();
        let (Some(level), Some(flags), Some(name)) = (part.get(2).and_then(|l| l.parse::<i32>().ok()), part.get(3), part.get(4).and_then(|n| plain(n))) else { continue };
        let lock = if flags.contains("WPA-PSK") || flags.contains("WPA2-PSK") || flags.contains("WPA2-FT/PSK") { Lock::Password }
            else if ["WPA", "WEP", "RSN", "SAE", "OWE"].iter().any(|f| flags.contains(f)) { Lock::Other } else { Lock::Open };
        let bars = match level { -60.. => 3, -72..=-61 => 2, _ => 1 };
        let n = best.entry(name.clone()).or_insert(Network { name, bars, lock, known: false, joined: false });
        if bars > n.bars { (n.bars, n.lock) = (bars, lock) }
    }
    best.into_values().collect()
}

/// A Wi-Fi password has 8 to 63 plain letters.
pub fn fits(word: &str) -> bool { (8..=63).contains(&word.len()) && word.bytes().all(|b| (32..127).contains(&b)) }

pub fn run(asked: Receiver<Ask>, news: Sender<News>) {
    std::thread::spawn(move || {
        let (mut searching, mut last, mut radio) = (false, None, None::<Radio>);
        loop {
            let ask = match asked.recv_timeout(Duration::from_secs(if searching { 4 } else { 10 })) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => None,
                Ok(a) => Some(a),
            };
            if radio.is_none() { radio = Radio::open().ok() }
            if let Some(Ask::Search(on)) = ask { searching = on }
            let Some(r) = &radio else {
                if matches!(ask, Some(Ask::Join(..))) && news.send(News::Networks(vec![], "Wi-Fi is not ready".into())).is_err() { return }
                continue
            };
            let mut trouble = String::new();
            let result = match ask {
                Some(Ask::Join(name, word)) => r.networks().and_then(|all| {
                    let Some(n) = all.iter().find(|n| n.name == name) else { trouble = "This network is gone".into(); return Ok(()) };
                    if !r.join(&name, &word, n.lock)? { trouble = if n.lock == Lock::Open { "Could not join".into() } else { "Could not join. Is the password right?".into() } }
                    last = None;
                    Ok(())
                }),
                _ => Ok(()),
            };
            // it may still be busy with the search before
            if searching { let _ = r.ask("SCAN"); }
            match result.and_then(|_| r.networks()) {
                Ok(now) => if last.as_ref() != Some(&now) || !trouble.is_empty() {
                    if news.send(News::Networks(now.clone(), trouble)).is_err() { return }
                    last = Some(now);
                },
                Err(e) => {
                    eprintln!("Wi-Fi does not answer: {e}");
                    radio = None;
                    if news.send(News::Networks(vec![], "Could not join".into())).is_err() { return }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_networks() {
        let text = "bssid / frequency / signal level / flags / ssid\n00:00:00:00:00:01\t2412\t-80\t[WPA2-PSK-CCMP][ESS]\tHome\n00:00:00:00:00:02\t5180\t-50\t[WPA2-PSK-CCMP][ESS]\tHome\n\
            00:00:00:00:00:03\t2412\t-65\t[ESS]\tCaf\\xc3\\xa9 \\\"1\\\"\n00:00:00:00:00:04\t2412\t-65\t[WPA2-EAP-CCMP][ESS]\tWork\n00:00:00:00:00:05\t2412\t-65\t[ESS]\t\n00:00:00:00:00:06\t2412\t-65\t[ESS]\t\\x00\\x00\nbroken";
        let mut all = found(text);
        all.sort_by_key(|n| n.name.clone());
        assert_eq!(all.iter().map(|n| (n.name.as_str(), n.bars, n.lock)).collect::<Vec<_>>(), [("Café \"1\"", 2, Lock::Open), ("Home", 3, Lock::Password), ("Work", 2, Lock::Other)]);
        assert!(fits("12345678") && !fits("1234567") && !fits("1234567\n8") && !fits(&"a".repeat(64)));
    }
    #[test]
    fn keeps_networks_for_the_next_start() {
        use std::os::unix::fs::PermissionsExt;
        let file = std::env::temp_dir().join(format!("turnmere-wpa-{}", std::process::id()));
        fs::write(&file, "ctrl_interface=/run/wpa\nnetwork={\n ssid=\"Home\"\n psk=\"old word\"\n}\nnetwork={\n ssid=\"Work\"\n psk=\"stays here\"\n}\n").unwrap();
        keep(&file, "Home", Some("new \"word\"")).unwrap();
        keep(&file, "Café", None).unwrap();
        keep(&file, "Home", Some("newest word")).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        fs::remove_file(&file).unwrap();
        assert_eq!(text, "ctrl_interface=/run/wpa\nnetwork={\n ssid=\"Work\"\n psk=\"stays here\"\n}\nnetwork={\n ssid=436166c3a9\n key_mgmt=NONE\n scan_ssid=1\n}\n\
            network={\n ssid=486f6d65\n psk=\"newest word\"\n scan_ssid=1\n}\n");
        assert_eq!(mode, 0o600);
    }
}
