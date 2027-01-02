//! Favourite songs and stations. Jellyfin keeps the songs too, so a heart set without Wi-Fi is told to it later.
use crate::{jellyfin, library::{Found, Source}, radio::{self, Station}};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}};

#[derive(Default)]
pub struct Loved { file: PathBuf, songs: HashSet<String>,
    /// what the server does not know yet
    pub untold: HashMap<String, bool>,
    pub stations: Vec<Station> }

/// The server's id, or the place in the music folder.
pub fn key(song: &Source, music: &Path) -> String {
    match song { Source::Remote(id) => id.clone(), Source::File(p) => format!("file:{}", p.strip_prefix(music).unwrap_or(p).display()) }
}

impl Loved {
    pub fn load(file: PathBuf) -> Loved {
        let v: Value = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Loved { file,
            songs: v["songs"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(Into::into)).collect(),
            // ids go into addresses
            untold: v["untold"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((jellyfin::id(&json!(k))?, v.as_bool()?))).collect(),
            stations: v["stations"].as_array().into_iter().flatten().filter_map(radio::station).collect() }
    }

    fn store(&self) {
        let text = json!({ "songs": self.songs, "untold": self.untold, "stations": self.stations.iter().map(radio::card).collect::<Vec<_>>() }).to_string();
        let new = self.file.with_extension("favourites-new");
        if let Err(e) = fs::write(&new, text).and_then(|_| fs::rename(&new, &self.file)) { eprintln!("cannot keep the favourites: {e}") }
    }

    pub fn has(&self, key: &str) -> bool { self.songs.contains(key) }

    /// Turns the heart of a song, and says whether it is on now.
    pub fn turn(&mut self, key: &str) -> bool {
        let on = !self.songs.remove(key);
        if on { self.songs.insert(key.into()); }
        if !key.starts_with("file:") { self.untold.insert(key.into(), on); }
        self.store();
        on
    }

    pub fn turn_station(&mut self, s: &Station) {
        let before = self.stations.len();
        self.stations.retain(|o| o.url != s.url);
        if self.stations.len() == before { self.stations.push(s.clone()) }
        self.store();
    }

    /// The server has taken it over, unless it was turned again since.
    pub fn told(&mut self, id: &str, on: bool) { if self.untold.get(id) == Some(&on) { self.untold.remove(id); self.store() } }

    /// Takes over the server's hearts, except where this phone knows better.
    pub fn learn(&mut self, songs: &[Found]) {
        let before = self.songs.clone();
        for f in songs {
            let Source::Remote(id) = &f.source else { continue };
            if self.untold.contains_key(id) { continue }
            if f.loved { self.songs.insert(id.clone()); } else { self.songs.remove(id); }
        }
        if self.songs != before { self.store() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hearts_last_and_agree_with_the_server() {
        let file = std::env::temp_dir().join(format!("turnmere-loved-{}.favourites", std::process::id()));
        let song = |id: &str, on: bool| jellyfin::song(&json!({ "Id": id, "UserData": { "IsFavorite": on } })).unwrap();
        let mut l = Loved::load(file.clone());
        assert!(l.turn("s1") && l.turn("file:a.mp3") && l.turn("s2") && !l.turn("s2"));
        // the server has not heard of them, so it cannot take them back; its own are added
        l.learn(&[song("s1", false), song("s2", true), song("s3", true)]);
        let s = Station { id: "1".into(), name: "Sea".into(), url: "https://a.b".into(), kind: "mp3".into(), speed: 16000, ..Default::default() };
        l.turn_station(&s);
        let mut l = Loved::load(file.clone());
        assert_eq!((l.has("s1"), l.has("s2"), l.has("s3"), l.has("file:a.mp3"), l.untold.len(), l.stations.clone()), (true, false, true, true, 2, vec![s.clone()]));
        // an old answer does not count, the right one does, and then the server decides
        l.told("s1", false); assert_eq!(l.untold.len(), 2);
        l.told("s1", true); l.learn(&[song("s1", false)]);
        assert!(!l.has("s1"));
        l.turn_station(&s);
        assert!(Loved::load(file.clone()).stations.is_empty());
        fs::remove_file(file).unwrap();
    }
}
