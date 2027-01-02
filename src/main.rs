//! Turnmere: the music player's screens, its songs and its sound.
mod alarm;
mod bluetooth;
mod jellyfin;
mod keep;
mod library;
mod loved;
mod pieces;
mod radio;
mod raise;
mod server;
mod share;
mod torch;
mod wifi;

use jellyfin::{Arrival, Server};
use library::{Cover, Found, Library, Source, LARGE};
use loved::Loved;
use radio::{Flow, Station};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink};
use server::Ask;
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, Timer, TimerMode, VecModel};
use std::{cell::RefCell, collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}, rc::Rc, sync::{atomic::{AtomicBool, Ordering}, mpsc::Sender, Arc}, net::TcpListener, time::{Duration, Instant}};

slint::include_modules!();

type Tune = Box<dyn rodio::Source + Send>;
type Failure = Box<dyn std::error::Error + Send + Sync>;

/// What the threads beside the screen report.
pub enum News {
    /// songs in the folder, the covers of their albums, and the size of all files
    Files(Vec<Found>, Vec<(String, Cover)>, u64),
    /// signed in, or out again with the reason
    Signed(Option<Server>, String),
    Songs(Vec<Found>),
    Trouble(String),
    /// the server's songs that are saved on the phone, those still to come, and why it stopped
    Kept { songs: Vec<Found>, waiting: HashSet<String>, trouble: &'static str, bytes: u64 },
    Small(String, Cover),
    /// for the song with this number
    Tune(u64, Result<(Tune, Option<Arrival>, Option<Flow>), Failure>),
    /// what the radio list has for these words; nothing if it is out of reach
    Stations(String, Option<Vec<Station>>),
    /// the picture of the station with this number
    Air(u64, Cover),
    /// the server knows about this heart now
    Told(String, bool),
    Large(u64, Cover),
    /// what is in reach, and why the last try failed
    Devices(Vec<bluetooth::Device>, String),
    Networks(Vec<wifi::Network>, String),
    /// these headphones took the volume, and do it themselves from now on
    Own(String),
    /// the volume was changed on the headphones
    Level(i32),
    Button(bluetooth::Button),
}

/// The sound card and the song on it. Opened at the first song, so the player also starts without sound.
#[derive(Default)]
struct Sound {
    out: Option<(OutputStream, Sink)>,
    loaded: bool,
    /// counts the songs, so that an answer for an earlier one is recognized
    number: u64,
    loading: bool,
    /// a song from the server that is still coming in
    arrival: Option<Arrival>,
    /// a radio station
    flow: Option<Flow>,
    /// waits until enough has come in
    short: bool,
    jump: Option<i32>,
    /// the sound card still tells where the last song was, until the next one sounds
    fresh: bool,
    /// how much had come in, and when that last changed
    seen: (usize, Option<Instant>),
    /// headphones have their own volume: what suits the small speaker is far too loud in an ear
    ears: bool,
    other: Option<i32>,
    /// the headphones do the volume themselves
    own: bool,
    /// the volume they were last told, and when
    told: Option<(i32, Instant)>,
}

impl Sound {
    fn strength(&self, volume: i32) -> f32 { if self.own { 1. } else { loudness(volume) } }
}

impl Sound {
    /// Stops what plays and waits for the next song.
    fn clear(&mut self) -> u64 {
        // the sound card may be waiting for a part of the old song that never comes
        if let Some(a) = self.arrival.take() { a.cancel() }
        self.flow = None;
        if let Some((_, sink)) = &self.out { sink.stop() }
        self.fresh = true;
        (self.loaded, self.loading, self.short, self.jump, self.seen) = (false, false, false, None, (0, None));
        self.number += 1;
        self.number
    }
    fn play(&mut self, tune: Tune, arrival: Option<Arrival>, flow: Option<Flow>, volume: i32) -> Result<(), Failure> {
        self.loading = false;
        if self.out.is_none() {
            // not open_default_stream: without the headphones it would take the speaker, out loud
            let mut stream = OutputStreamBuilder::from_default_device()?.with_error_callback(|_| {
                // headphones that went away make this come thousands of times, until they leave the list
                std::thread::sleep(Duration::from_millis(200));
            }).open_stream_or_fallback()?;
            stream.log_on_drop(false);
            let sink = Sink::connect_new(stream.mixer());
            self.out = Some((stream, sink));
        }
        let sink = &self.out.as_ref().unwrap().1;
        sink.set_volume(self.strength(volume));
        sink.append(tune);
        (self.arrival, self.flow) = (arrival, flow);
        self.loaded = true;
        Ok(())
    }
    fn sink(&self) -> Option<&Sink> { self.out.as_ref().map(|o| &o.1).filter(|_| self.loaded) }
    fn pos(&mut self) -> Duration {
        let now = self.out.as_ref().map_or(Duration::ZERO, |o| o.1.get_pos());
        // a new song begins near zero
        self.fresh &= now.as_secs() >= 3;
        if self.fresh { Duration::ZERO } else { now }
    }
    fn busy(&self) -> bool { self.loading || self.short || self.jump.is_some() }
    /// Keeps the sound card away from parts that are not there yet: it would fall silent, and the screen with it.
    fn settle(&mut self, playing: bool, length: i32) {
        let pos = self.pos().as_secs_f32();
        let Some((_, sink)) = self.out.as_ref().filter(|_| self.loaded) else { return };
        if let Some(a) = &self.arrival {
            let (got, over) = a.got();
            if over { self.arrival = None; self.short = false }
            else {
                if got != self.seen.0 || self.seen.1.is_none() { self.seen = (got, Some(Instant::now())) }
                let ahead = a.part() * length as f32 - pos;
                self.short = ahead < if self.short { 8. } else { 2. };
                // nothing came for a while: what is there still plays, then the song ends
                if self.seen.1.is_some_and(|t| t.elapsed().as_secs() > 20) { a.cancel() }
            }
        }
        if let Some(f) = &self.flow {
            let (ahead, over) = f.ahead();
            self.short = !over && ahead < if self.short { 3. } else { 0.3 };
        }
        // jumping reads from anywhere in the song, so all of it has to be there
        if self.arrival.is_none() {
            if let Some(to) = self.jump.take() {
                self.fresh = false;
                if let Err(e) = sink.try_seek(Duration::from_secs(to.max(0) as u64)) { eprintln!("cannot seek: {e}") }
            }
        }
        if playing && !self.short && self.jump.is_none() { sink.play() } else { sink.pause() }
    }
}

#[link(name = "asound")]
extern "C" {
    fn snd_config_update_free_global() -> std::ffi::c_int;
}

/// Tells ALSA where sound goes from now on: Bluetooth headphones, or the phone's speaker.
fn route(headphones: Option<&str>) {
    let text = headphones.map_or(String::new(), |a| format!("pcm.!default {{ type plug slave.pcm {{ type bluealsa device \"{a}\" profile \"a2dp\" }} }}\n"));
    let file = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".asoundrc");
    if let Err(e) = fs::write(file, text) { eprintln!("cannot choose the speaker: {e}") }
}

