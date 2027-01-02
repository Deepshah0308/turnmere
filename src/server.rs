//! Keeps the sign-in to the music server, and brings its songs and covers, beside the screen.
use crate::{jellyfin::{Server, Trouble}, library::{self, Found, SMALL}, News};
use std::{collections::HashSet, fs, io::Write, os::unix::fs::OpenOptionsExt, path::{Path, PathBuf}, sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError}, time::Duration};

pub enum Ask { In { base: String, name: String, password: String }, Out, /** a song got a heart, or lost it */ Love(String, bool) }

fn load(file: &Path) -> Option<Server> {
    let text = fs::read_to_string(file).ok()?;
    let mut lines = text.lines().map(String::from);
    let mut next = || lines.next().filter(|l| !l.is_empty());
    Some(Server::new(next()?, next()?, next()?, next()?, next()?))
}

/// The key opens the whole account, so only the owner may read the file. The password is not in it.
fn store(file: &Path, s: &Server) -> std::io::Result<()> {
    let _ = fs::remove_file(file);
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)?;
    writeln!(f, "{}\n{}\n{}\n{}\n{}", s.base, s.name, s.user, s.token, s.device)
}

pub fn run(file: PathBuf, asked: Receiver<Ask>, news: Sender<News>) {
    std::thread::spawn(move || {
        let mut server = load(&file);
        if let Some(s) = &server { let _ = news.send(News::Signed(Some(s.clone()), String::new())); }
        let mut wait = Duration::ZERO;
        let began = std::time::Instant::now();
        let (mut known, mut covers) = (HashSet::new(), Vec::<Found>::new());
        loop {
            let ask = if covers.is_empty() { asked.recv_timeout(if server.is_some() { wait } else { Duration::from_secs(3600) }) }
                else { asked.try_recv().map_err(|e| if e == TryRecvError::Empty { RecvTimeoutError::Timeout } else { RecvTimeoutError::Disconnected }) };
            let sent = match ask {
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(Ask::In { base, name, password }) => {
                    let device = fs::read_to_string("/proc/sys/kernel/random/uuid").unwrap_or_default().trim().to_string();
                    match Server::sign_in(&base, &name, &password, &device) {
                        Ok(s) => {
                            if let Err(e) = store(&file, &s) { eprintln!("cannot keep the sign-in: {e}") }
                            (known, covers, wait) = (HashSet::new(), vec![], Duration::ZERO);
                            server = Some(s.clone());
                            news.send(News::Signed(Some(s), String::new()))
                        }
                        Err(t) => news.send(News::Signed(None, t.text().into())),
                    }
                }
                Ok(Ask::Love(song, on)) => match server.as_ref().map(|s| s.love(&song, on)) {
                    // a song the server does not have any more needs no heart
                    Some(Ok(()) | Err(Trouble::Strange)) => news.send(News::Told(song, on)),
                    // later: whoever asked keeps it in mind
                    _ => continue,
                },
                Ok(Ask::Out) => {
                    let _ = fs::remove_file(&file);
                    covers.clear();
                    let gone = server.take();
                    let sent = news.send(News::Signed(None, String::new()));
                    if let Some(s) = gone { s.sign_out() }
                    sent
                }
                Err(RecvTimeoutError::Timeout) => match (&server, covers.pop()) {
                    (None, _) => continue,
                    (Some(s), Some(song)) => {
                        let picture = if song.picture { s.cover(&song.group, SMALL) } else { None };
                        news.send(News::Small(song.group, library::cover(picture.as_deref(), &song.album, SMALL)))
                    }
                    (Some(s), None) => match s.songs() {
                        Ok(songs) => {
                            // new music on the server shows up within a quarter of an hour, the first music sooner
                            wait = Duration::from_secs(if songs.is_empty() { 30 } else { 900 });
                            covers = songs.iter().rev().filter(|f| known.insert(f.group.clone())).cloned().collect();
                            news.send(News::Songs(songs))
                        }
                        Err(Trouble::Refused) => {
                            let _ = fs::remove_file(&file);
                            server = None;
                            news.send(News::Signed(None, "The server signed you out".into()))
                        }
                        // right after a start the Wi-Fi is not there yet
                        Err(t) => { wait = Duration::from_secs(if began.elapsed() < Duration::from_secs(90) { 3 } else { 20 }); news.send(News::Trouble(format!("{}. Trying again…", t.text()))) }
                    },
                },
            };
            if sent.is_err() { return }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jellyfin::tests::pretend;
    use std::{os::unix::fs::PermissionsExt, sync::mpsc::channel};

    #[test]
    fn signs_in_keeps_the_key_and_forgets_it() {
        let at = pretend(vec![("200 OK", r#"{"AccessToken":"k1","User":{"Id":"u1"}}"#.into()),
            ("200 OK", r#"{"Items":[{"Id":"s1","Name":"Aria","Album":"Blue","AlbumId":"a1"}]}"#.into()), ("204 No Content", String::new())]);
        let file = std::env::temp_dir().join(format!("turnmere-test-{}.server", std::process::id()));
        let ((ask, asked), (tell, news)) = (channel(), channel());
        run(file.clone(), asked, tell);
        let next = || news.recv_timeout(Duration::from_secs(5)).unwrap();
        ask.send(Ask::In { base: at, name: "ann".into(), password: "secret".into() }).unwrap();
        assert!(matches!(next(), News::Signed(Some(_), _)));
        assert!(matches!(next(), News::Songs(s) if s.len() == 1));
        assert!(matches!(next(), News::Small(key, _) if key == "a1"));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("k1") && !text.contains("secret"));
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(load(&file).unwrap().token, "k1");
        ask.send(Ask::Out).unwrap();
        assert!(matches!(next(), News::Signed(None, _)));
        assert!(!file.exists());
    }
}
