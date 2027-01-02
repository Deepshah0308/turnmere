//! Keeps songs of the music server on the phone, so that they play without it.
use crate::{jellyfin::{self, Server, Trouble}, library::{self, Found, Source, LARGE, SMALL}, share, News};
use std::{collections::{HashSet, VecDeque}, fs, io::{self, Read, Write}, path::{Path, PathBuf}, sync::mpsc::{Receiver, RecvTimeoutError, Sender}, time::Duration};

pub enum Ask { Save(Server, Vec<Found>), /** what is saved already stays */ Stop(HashSet<String>), Remove(HashSet<String>) }

const LIST: &str = "list.json";
const PART: &str = ".part";
const AGAIN: Duration = Duration::from_secs(20);

pub fn id(song: &Found) -> &str { match &song.source { Source::Remote(id) => id, Source::File(_) => "" } }

/// Where a song of the server lies on the phone, if it was saved.
pub fn place(dir: &Path, id: &str) -> Option<PathBuf> { Some(dir.join(id)).filter(|p| p.is_file()) }

pub fn picture(dir: &Path, album: &str) -> Option<Vec<u8>> { fs::read(dir.join(format!("{album}.jpg"))).ok() }

enum Ended { Saved, Unwanted, NoRoom, Lost, Unusable }

struct Keeper { dir: PathBuf, saved: Vec<Found>, queue: VecDeque<(Server, Found)>, trouble: &'static str }

impl Keeper {
    fn new(dir: PathBuf) -> Keeper {
        let list = fs::read(dir.join(LIST)).ok().and_then(|b| serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok()).unwrap_or_default();
        let saved = list.iter().filter_map(jellyfin::song).filter(|f| place(&dir, id(f)).is_some()).collect();
        Keeper { dir, saved, queue: VecDeque::new(), trouble: "" }
    }

    fn store(&self, songs: &[Found]) -> io::Result<()> {
        let (new, text) = (self.dir.join(".list"), serde_json::to_vec(&songs.iter().map(jellyfin::card).collect::<Vec<_>>())?);
        let mut file = fs::File::create(&new)?;
        file.write_all(&text)?;
        file.sync_all()?;
        fs::rename(new, self.dir.join(LIST))
    }

    fn obey(&mut self, ask: Ask) {
        self.trouble = "";
        match ask {
            Ask::Save(server, songs) => {
                let mut here: HashSet<String> = self.saved.iter().chain(self.queue.iter().map(|q| &q.1)).map(|f| id(f).to_string()).collect();
                self.queue.extend(songs.into_iter().filter(|f| here.insert(id(f).to_string())).map(|f| (server.clone(), f)));
            }
            Ask::Stop(ids) => self.queue.retain(|q| !ids.contains(id(&q.1))),
            Ask::Remove(ids) => {
                self.queue.retain(|q| !ids.contains(id(&q.1)));
                let (gone, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.saved).into_iter().partition(|f| ids.contains(id(f)));
                self.saved = left;
                for f in gone {
                    let _ = fs::remove_file(self.dir.join(id(&f)));
                    if !self.saved.iter().any(|s| s.group == f.group) { let _ = fs::remove_file(self.dir.join(format!("{}.jpg", f.group))); }
                }
                if let Err(e) = self.store(&self.saved) { eprintln!("cannot write the list of saved songs: {e}") }
            }
        }
    }

    fn tell(&self, news: &Sender<News>) -> bool {
        let bytes = self.saved.iter().filter_map(|f| fs::metadata(self.dir.join(id(f))).ok()).map(|m| m.len()).sum();
        news.send(News::Kept { songs: self.saved.clone(), waiting: self.queue.iter().map(|q| id(&q.1).to_string()).collect(), trouble: self.trouble, bytes }).is_ok()
    }