/// Opens the sound card again after `route`, and goes on where the song was.
fn reopen(app: &Turnmere, sound: &RefCell<Sound>) {
    let deck = app.global::<Deck>();
    let active = { let s = sound.borrow(); s.loaded || s.loading };
    let live = deck.get_live();
    let at = deck.get_position();
    sound.borrow_mut().clear();
    sound.borrow_mut().out = None;
    // ALSA reads its settings once, and would go on with the old way.
    // Safe: only this thread opens sound cards, and the last one was just closed
    unsafe { snd_config_update_free_global(); }
    let ears = deck.get_output() > 0;
    if ears != sound.borrow().ears {
        let mut s = sound.borrow_mut();
        let now = s.other.replace(deck.get_volume()).unwrap_or(40);
        s.ears = ears;
        deck.set_volume(now);
    }
    { let mut s = sound.borrow_mut(); s.own = false; s.told = None; }
    eprintln!("sound to the {}, volume {}", if ears { "headphones" } else { "speaker" }, deck.get_volume());
    if live { if deck.get_playing() { deck.invoke_retune() } }
    else if active && deck.get_current() >= 0 {
        deck.invoke_start(deck.get_current());
        if at > 0 { sound.borrow_mut().jump = Some(at) }
    }
}

/// The song at `at` first, and the others after it in an order that `seed` decides.
fn mix(mut queue: Vec<i32>, at: usize, seed: u64) -> Vec<i32> {
    if at >= queue.len() { return queue }
    queue.swap(0, at);
    let mut x = seed | 1;
    for i in (2..queue.len()).rev() {
        (x ^= x << 13, x ^= x >> 7, x ^= x << 17);
        queue.swap(i, 1 + (x % i as u64) as usize);
    }
    queue
}

/// The text before the last `tail` letters, and those letters.
fn cut(text: &str, tail: i32) -> (&str, &str) {
    let at = text.char_indices().rev().nth((tail.max(1) - 1) as usize).map_or(0, |(i, _)| i);
    text.split_at(if tail <= 0 { text.len() } else { at })
}

fn file(path: &Path) -> Result<Tune, Failure> {
    let file = fs::File::open(path)?;
    let length = file.metadata()?.len();
    Ok(Box::new(Decoder::builder().with_data(std::io::BufReader::new(file)).with_byte_len(length).with_seekable(true).build()?))
}

/// Opens a song. This can take seconds, so it runs beside the screen.
fn open(song: &Source, server: Option<&Server>, kept: &Path) -> Result<(Tune, Option<Arrival>, Option<Flow>), Failure> {
    match song {
        Source::File(path) => Ok((file(path)?, None, None)),
        Source::Remote(id) => {
            if let Some(tune) = keep::place(kept, id).and_then(|p| file(&p).ok()) { return Ok((tune, None, None)) }
            let server = server.ok_or("not signed in")?;
            let stream = |converted| -> Result<(Tune, Option<Arrival>, Option<Flow>), Failure> {
                let mut stream = server.open(id, converted).map_err(|t| t.text())?;
                let length = match stream.length { Some(l) => l, None => stream.whole()? };
                let arrival = stream.arrival();
                let tune = Decoder::builder().with_data(stream).with_byte_len(length).with_seekable(true).build()?;
                Ok((Box::new(tune), Some(arrival), None))
            };
            stream(false).or_else(|e| { eprintln!("{e}, asking for MP3"); stream(true) })
        }
    }
}

/// Ears hear steps, not amounts: half way feels half as loud.
fn loudness(volume: i32) -> f32 { (volume.clamp(0, 100) as f32 / 100.).powi(3) }

fn ints(v: Vec<i32>) -> ModelRc<i32> { ModelRc::new(VecModel::from(v)) }

fn shade(c: [u8; 3], light: f32) -> Color {
    let top = c.iter().copied().max().unwrap().max(1) as f32;
    let f = |v: u8| (v as f32 / top * 255. * light) as u8;
    Color::from_rgb_u8(f(c[0]), f(c[1]), f(c[2]))
}

/// A cover the screen can draw, and its color.
#[derive(Clone)]
struct Art { image: Image, color: [u8; 3] }

impl From<Cover> for Art {
    fn from(c: Cover) -> Self { Art { image: Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&c.rgba, c.size, c.size)), color: c.color } }
}

/// An album, or a radio station, in the colors of its cover.
fn sheet(name: &str, artist: &str, songs: Vec<i32>, art: &Art) -> Album {
    let accent = art.color.map(|v| (v as u16 / 2 + 128) as u8);
    Album { name: name.into(), artist: artist.into(), songs: ints(songs), cover: art.image.clone(),
        top: shade(art.color, 0.34), bottom: shade(art.color, 0.1), accent: Color::from_rgb_u8(accent[0], accent[1], accent[2]) }
}

/// The stations on the two pages, and the list you listen to, so that next and previous go through it.
#[derive(Default)]
struct Dial { popular: Vec<Station>, found: Vec<Station>, list: Vec<Station>, at: usize,
    /// connecting again after the station broke off: how often, and when it last played
    tries: u32, since: Option<Instant> }

impl Dial {
    /// Your stations first, then the popular ones.
    fn page(&self, loved: &Loved) -> Vec<Station> {
        loved.stations.iter().chain(self.popular.iter().filter(|p| !loved.stations.iter().any(|l| l.url == p.url))).cloned().collect()
    }
    fn show(&self, app: &Turnmere, loved: &Loved) {
        let rows = |all: &[Station]| ModelRc::new(VecModel::from(all.iter().map(|s| Channel { name: s.name.as_str().into(), detail: s.detail.as_str().into(), loved: loved.stations.iter().any(|l| l.url == s.url) }).collect::<Vec<_>>()));
        let deck = app.global::<Deck>();
        deck.set_stations(rows(&self.page(loved)));
        deck.set_own_stations(loved.stations.len() as i32);
        deck.set_found_stations(rows(&self.found));
    }
    fn now(&self) -> Option<&Station> { self.list.get(self.at) }
}

/// The alarm rings: it gets louder, and makes sure that something sounds.
struct Ring { began: Instant, before: i32, heard: Instant, tone: bool }
const QUIET: i32 = 35;

/// The songs as they are shown, and where they came from.
#[derive(Default)]
struct Shelf {
    lib: Library,
    files: Vec<Found>,
    remote: Vec<Found>,
    /// songs of the server that are saved on the phone, and the ids of those still to come
    saved: Vec<Found>,
    waiting: HashSet<String>,
    art: HashMap<String, Art>,
    playing: Option<Source>,
}

impl Shelf {
    fn row(&self, a: &library::Album) -> Album {
        sheet(&a.name, &a.artist, a.songs.clone(), self.art.get(&a.key(&self.lib)).unwrap_or(&Art { image: Image::default(), color: [40, 50, 66] }))
    }

    /// Saved songs the server did not name: it is out of reach, or you signed out.
    fn extra(&self) -> Vec<&Found> {
        let there: HashSet<&Source> = self.remote.iter().map(|f| &f.source).collect();
        self.saved.iter().filter(|f| !there.contains(&f.source)).collect()
    }

    /// The server's songs of an album, or all of them.
    fn of_server(&self, album: Option<usize>) -> HashSet<&str> {
        let all = self.lib.tracks.iter().filter(|t| album.is_none_or(|a| t.album == a));
        all.filter_map(|t| match &t.source { Source::Remote(id) => Some(id.as_str()), Source::File(_) => None }).collect()
    }

    /// Shows how much of each album is saved.
    fn mark(&self, app: &Turnmere) {
        let saved: HashSet<&str> = self.saved.iter().map(keep::id).collect();
        let (mut all, mut albums) = (Keep::default(), vec![Keep::default(); self.lib.albums.len()]);
        for t in &self.lib.tracks {
            let Source::Remote(id) = &t.source else { continue };
            for k in [&mut all, &mut albums[t.album]] { k.total += 1; k.saved += saved.contains(id.as_str()) as i32; k.waiting += self.waiting.contains(id) as i32; }
        }
        app.global::<Deck>().set_keep_all(all);
        app.global::<Deck>().set_keeps(ModelRc::new(VecModel::from(albums)));
    }

    /// The list of favourites, in the order of their titles.
    fn show_loved(&self, app: &Turnmere, loved: &Loved, music: &Path) {
        app.global::<Deck>().set_loved(ints(self.lib.by_title.iter().copied().filter(|&i| loved.has(&loved::key(&self.lib.tracks[i as usize].source, music))).collect()));
    }

    /// Sorts everything again and shows it. What plays, its queue and the open album stay, whatever their new numbers are.
    /// False when the song that plays is gone.
    fn show(&mut self, app: &Turnmere) -> bool {
        let deck = app.global::<Deck>();
        let new = library::arrange(self.files.iter().chain(&self.remote).chain(self.extra()).cloned().collect());
        let old = std::mem::replace(&mut self.lib, new);
        let lib = &self.lib;
        let numbers: HashMap<&Source, i32> = lib.tracks.iter().enumerate().map(|(i, t)| (&t.source, i as i32)).collect();
        let current = self.playing.as_ref().and_then(|p| numbers.get(p)).copied();
        let queue: Vec<i32> = deck.get_queue().iter().filter_map(|i| numbers.get(&old.tracks.get(i as usize)?.source).copied()).collect();
        let straight: Vec<i32> = deck.get_straight().iter().filter_map(|i| numbers.get(&old.tracks.get(i as usize)?.source).copied()).collect();
        let at = current.and_then(|c| queue.iter().position(|&i| i == c));

        // an open album or artist page follows its subject, or closes
        let (trail, subjects) = (deck.get_trail(), deck.get_subjects());
        for step in 12..24 {
            let subject = subjects.row_data(step).unwrap_or(0) as usize;
            let now = match trail.row_data(step) {
                // about the whole server, not one album
                Some(Page::Keep) if subjects.row_data(step) == Some(-1) => continue,
                Some(Page::Album | Page::Keep) => old.albums.get(subject).and_then(|o| lib.albums.iter().position(|a| (&a.group, &a.name, &a.artist) == (&o.group, &o.name, &o.artist))),
                Some(Page::Artist) => old.artists.get(subject).and_then(|o| lib.artists.iter().position(|a| a.0 == o.0)),
                _ => continue,
            };
            if let Some(now) = now { subjects.set_row_data(step, now as i32) }
            else {
                if deck.get_music_left() >= step as i32 { deck.set_music_left(12) }
                if deck.get_depth() >= step as i32 { deck.set_depth(12) }
            }
        }

        let albums: Vec<Album> = lib.albums.iter().map(|a| self.row(a)).collect();
        let artists: Vec<Artist> = lib.artists.iter().map(|(name, songs)| Artist {
            name: name.as_str().into(), detail: if songs.len() == 1 { "1 song".into() } else { format!("{} songs", songs.len()).into() },
            cover: albums[lib.tracks[songs[0] as usize].album].cover.clone(), songs: ints(songs.clone()),
        }).collect();
        let songs: Vec<Song> = lib.tracks.iter().map(|t| Song { title: t.title.as_str().into(), artist: t.artist.as_str().into(), album: t.album as i32, seconds: t.seconds }).collect();
        deck.set_current(-1);
        deck.set_albums(ModelRc::new(VecModel::from(albums)));
        deck.set_songs(ModelRc::new(VecModel::from(songs)));
        deck.set_artists(ModelRc::new(VecModel::from(artists)));
        deck.set_by_title(ints(lib.by_title.clone()));
        deck.set_found(ints(lib.search(&deck.get_query())));
        deck.set_straight(ints(if at.is_some() { straight } else { lib.by_title.clone() }));
        deck.set_queue(ints(if at.is_some() { queue } else { lib.by_title.clone() }));
        deck.set_at(at.unwrap_or(0) as i32);
        deck.set_current(current.unwrap_or(-1));
        self.mark(app);
        let gone = self.playing.is_some() && current.is_none();
        if gone { self.playing = None }
        !gone
    }

    /// A cover came in: only its rows change.
    fn hang(&mut self, app: &Turnmere, key: String, cover: Cover) {
        self.art.insert(key.clone(), cover.into());
        let deck = app.global::<Deck>();
        for (i, a) in self.lib.albums.iter().enumerate().filter(|(_, a)| a.key(&self.lib) == key) {
            let row = self.row(a);
            for (n, (_, songs)) in self.lib.artists.iter().enumerate() {
                if self.lib.tracks[songs[0] as usize].album == i {
                    if let Some(mut artist) = deck.get_artists().row_data(n) { artist.cover = row.cover.clone(); deck.get_artists().set_row_data(n, artist) }
                }
            }
            deck.get_albums().set_row_data(i, row);
        }
    }
}

/// Saved as "Theme=Light" lines: a setting that moves or disappears does no harm.
fn save(app: &Turnmere, sound: &RefCell<Sound>, file: &Path, last: &mut String) {
    let options = app.global::<Options>();
    let mut text = {
        let deck = app.global::<Deck>();
        // the volume of the headphones is not for the speaker
        let volume = if deck.get_ringing() { deck.get_usual_volume() } else { let s = sound.borrow(); if s.ears { s.other.unwrap_or(40) } else { deck.get_volume() } };
        format!("volume={}\nlight={}\nalarm={}\nalarm at={}\nalarm days={}\nalarm music={}\nalarm name={}\nserver={}\nuser={}\nsetup={}\n", volume, deck.get_light(),
            deck.get_alarm_on() as i32, deck.get_alarm_at(), deck.get_alarm_days(), deck.get_alarm_music(), deck.get_alarm_name(), deck.get_server(), deck.get_user(), deck.get_setup() as i32)
    };
    for (setting, value) in options.get_settings().iter().zip(options.get_chosen().iter()) {
        // a sleep timer does not outlive the evening
        if setting.options.row_count() > 0 && setting.name != "Sleep timer" {
            if let Some(choice) = setting.options.row_data(value as usize) { text += &format!("{}={}\n", setting.name, choice) }
        }
    }
    if text == *last { return }
    let new = file.with_extension("new");
    match fs::write(&new, &text).and_then(|_| fs::rename(&new, file)) {
        Ok(()) => *last = text,
        Err(e) => eprintln!("cannot save settings: {e}"),
    }
}

fn restore(app: &Turnmere, file: &Path) {
    // no settings yet: the first start
    let Ok(text) = fs::read_to_string(file) else { app.global::<Deck>().invoke_begin_setup(); return };
    if text.lines().any(|l| l == "setup=1") { app.global::<Deck>().invoke_begin_setup() }
    let options = app.global::<Options>();
    let (settings, chosen) = (options.get_settings(), options.get_chosen());
    for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
        if name == "volume" { if let Ok(v) = value.parse::<i32>() { app.global::<Deck>().set_volume(v.clamp(0, 100)) } }
        if name == "light" { if let Ok(v) = value.parse::<i32>() { app.global::<Deck>().set_light(v.clamp(5, 100)) } }
        if name == "alarm" { app.global::<Deck>().set_alarm_on(value == "1") }
        if name == "alarm at" { if let Ok(v) = value.parse::<i32>() { app.global::<Deck>().set_alarm_at(v.clamp(0, 1439)) } }
        if name == "alarm days" { if let Ok(v) = value.parse::<i32>() { app.global::<Deck>().set_alarm_days(v.clamp(0, 2)) } }
        if name == "alarm music" { app.global::<Deck>().set_alarm_music(value.into()) }
        if name == "alarm name" { app.global::<Deck>().set_alarm_name(value.into()) }
        // the password is never kept, only the key the server gives for it, see server.rs
        if name == "server" { app.global::<Deck>().set_server(value.into()) }
        if name == "user" { app.global::<Deck>().set_user(value.into()) }
        for (i, setting) in settings.iter().enumerate().filter(|(_, s)| s.name == name) {
            if let Some(at) = setting.options.iter().position(|o| o == value) { chosen.set_row_data(i, at as i32) }
        }
    }
}