    /// Brings the first song of the queue. Questions are answered in between, so Stop does not wait for the end of a song.
    fn fetch(&mut self, asked: &Receiver<Ask>, news: &Sender<News>) -> Ended {
        let Some((server, song)) = self.queue.front().cloned() else { return Ended::Unwanted };
        let part = self.dir.join(PART);
        for converted in [false, true] {
            let (mut from, length) = match server.fetch(id(&song), converted, Some(Duration::from_secs(900))) {
                Ok(f) => f,
                Err(Trouble::Unreachable) => return Ended::Lost,
                Err(_) => continue,
            };
            let room = |more| share::space(&self.dir).free >= share::SPARE + more;
            if !room(length.unwrap_or(0)) { return Ended::NoRoom }
            let Ok(mut file) = fs::File::create(&part) else { return Ended::NoRoom };
            let (mut got, mut bytes) = (0, vec![0; 64 << 10]);
            loop {
                while let Ok(ask) = asked.try_recv() { self.obey(ask); self.tell(news); }
                if self.queue.front().is_none_or(|q| id(&q.1) != id(&song)) { return Ended::Unwanted }
                let n = match from.read(&mut bytes) { Ok(n) => n, Err(_) => return Ended::Lost };
                if n == 0 { break }
                got += n as u64;
                if share::space(&self.dir).free < share::SPARE || file.write_all(&bytes[..n]).is_err() { return Ended::NoRoom }
            }
            if length.is_some_and(|l| l != got) { return Ended::Lost }
            if file.sync_all().is_err() { return Ended::NoRoom }
            // a kind this player cannot read: the same again as MP3
            if crate::file(&part).is_err() { continue }
            if song.picture && picture(&self.dir, &song.group).is_none() {
                if let Some(p) = server.cover(&song.group, LARGE) { let _ = fs::write(self.dir.join(format!("{}.jpg", song.group)), p); }
            }
            self.saved.push(song.clone());
            // the list first: a name without a song is left out at the next start, a song without a name would take room forever
            if self.store(&self.saved).and_then(|_| fs::rename(&part, self.dir.join(id(&song)))).is_err() { self.saved.pop(); return Ended::NoRoom }
            return Ended::Saved;
        }
        Ended::Unusable
    }
}

pub fn run(dir: PathBuf, asked: Receiver<Ask>, news: Sender<News>) {
    std::thread::spawn(move || {
        if let Err(e) = fs::create_dir_all(&dir) { eprintln!("cannot keep songs: {e}") }
        let _ = fs::remove_file(dir.join(PART));
        let mut keeper = Keeper::new(dir);
        let mut albums = HashSet::new();
        for f in &keeper.saved {
            if f.picture && albums.insert(&f.group) { let _ = news.send(News::Small(f.group.clone(), library::cover(picture(&keeper.dir, &f.group).as_deref(), &f.album, SMALL))); }
        }
        let mut wait = Duration::ZERO;
        loop {
            if !keeper.tell(&news) { return }
            let ask = if keeper.queue.is_empty() { asked.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { asked.recv_timeout(wait) };
            wait = Duration::ZERO;
            match ask {
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(ask) => keeper.obey(ask),
                Err(RecvTimeoutError::Timeout) => {
                    let ended = keeper.fetch(&asked, &news);
                    if !matches!(ended, Ended::Saved) { let _ = fs::remove_file(keeper.dir.join(PART)); }
                    match ended {
                        Ended::Saved => { keeper.queue.pop_front(); keeper.trouble = "" }
                        Ended::Unwanted => {}
                        Ended::NoRoom => { keeper.queue.clear(); keeper.trouble = "There is not enough room on the phone." }
                        Ended::Unusable => { keeper.queue.pop_front(); keeper.trouble = "Some songs could not be saved." }
                        // the others get their turn before this one is tried again
                        Ended::Lost => { keeper.queue.rotate_left(1); keeper.trouble = "Can't reach the server. Trying again…"; wait = AGAIN }
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jellyfin::tests::pretend;
    use std::sync::mpsc::channel;

    /// One second of a silent 8 bit WAV; every byte of it is also plain text, as the pretend server wants.
    fn wav() -> String {
        let mut w = b"RIFF\x64\x1f\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x40\x1f\0\0".to_vec();
        w.resize(44 + 8000, 0);
        String::from_utf8(w).unwrap()
    }
    fn song(id: &str) -> Found {
        jellyfin::song(&serde_json::json!({ "Id": id, "Name": format!("Song {id}"), "Artists": ["Ann"], "Album": "Blue", "AlbumId": "a1", "AlbumArtist": "Ann", "ParentIndexNumber": 2, "IndexNumber": 3, "RunTimeTicks": 10_000_000, "AlbumPrimaryImageTag": "t" })).unwrap()
    }

    #[test]
    fn saves_remembers_and_removes() {
        let dir = std::env::temp_dir().join(format!("turnmere-keep-{}", std::process::id()));
        // s1 with the cover; s2 in an unknown kind, then as MP3; s3 is not there at all
        let at = pretend(vec![("200 OK", wav()), ("200 OK", "picture".into()), ("200 OK", "what is this".into()), ("200 OK", wav()), ("404 Not Found", String::new()), ("404 Not Found", String::new())]);
        let server = Server::new(at, "ann".into(), "u1".into(), "k1".into(), "d1".into());
        let ((ask, asked), (tell, news)) = (channel(), channel());
        run(dir.clone(), asked, tell);
        let until = |saved: usize, left: usize| loop {
            if let News::Kept { songs, waiting, trouble, bytes } = news.recv_timeout(Duration::from_secs(5)).unwrap() {
                if (songs.len(), waiting.len()) == (saved, left) { return (songs, trouble, bytes) }
            }
        };
        until(0, 0);
        ask.send(Ask::Save(server.clone(), vec![song("s1"), song("s2"), song("s1"), song("s3")])).unwrap();
        let (songs, trouble, bytes) = until(2, 0);
        assert_eq!((songs, trouble, bytes), (vec![song("s1"), song("s2")], "Some songs could not be saved.", 2 * 8044));
        assert!(picture(&dir, "a1").is_some() && !dir.join(PART).exists());
        // after a restart they are still known, one whose file is gone is not
        assert_eq!(Keeper::new(dir.clone()).saved, [song("s1"), song("s2")]);
        ask.send(Ask::Remove(["s1".to_string()].into())).unwrap();
        until(1, 0);
        assert!(place(&dir, "s1").is_none() && place(&dir, "s2").is_some() && picture(&dir, "a1").is_some());
        fs::remove_file(dir.join("s2")).unwrap();
        assert!(Keeper::new(dir.clone()).saved.is_empty());
        // out of reach: it stays in the queue, until it is stopped
        ask.send(Ask::Save(Server::new("http://127.0.0.1:9".into(), "ann".into(), "u1".into(), "k1".into(), "d1".into()), vec![song("s4")])).unwrap();
        while until(1, 1).1.is_empty() {}
        ask.send(Ask::Stop(["s4".to_string()].into())).unwrap();
        until(1, 0);
        ask.send(Ask::Remove(["s2".to_string()].into())).unwrap();
        until(0, 0);
        assert!(picture(&dir, "a1").is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