/// The phone's light goes from 0 to 2047; eyes need finer steps at the dark end.
fn brightness(light: i32) -> i32 { 30 + (2017. * (light.clamp(5, 100) as f32 / 100.).powf(1.7)) as i32 }

/// The switch of a radio: "wlan" or "bluetooth".
fn switch(kind: &str) -> Option<PathBuf> {
    fs::read_dir("/sys/class/rfkill").ok()?.flatten().map(|e| e.path())
        .find(|p| fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == kind))
}

/// -1: not there, 0: off, 1: on, 2: connected
fn radio(kind: &str) -> i32 {
    let Some(switch) = switch(kind) else { return -1 };
    let blocked = |n| fs::read_to_string(switch.join(n)).is_ok_and(|v| v.trim() == "1");
    if blocked("soft") || blocked("hard") { return 0 }
    let linked = kind == "wlan" && fs::read_dir("/sys/class/net").is_ok_and(|d| d.flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("wl") && fs::read_to_string(e.path().join("operstate")).is_ok_and(|s| s.trim() == "up")));
    if linked { 2 } else { 1 }
}

fn first_in(class: &str) -> Option<PathBuf> {
    fs::read_dir(format!("/sys/class/{class}")).ok()?.flatten().map(|e| e.path()).next()
}

/// Reads the music folder again whenever something in it changes.
fn watch(music: PathBuf, news: Sender<News>) {
    std::thread::spawn(move || {
        let (mut last, mut before, mut known) = (None, None, HashSet::new());
        loop {
            let files = library::listing(&music);
            // while songs are still being copied it waits for the last one
            let quiet = before.as_ref().is_none_or(|b| *b == files);
            before = Some(files.clone());
            if quiet && last.as_ref() != Some(&files) {
                let found = library::scan(&files);
                // one cover for each album, and only once
                let lib = library::arrange(found.clone());
                let covers = lib.albums.iter().map(|a| (a, a.key(&lib))).filter(|(_, key)| known.insert(key.clone())).map(|(a, key)| {
                    let picture = library::picture(Path::new(&key));
                    (key, library::cover(picture.as_deref(), &a.name, library::SMALL))
                }).collect();
                if news.send(News::Files(found, covers, files.iter().map(|f| f.1).sum())).is_err() { return }
                last = Some(files);
            }
            std::thread::sleep(Duration::from_secs(4));
        }
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // turnmere MUSIC-FOLDER [--phone]: only the phone's own run may touch its screen light
    let mut args = std::env::args().skip(1);
    let music = PathBuf::from(args.next().unwrap_or_else(|| "music".into()));
    let phone = args.next().as_deref() == Some("--phone");
    let settings = std::env::var_os("TURNMERE_SETTINGS").map_or_else(|| music.join(".turnmere"), PathBuf::from);
    // for https; fails only if it was done before. ring builds for the phone without extra tools
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let app = Turnmere::new()?;
    restore(&app, &settings);

    let shelf = Rc::new(RefCell::new(Shelf::default()));
    let sound = Rc::new(RefCell::new(Sound::default()));
    let server = Rc::new(RefCell::new(None::<Server>));
    let (news, receive) = std::sync::mpsc::channel::<News>();
    let (ask, asked) = std::sync::mpsc::channel::<Ask>();
    let deck = app.global::<Deck>();
    // hidden, so the music folder does not show these songs a second time
    let kept = music.join(".jellyfin");
    let (hold, held) = std::sync::mpsc::channel::<keep::Ask>();
    keep::run(kept.clone(), held, news.clone());
    deck.on_keep({
        let (app, shelf, server) = (app.as_weak(), shelf.clone(), server.clone());
        move |album, what| {
            let mut shelf = shelf.borrow_mut();
            let ids: HashSet<String> = shelf.of_server(usize::try_from(album).ok()).into_iter().map(String::from).collect();
            // the answer can take a moment, the screen does not wait for it
            let ask = if what == 0 {
                let Some(server) = server.borrow().clone() else { return };
                let here: HashSet<&str> = shelf.saved.iter().map(keep::id).collect();
                // in album order, as you would listen to them
                let found: HashMap<&Source, &Found> = shelf.remote.iter().map(|f| (&f.source, f)).collect();
                let songs: Vec<Found> = shelf.lib.tracks.iter().filter_map(|t| found.get(&t.source)).filter(|f| ids.contains(keep::id(f)) && !here.contains(keep::id(f))).map(|f| (*f).clone()).collect();
                shelf.waiting.extend(songs.iter().map(|f| keep::id(f).to_string()));
                keep::Ask::Save(server, songs)
            } else {
                shelf.waiting.retain(|i| !ids.contains(i));
                if what == 1 { keep::Ask::Stop(ids) } else { keep::Ask::Remove(ids) }
            };
            shelf.mark(&app.unwrap());
            let _ = hold.send(ask);
        }
    });

    deck.on_start({
        let (app, shelf, sound, server, news, kept) = (app.as_weak(), shelf.clone(), sound.clone(), server.clone(), news.clone(), kept.clone());
        move |index| {
            let (app, mut shelf, mut sound) = (app.unwrap(), shelf.borrow_mut(), sound.borrow_mut());
            let Some(track) = shelf.lib.tracks.get(index as usize).cloned() else { return };
            let album = shelf.lib.albums[track.album].clone();
            shelf.playing = Some(track.source.clone());
            let number = sound.clear();
            sound.loading = true;
            let deck = app.global::<Deck>();
            if let Some(art) = shelf.art.get(&album.key(&shelf.lib)) { deck.set_cover(art.image.clone()) } else { deck.set_cover(Image::default()) }
            let (server, news, kept) = (server.borrow().clone(), news.clone(), kept.clone());
            std::thread::spawn(move || {
                let _ = news.send(News::Tune(number, open(&track.source, server.as_ref(), &kept)));
                let picture = match &track.source {
                    Source::File(path) => library::picture(path),
                    Source::Remote(_) => keep::picture(&kept, &album.group).or_else(|| server.filter(|_| album.picture).and_then(|s| s.cover(&album.group, LARGE))),
                };
                let _ = news.send(News::Large(number, library::cover(picture.as_deref(), &album.name, LARGE)));
            });
        }
    });
    let loved = Rc::new(RefCell::new(Loved::load(settings.with_extension("favourites"))));
    let dial = Rc::new(RefCell::new(Dial::default()));
    dial.borrow().show(&app, &loved.borrow());
    deck.on_love({
        let (app, shelf, loved, dial, ask, music) = (app.as_weak(), shelf.clone(), loved.clone(), dial.clone(), ask.clone(), music.clone());
        move || {
            let app = app.unwrap();
            let (shelf, mut loved, dial) = (shelf.borrow(), loved.borrow_mut(), dial.borrow());
            if app.global::<Deck>().get_live() {
                if let Some(s) = dial.now() { loved.turn_station(s); dial.show(&app, &loved) }
            } else if let Some(song) = &shelf.playing {
                let on = loved.turn(&loved::key(song, &music));
                if let Source::Remote(id) = song { let _ = ask.send(Ask::Love(id.clone(), on)); }
                shelf.show_loved(&app, &loved, &music);
            }
        }
    });
    let (look, looked) = std::sync::mpsc::channel::<String>();
    radio::run(looked, news.clone());
    deck.on_look({
        let app = app.as_weak();
        move |words| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            // the popular ones stay for as long as the player runs
            if words.is_empty() && deck.get_stations().row_count() > deck.get_own_stations() as usize { return }
            deck.set_radio_note("Looking for stations…".into());
            // not what the last search found
            if words.starts_with(radio::LANGUAGE) { deck.set_found_stations(Default::default()) }
            let _ = look.send(words.trim().into());
        }
    });
    deck.on_tune({
        let (app, loved, dial) = (app.as_weak(), loved.clone(), dial.clone());
        move |found, index| {
            { let mut d = dial.borrow_mut(); d.list = if found { d.found.clone() } else { d.page(&loved.borrow()) }; (d.at, d.tries) = (index as usize, 0); }
            app.unwrap().global::<Deck>().invoke_retune();
        }
    });
    deck.on_tune_step({
        let (app, dial) = (app.as_weak(), dial.clone());
        move |by| {
            { let mut d = dial.borrow_mut(); let n = d.list.len().max(1) as i32; (d.at, d.tries) = ((d.at as i32 + by).rem_euclid(n) as usize, 0); }
            app.unwrap().global::<Deck>().invoke_retune();
        }
    });
    deck.on_retune({
        let (app, shelf, sound, dial, news) = (app.as_weak(), shelf.clone(), sound.clone(), dial.clone(), news.clone());
        move || {
            let app = app.unwrap();
            let Some(station) = dial.borrow().now().cloned() else { return };
            shelf.borrow_mut().playing = None;
            let number = { let mut s = sound.borrow_mut(); let n = s.clear(); s.loading = true; n };
            let deck = app.global::<Deck>();
            // the picture stays when the same station connects again
            if !deck.get_live() || deck.get_on_air().name != station.name.as_str() {
                let art = Art::from(library::cover(None, &station.name, LARGE));
                deck.set_on_air(sheet(&station.name, &station.detail, vec![], &art));
                deck.set_cover(art.image);
            }
            deck.set_current(-1);
            deck.set_live(true);
            deck.set_seeking(false);
            deck.set_problem("".into());
            deck.set_playing(true);
            let news = news.clone();
            std::thread::spawn(move || {
                let _ = news.send(News::Tune(number, radio::open(&station).map(|(tune, flow)| (tune, None, Some(flow)))));
                if let Some(p) = radio::picture(&station) { let _ = news.send(News::Air(number, library::cover(Some(&p), &station.name, LARGE))); }
            });
        }
    });
    let ring = Rc::new(RefCell::new(None::<Ring>));
    deck.on_ring({
        let (app, shelf, server, loved, dial, ring, music) = (app.as_weak(), shelf.clone(), server.clone(), loved.clone(), dial.clone(), ring.clone(), music.clone());
        move || {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            // nobody sleeps with headphones in reach of an ear: the phone itself has to sound
            if deck.get_output() > 0 { deck.invoke_use_output(0) }
            *ring.borrow_mut() = Some(Ring { began: Instant::now(), before: deck.get_volume(), heard: Instant::now(), tone: false });
            deck.set_usual_volume(deck.get_volume());
            deck.set_volume(QUIET);
            let (wanted, chance) = (deck.get_alarm_music().to_string(), chrono::Local::now().timestamp_micros() as u64);
            if let Some(s) = wanted.strip_prefix("station:").and_then(|id| loved.borrow().stations.iter().find(|s| s.id == id).cloned()) {
                { let mut d = dial.borrow_mut(); (d.list, d.at, d.tries) = (vec![s], 0, 0); }
                deck.invoke_retune();
                return
            }
            let queue = {
                let (shelf, loved) = (shelf.borrow(), loved.borrow());
                let saved: HashSet<&Source> = shelf.saved.iter().map(|f| &f.source).collect();
                let online = server.borrow().is_some() && deck.get_wifi() == 2;
                let plays = |i: &i32| match &shelf.lib.tracks[*i as usize].source { Source::File(_) => true, s => online || saved.contains(s) };
                let all = || mix(shelf.lib.by_title.iter().copied().filter(plays).collect(), 0, chance);
                let album = shelf.lib.albums.iter().find(|a| wanted == format!("album:{}\t{}", a.name, a.artist)).map(|a| a.songs.iter().copied().filter(plays).collect::<Vec<_>>());
                let chosen = album.unwrap_or_else(|| all().into_iter().filter(|&i| wanted != "favourites" || loved.has(&loved::key(&shelf.lib.tracks[i as usize].source, &music))).collect());
                if chosen.is_empty() { all() } else { chosen }
            };
            if !queue.is_empty() { deck.invoke_play_from(ints(queue), 0) }
        }
    });
    deck.on_hush({
        let (app, sound, ring) = (app.as_weak(), sound.clone(), ring.clone());
        move || {
            let app = app.unwrap();
            let Some(r) = ring.borrow_mut().take() else { return };
            sound.borrow_mut().clear();
            app.global::<Deck>().set_playing(false);
            app.global::<Deck>().set_volume(r.before);
        }
    });
    // what the alarm can play, in the order of its page: see wakes in store.slint
    deck.on_wake_to({
        let (app, shelf, loved) = (app.as_weak(), shelf.clone(), loved.clone());
        move |row| {
            let app = app.unwrap();
            let (deck, shelf, loved) = (app.global::<Deck>(), shelf.borrow(), loved.borrow());
            let (music, name) = match row as usize {
                0 => ("songs".into(), "Any songs".into()),
                1 => ("favourites".into(), "Favourite songs".into()),
                n => match loved.stations.get(n - 2) {
                    Some(s) => (format!("station:{}", s.id), s.name.clone()),
                    None => match shelf.lib.albums.get(n - 2 - loved.stations.len()) { Some(a) => (format!("album:{}\t{}", a.name, a.artist), a.name.clone()), None => return },
                },
            };
            deck.set_alarm_music(music.into());
            deck.set_alarm_name(name.into());
        }
    });
    let torch = RefCell::new(None::<torch::Torch>);
    deck.set_torch(phone && torch::Torch::there());
    deck.on_shine(move |on| { let mut t = torch.borrow_mut(); *t = None; if on { *t = torch::Torch::light() } t.is_some() });
    deck.on_hold({
        let (app, sound) = (app.as_weak(), sound.clone());
        move |on| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            // a station goes on without you: pause lets go of it, play meets it where it is then
            if deck.get_live() { if on { deck.invoke_retune() } else { sound.borrow_mut().clear(); } return }
            let ended = { let s = sound.borrow(); !s.loading && s.sink().is_none_or(|s| s.empty()) };
            // play after the last song ended starts it again
            if on && ended { deck.set_problem("".into()); deck.invoke_start(deck.get_current()) }
            else { sound.borrow_mut().settle(on, deck.get_song().seconds) }
        }
    });
    deck.on_jump({
        let (app, sound) = (app.as_weak(), sound.clone());
        move |seconds| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            let mut sound = sound.borrow_mut();
            sound.jump = Some(seconds);
            sound.settle(deck.get_playing(), deck.get_song().seconds);
        }
    });
    deck.on_search({
        let (app, shelf) = (app.as_weak(), shelf.clone());
        move |query| app.unwrap().global::<Deck>().set_found(ints(shelf.borrow().lib.search(&query)))
    });
    deck.on_mix(|queue, at| ints(mix(queue.iter().collect(), at as usize, chrono::Local::now().timestamp_micros() as u64)));
    deck.on_place(|queue, song| queue.iter().position(|s| s == song).unwrap_or(0) as i32);
    deck.on_before(|text, tail| cut(&text, tail).0.into());
    deck.on_insert(|text, tail, new| { let (a, b) = cut(&text, tail); format!("{a}{new}{b}").into() });
    deck.on_chop(|text, tail| { let (a, b) = cut(&text, tail); let mut a = a.to_string(); a.pop(); (a + b).into() });
    deck.on_sign_in({
        let (app, ask) = (app.as_weak(), ask.clone());
        move |typed, name, password| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            match jellyfin::address(&typed) {
                Some(base) => { let _ = ask.send(Ask::In { base, name: name.trim().into(), password: password.into() }); }
                None => { deck.set_server_state(0); deck.set_server_text("This address does not look right".into()) }
            }
        }
    });
    deck.on_sign_out({ let ask = ask.clone(); move || { let _ = ask.send(Ask::Out); } });

    deck.on_radio({
        let app = app.as_weak();
        move |wifi, on| {
            let kind = if wifi { "wlan" } else { "bluetooth" };
            // on a computer this only shows its state
            if let (true, Some(s)) = (phone, switch(kind)) {
                if let Err(e) = fs::write(s.join("soft"), if on { "0" } else { "1" }) { eprintln!("cannot switch {kind}: {e}") }
            }
            let (app, state) = (app.unwrap(), radio(kind));
            if wifi { app.global::<Deck>().set_wifi(state) } else { app.global::<Deck>().set_bluetooth(state) }
        }
    });

    // a computer's own Wi-Fi and Bluetooth are not the preview's business
    let (air, air_asked) = std::sync::mpsc::channel();
    let (blue, blue_asked) = std::sync::mpsc::channel();
    if phone {
        route(None);
        wifi::run(air_asked, news.clone());
        bluetooth::run(blue_asked, news.clone());
    }
    app.on_searching({
        let (air, blue) = (air.clone(), blue.clone());
        move |wifi, bluetooth| { let _ = (air.send(wifi::Ask::Search(wifi)), blue.send(bluetooth::Ask::Search(bluetooth))); }
    });
    deck.on_join({
        let app = app.as_weak();
        move |name, word| {
            if word.is_empty() || wifi::fits(&word) { let _ = air.send(wifi::Ask::Join(name.into(), word.into())); }
            else { app.unwrap().global::<Deck>().invoke_joined("A Wi-Fi password has 8 to 63 plain letters".into()) }
        }
    });
    deck.on_use_device({ let blue = blue.clone(); move |address| { let _ = blue.send(bluetooth::Ask::Use(address.into())); } });
    deck.on_forget_device({ let blue = blue.clone(); move |address| { let _ = blue.send(bluetooth::Ask::Forget(address.into())); } });
    // the headphones that can play now, in the order of the list of speakers
    let ready = Rc::new(RefCell::new(Vec::<String>::new()));
    deck.on_use_output({
        let (app, sound, ready) = (app.as_weak(), sound.clone(), ready.clone());
        move |index| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            if index == deck.get_output() { return }
            deck.set_output(index);
            route(ready.borrow().get((index - 1) as usize).map(String::as_str));
            reopen(&app, &sound);
        }
    });

    // the folder is read beside the screen, and again when something in it changes
    watch(music.clone(), news.clone());
    let sharing = Rc::new(RefCell::new(None::<Arc<AtomicBool>>));
    deck.on_share({
        let (app, sharing, music) = (app.as_weak(), sharing.clone(), music.clone());
        move |on| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            if let Some(old) = sharing.take() { old.store(false, Ordering::SeqCst) }
            deck.set_share_at("".into());
            if !on { return }
            let Some(ip) = share::address() else { return };
            let started = share::code().and_then(|code| {
                // the one before may need a moment to let go of the port
                let listener = (0..5).find_map(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(60)) } TcpListener::bind((ip.as_str(), share::PORT)).ok() }).ok_or(std::io::ErrorKind::AddrInUse)?;
                let on = Arc::new(AtomicBool::new(true));
                share::run(listener, music.clone(), code.clone(), on.clone())?;
                Ok((code, on))
            });
            match started {
                Ok((code, on)) => { *sharing.borrow_mut() = Some(on); deck.set_share_code(code.into()); deck.set_share_at(format!("http://{ip}:{}", share::PORT).into()) }
                Err(e) => eprintln!("cannot share the music folder: {e}"),
            }
        }
    });
    // a kernel next to the music can be started again without a computer, see phone/start-player.sh
    deck.set_returns(phone && Path::new("/boot/Image").exists());
    deck.on_leave({
        let app = app.as_weak();
        move |again| {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            if deck.get_playing() { deck.invoke_toggle() }
            app.invoke_changed_something();
            // the program outside the player's own little world does it, and only on the phone
            let asked = if phone { fs::write("/run/wpa/leave", if again { "again" } else { "ios" }) } else { Err(std::io::ErrorKind::Unsupported.into()) };
            if let Err(e) = asked { eprintln!("cannot restart: {e}"); deck.set_leaving(false) }
        }
    });
    server::run(settings.with_extension("server"), asked, news);

    let (light, battery) = (first_in("backlight").filter(|_| phone), Some(PathBuf::from("/sys/class/power_supply/battery")));
    let battery = battery.filter(|b| b.exists());
    let apply = {
        let (app, sound, mut last, mut shown) = (app.as_weak(), sound.clone(), String::new(), None);
        move || {
            let app = app.unwrap();
            save(&app, &sound, &settings, &mut last);
            let deck = app.global::<Deck>();
            let want = (deck.get_dark(), brightness(deck.get_light()));
            if let (Some(light), true) = (&light, shown != Some(want)) {
                let result = fs::write(light.join("brightness"), want.1.to_string()).and_then(|_| fs::write(light.join("bl_power"), if want.0 { "4" } else { "0" }));
                if let Err(e) = result { eprintln!("cannot set the screen light: {e}") }
                shown = Some(want);
            }
        }
    };
    let apply = Rc::new(RefCell::new(apply));
    app.on_changed_something({ let apply = apply.clone(); move || (apply.borrow_mut())() });

    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(250), {
        let app = app.as_weak();
        let (mut ticks, began, mut counted) = (0u32, Instant::now(), 0);
        let mut minute = chrono::Local::now().naive_local();
        let (sensor, mut raise, mut plugged) = (raise::Sensor::find(), raise::Raise::default(), None);
        // the connection broke during the song with the number `last`
        let (mut broken, mut last, mut warned) = (false, 0, false);
        // the size of the files, and of the saved songs
        let mut sizes = (0, 0);
        move || {
            let app = app.unwrap();
            let deck = app.global::<Deck>();
            for news in receive.try_iter().take(40) {
                let mut shelf = shelf.borrow_mut();
                let mut changed = false;
                // where sound goes from now on
                let mut switch = None;
                let mut button = None;
                match news {
                    News::Files(files, covers, bytes) => {
                        sizes.0 = bytes;
                        for (key, cover) in covers { shelf.art.insert(key, cover.into()); }
                        shelf.files = files;
                        changed = true;
                    }
                    News::Kept { songs, waiting, trouble, bytes } => {
                        sizes.1 = bytes;
                        deck.set_keep_trouble(trouble.into());
                        let before: Vec<Found> = shelf.extra().into_iter().cloned().collect();
                        (shelf.saved, shelf.waiting) = (songs, waiting);
                        changed = shelf.extra().into_iter().ne(&before);
                        shelf.mark(&app);
                    }
                    News::Songs(songs) => {
                        deck.set_server_text(format!("Signed in to {} as {}.\n\n{}", deck.get_server().trim_start_matches("https://"), deck.get_user(), match songs.len() { 0 => "This server has no music yet. Check that its music library has songs, and scan it there.".into(), 1 => "1 song.".into(), n => format!("{n} songs.") }).into());
                        changed = shelf.remote != songs;
                        let mut loved = loved.borrow_mut();
                        loved.learn(&songs);
                        // hearts from when the server was out of reach
                        for (id, on) in &loved.untold { let _ = ask.send(Ask::Love(id.clone(), *on)); }
                        shelf.remote = songs;
                    }
                    News::Signed(Some(new), _) => {
                        deck.set_server(new.base.as_str().into());
                        deck.set_user(new.name.as_str().into());
                        deck.set_secret("".into());
                        deck.set_server_state(2);
                        deck.set_server_text("Signed in. Looking for music…".into());
                        *server.borrow_mut() = Some(new);
                    }
                    News::Signed(None, why) => {
                        deck.set_server_state(0);
                        deck.set_server_text(why.into());
                        *server.borrow_mut() = None;
                        changed |= !shelf.remote.is_empty();
                        shelf.remote.clear();
                    }
                    News::Networks(all, problem) => {
                        let joined = all.iter().find(|n| n.joined).map(|n| n.name.as_str()).unwrap_or("");
                        deck.set_wifi_name(joined.into());
                        if !problem.is_empty() || deck.get_busy() == joined { deck.invoke_joined(problem.into()) }
                        deck.set_networks(ModelRc::new(VecModel::from(all.into_iter().map(|n| Network {
                            name: n.name.into(), bars: n.bars, known: n.known, joined: n.joined, lock: match n.lock { wifi::Lock::Open => 0, wifi::Lock::Password => 1, wifi::Lock::Other => 2 },
                        }).collect::<Vec<_>>())));
                    }
                    News::Devices(all, problem) => {
                        deck.set_busy("".into());
                        deck.set_radio_text(problem.into());
                        let now: Vec<&bluetooth::Device> = all.iter().filter(|d| d.ready).collect();
                        let speaker = deck.get_outputs().row_data(0).unwrap();
                        let line = app.global::<Lines>().get_headphones();
                        let used = ready.borrow().get((deck.get_output() - 1) as usize).cloned();
                        // headphones that just connected are what you want to hear
                        let new = now.iter().find(|d| !ready.borrow().contains(&d.address)).map(|d| d.address.clone());
                        let want = new.or(used.clone().filter(|u| now.iter().any(|d| d.address == *u)));
                        *ready.borrow_mut() = now.iter().map(|d| d.address.clone()).collect();
                        deck.set_outputs(ModelRc::new(VecModel::from(std::iter::once(speaker)
                            .chain(now.iter().map(|d| Output { name: d.name.as_str().into(), detail: "".into(), line: line.clone() })).collect::<Vec<_>>())));
                        deck.set_output(want.as_ref().and_then(|w| now.iter().position(|d| d.address == *w)).map_or(0, |i| i as i32 + 1));
                        if want != used {
                            // without the headphones the music stops instead of sounding out loud
                            if want.is_none() { deck.set_playing(false) }
                            switch = Some(want);
                        }
                        deck.set_devices(ModelRc::new(VecModel::from(all.into_iter().map(|d| Device {
                            name: d.name.into(), address: d.address.into(), paired: d.paired, connected: d.ready,
                        }).collect::<Vec<_>>())));
                    }
                    News::Own(address) => if ready.borrow().get((deck.get_output() - 1) as usize) == Some(&address) { sound.borrow_mut().own = true },
                    News::Level(volume) => {
                        let mut s = sound.borrow_mut();
                        // right after the slider moved this is only its echo
                        if s.own && deck.get_volume() != volume && s.told.is_none_or(|t| t.1.elapsed() > Duration::from_secs(2)) {
                            // keep `told` in step, or the change would go back to the headphones
                            s.told = s.told.map(|t| (volume, t.1));
                            deck.set_volume(volume);
                            deck.set_volume_shown(true);
                        }
                    }
                    News::Button(b) => button = Some(b),
                    News::Told(id, on) => loved.borrow_mut().told(&id, on),
                    News::Stations(words, found) => {
                        let page = words.is_empty();
                        // the answer to what was typed before
                        if !page && !words.starts_with(radio::LANGUAGE) && words != deck.get_tune_query().trim() { continue }
                        deck.set_radio_note(match &found { None => "Can't reach the list of stations. Is the Wi-Fi on?", Some(s) if s.is_empty() => "No station found", _ => "" }.into());
                        let mut dial = dial.borrow_mut();
                        if page { dial.popular = found.unwrap_or_default() } else { dial.found = found.unwrap_or_default() }
                        dial.show(&app, &loved.borrow());
                    }
                    News::Air(number, cover) => if number == sound.borrow().number && deck.get_live() {
                        let (art, air) = (Art::from(cover), deck.get_on_air());
                        deck.set_cover(art.image.clone());
                        deck.set_on_air(sheet(&air.name, &air.artist, vec![], &art));
                    },
                    News::Trouble(text) => deck.set_server_text(text.into()),
                    News::Small(key, cover) => shelf.hang(&app, key, cover),
                    News::Large(number, cover) => if number == sound.borrow().number { deck.set_cover(Art::from(cover).image) },
                    News::Tune(number, tune) => {
                        let mut sound = sound.borrow_mut();
                        if number != sound.number { continue }
                        let result = tune.and_then(|(tune, arrival, flow)| sound.play(tune, arrival, flow, deck.get_volume()));
                        sound.loading = false;
                        if let Err(e) = result {
                            eprintln!("cannot play: {e}");
                            deck.set_playing(false);
                            deck.set_problem(if deck.get_live() { "Can't play this station" } else { "Can't play this song" }.into());
                        }
                    }
                }
                let songs = match shelf.files.len() + shelf.saved.len() { 0 => "No songs yet".into(), n => format!("{n} song{}, {}", if n == 1 { "" } else { "s" }, share::size(sizes.0 + sizes.1)) };
                if deck.get_songs_size() != songs.as_str() { deck.set_songs_size(songs.into()) }
                if changed && !shelf.show(&app) { sound.borrow_mut().clear(); deck.set_playing(false) }
                if changed { shelf.show_loved(&app, &loved.borrow(), &music) }
                // starting a song needs the shelf: whatever can do that comes below, never in the match above
                drop(shelf);
                if let Some(to) = switch { route(to.as_deref()); reopen(&app, &sound) }
                match button {
                    Some(bluetooth::Button::Next) => deck.invoke_next(),
                    Some(bluetooth::Button::Previous) => deck.invoke_previous(),
                    Some(bluetooth::Button::Toggle) => deck.invoke_toggle(),
                    Some(bluetooth::Button::Play) => if !deck.get_playing() { deck.invoke_toggle() },
                    Some(bluetooth::Button::Pause) => if deck.get_playing() { deck.invoke_toggle() },
                    None => {}
                }
            }
            // real time, so a busy moment does not make the timers slow
            while counted < began.elapsed().as_secs() { counted += 1; deck.invoke_second() }
            let now = chrono::Local::now().naive_local();
            if deck.get_alarm_on() && !deck.get_ringing() && alarm::due(minute, now, deck.get_alarm_at(), deck.get_alarm_days()) {
                if deck.get_alarm_days() == 2 { deck.set_alarm_on(false) }
                deck.invoke_start_ringing();
            }
            minute = now;
            deck.set_loved_now(if deck.get_live() { dial.borrow().now().is_some_and(|s| loved.borrow().stations.iter().any(|l| l.url == s.url)) }
                else { shelf.borrow().playing.as_ref().is_some_and(|p| loved.borrow().has(&loved::key(p, &music))) });
            // one volume for the slider and the headphones
            if let (Some(address), mut s) = (ready.borrow().get((deck.get_output() - 1) as usize), sound.borrow_mut()) {
                let want = deck.get_volume();
                if s.told.is_none_or(|t| t.0 != want) { s.told = Some((want, Instant::now())); let _ = blue.send(bluetooth::Ask::Level(address.clone(), want)); }
            }
            let (mut ended, volume) = (false, sound.borrow().strength(deck.get_volume()));
            {
                let mut sound = sound.borrow_mut();
                if sound.number != last { (broken, last) = (false, sound.number) }
                broken |= sound.arrival.as_ref().is_some_and(|a| a.lost());
                sound.settle(deck.get_playing(), deck.get_song().seconds);
                deck.set_loading(sound.busy());
                let pos = sound.pos().as_secs() as i32;
                if let Some(s) = sound.sink() {
                    if s.volume() != volume { s.set_volume(volume) }
                    if deck.get_playing() {
                        ended = s.empty();
                        if !ended && sound.jump.is_none() && !deck.get_live() { deck.set_position(pos) }
                    }
                }
            }
            if ended && deck.get_live() {
                let mut d = dial.borrow_mut();
                // one that played for a while deserves new tries
                if d.since.is_none_or(|t| t.elapsed().as_secs() > 60) { d.tries = 0 }
                (d.tries, d.since) = (d.tries + 1, Some(Instant::now()));
                let again = d.tries <= 3;
                drop(d);
                if again { deck.invoke_retune() } else { deck.set_playing(false); deck.set_problem("The station stopped".into()) }
            }
            else if ended && broken { deck.set_playing(false); deck.set_problem("Connection lost".into()) }
            else if ended { deck.invoke_ended() }
            let mut over = false;
            if let Some(r) = ring.borrow_mut().as_mut() {
                let past = r.began.elapsed().as_secs_f32();
                // as loud as you had it, but never too soft to wake you
                let loudest = r.before.max(70);
                deck.set_volume(QUIET + ((loudest - QUIET) as f32 * (past / 60.).min(1.)) as i32);
                let mut s = sound.borrow_mut();
                let sounds = deck.get_playing() && !s.busy() && s.sink().is_some_and(|k| !k.empty() && !k.is_paused());
                if sounds { r.heard = Instant::now() }
                // the music does not come: an alarm must never stay silent
                else if !r.tone && r.heard.elapsed() > Duration::from_secs(12) {
                    eprintln!("the alarm's music does not play, here is the tone");
                    s.clear();
                    match s.play(alarm::tone(), None, None, deck.get_volume()) { Ok(()) => { r.tone = true; deck.set_live(false); deck.set_playing(true) } Err(e) => { eprintln!("no sound: {e}"); r.heard = Instant::now() } }
                }
                over = past > 1200.;
            }
            if over { deck.invoke_end_ringing(false) }
            if ticks % 4 == 0 {
                let now = chrono::Local::now();
                let options = app.global::<Options>();
                let twelve = options.get_chosen().row_data(options.get_format() as usize) == Some(1);
                deck.set_time_text(now.format(if twelve { "%-I:%M" } else { "%H:%M" }).to_string().into());
                deck.set_half_text(if twelve { now.format("%p").to_string().into() } else { "".into() });
                deck.set_date_text(now.format("%A, %B %-d").to_string().into());
                (apply.borrow_mut())();
            }
            if ticks == 0 || ticks % 4 == 0 && deck.get_page() == Page::Storage {
                let room = share::space(&music);
                deck.set_room_free(share::size(room.free).into());
                deck.set_room_total(share::size(room.total).into());
                deck.set_room_used(1. - room.free as f32 / room.total.max(1) as f32);
                deck.set_lasting(room.lasting);
            }
            // the address is only right in this network
            if ticks % 8 == 0 && deck.get_share_at() != "" && share::address().is_none_or(|ip| deck.get_share_at() != format!("http://{ip}:{}", share::PORT)) { deck.invoke_share(false) }
            if ticks % 8 == 0 { deck.set_wifi(radio("wlan")); deck.set_bluetooth(if deck.get_outputs().row_count() > 1 { 2 } else { radio("bluetooth") }) }
            if !deck.get_dark() { raise = raise::Raise::default() }
            else if app.global::<Options>().get_chosen().row_data(app.global::<Options>().get_raise() as usize) == Some(1) {
                if sensor.as_ref().and_then(|s| s.read()).is_some_and(|g| raise.look(g)) { deck.invoke_wake() }
            }
            // the cable went in or out
            let cable = ticks % 4 == 0 && { let now = fs::read_to_string("/sys/class/power_supply/lightning/online").ok(); let new = plugged.as_ref().is_some_and(|p| *p != now); plugged = Some(now); new };
            if cable { deck.invoke_wake() }
            if ticks % 40 == 0 || cable {
                if let Some(b) = &battery {
                    let read = |n: &str| fs::read_to_string(b.join(n)).unwrap_or_default().trim().to_string();
                    deck.set_battery(read("capacity").parse().unwrap_or(-1));
                    deck.set_charging(matches!(read("status").as_str(), "Charging" | "Full"));
                    let low = (0..=3).contains(&deck.get_battery()) && !deck.get_charging();
                    if low && !warned { deck.invoke_low() }
                    warned = low;
                }
            }
            ticks = ticks.wrapping_add(1);
        }
    });
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_every_song_once() {
        let all: Vec<i32> = (0..50).collect();
        let mixed = mix(all.clone(), 7, 12345);
        assert_eq!(mixed[0], 7);
        assert_ne!(mixed, mix(all.clone(), 7, 54321));
        let mut sorted = mixed; sorted.sort();
        assert_eq!(sorted, all);
        assert_eq!((mix(vec![], 0, 1), mix(vec![3], 0, 1), mix(vec![3, 4], 1, 1)), (vec![], vec![3], vec![4, 3]));
    }

    #[test]
    fn cuts_at_the_cursor() {
        assert_eq!(cut("añb", 0), ("añb", ""));
        assert_eq!(cut("añb", 2), ("a", "ñb"));
        assert_eq!(cut("añb", 3), ("", "añb"));
        assert_eq!(cut("añb", 9), ("", "añb"));
        assert_eq!(cut("", 1), ("", ""));
    }
}
