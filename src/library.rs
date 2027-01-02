//! Finds the songs in a folder and sorts them, and those of a server, into albums and artists.
use lofty::{file::{AudioFile, TaggedFileExt}, tag::Accessor};
use std::{collections::BTreeMap, path::{Path, PathBuf}, time::SystemTime};

/// Where a song comes from. It also tells two songs apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source { File(PathBuf), Remote(String) }

/// A song as it was found, before sorting.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// the album's artist
    pub owner: String,
    /// disc, track
    pub order: (u32, u32),
    pub seconds: i32,
    /// the server's id of the album, empty for a file
    pub group: String,
    /// the server has a picture of the album
    pub picture: bool,
    /// a favourite on the server
    pub loved: bool,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub album: usize,
    pub seconds: i32,
}

#[derive(Clone, Debug)]
pub struct Album {
    pub name: String,
    pub artist: String,
    pub songs: Vec<i32>,
    pub group: String,
    pub picture: bool,
}

impl Album {
    /// Tells its cover apart: the server's id of the album, or the path of its first song.
    pub fn key(&self, lib: &Library) -> String {
        match &lib.tracks[self.songs[0] as usize].source { Source::File(p) => p.to_string_lossy().into(), Source::Remote(_) => self.group.clone() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub by_title: Vec<i32>,
    /// name, songs in album order
    pub artists: Vec<(String, Vec<i32>)>,
}

/// A square picture with round corners, and its average color.
#[derive(Clone, Debug)]
pub struct Cover { pub size: u32, pub rgba: Vec<u8>, pub color: [u8; 3] }

/// In lists, and on Now playing. In lists they are small: a library can have thousands.
pub const SMALL: u32 = 96;
pub const LARGE: u32 = 272;
const KINDS: [&str; 7] = ["mp3", "flac", "ogg", "m4a", "mp4", "aac", "wav"];
pub type Listing = Vec<(PathBuf, u64, Option<SystemTime>)>;

pub fn is_song(path: &Path) -> bool { path.extension().is_some_and(|e| KINDS.contains(&e.to_string_lossy().to_lowercase().as_str())) }

/// Every song file, so that a change in the folder can be noticed cheaply.
pub fn listing(folder: &Path) -> Listing {
    fn walk(dir: &Path, depth: u8, out: &mut Listing) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            // file_type does not follow links, so nothing outside the folder is read
            let Ok(kind) = entry.file_type() else { continue };
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            if hidden { continue }
            if kind.is_dir() && depth < 6 { walk(&path, depth + 1, out) }
            else if kind.is_file() && is_song(&path) {
                let meta = entry.metadata().ok();
                out.push((path, meta.as_ref().map_or(0, |m| m.len()), meta.and_then(|m| m.modified().ok())));
            }
        }
    }
    let mut out = vec![];
    walk(folder, 0, &mut out);
    out.sort();
    out
}

/// Small pictures look bad as a cover.
pub fn large_enough(data: &[u8]) -> bool {
    image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).is_some_and(|(w, h)| w.min(h) >= 120)
}

/// Without a readable picture it draws one from the name.
pub fn cover(data: Option<&[u8]>, name: &str, size: u32) -> Cover {
    let decoded = data.and_then(|d| {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(d)).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(6000);
        limits.max_image_height = Some(6000);
        limits.max_alloc = Some(120 << 20);
        reader.limits(limits);
        Some(reader.decode().ok()?.resize_to_fill(size, size, image::imageops::FilterType::Triangle).to_rgba8())
    });
    let mut picture = decoded.unwrap_or_else(|| {
        // no picture: a plain ring in a color that stays the same for this album
        let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
        let base = [[38, 92, 104], [120, 52, 70], [126, 84, 34], [74, 62, 134], [44, 98, 66]][hue as usize % 5];
        image::RgbaImage::from_fn(size, size, |x, y| {
            let half = size as f32 / 2.;
            let r = (x as f32 - half).hypot(y as f32 - half) / half;
            let k = if r < 0.16 || (r > 0.51 && r < 0.71) { 1.7 } else { 1. };
            image::Rgba([(base[0] as f32 * k) as u8, (base[1] as f32 * k) as u8, (base[2] as f32 * k) as u8, 255])
        })
    });
    let (mut sum, count) = ([0u64; 3], (size * size) as u64);
    for p in picture.pixels() { for i in 0..3 { sum[i] += p[i] as u64 } }
    // the screen's software drawing cannot round a picture, so it is done here
    let (edge, round) = (size as f32, size as f32 * 0.09);
    for (x, y, p) in picture.enumerate_pixels_mut() {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (dx, dy) = ((round - x).max(x - edge + round).max(0.), (round - y).max(y - edge + round).max(0.));
        p[3] = ((round - dx.hypot(dy) + 0.5).clamp(0., 1.) * 255.) as u8;
    }
    Cover { size, rgba: picture.into_raw(), color: sum.map(|s| (s / count) as u8) }
}

/// The picture inside a song file, or the one lying beside it.
pub fn picture(path: &Path) -> Option<Vec<u8>> {
    lofty::read_from_path(path).ok().and_then(|file| file.tags().iter().find_map(|t| t.pictures().first().map(|p| p.data().to_vec())))
        .or_else(|| ["cover.jpg", "folder.jpg", "cover.png"].iter().find_map(|n| std::fs::read(path.parent()?.join(n)).ok()))
}

pub fn scan(files: &Listing) -> Vec<Found> {
    let mut found = vec![];
    for (path, ..) in files {
        // a damaged file is left out, the rest still shows
        let Ok(file) = lofty::read_from_path(path) else { eprintln!("cannot read {}", path.display()); continue };
        let tag = file.primary_tag().or_else(|| file.first_tag());
        let text = |t: Option<std::borrow::Cow<str>>| t.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let artist = text(tag.and_then(|t| t.artist())).unwrap_or("Unknown artist".into());
        found.push(Found {
            title: text(tag.and_then(|t| t.title())).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into()),
            album: text(tag.and_then(|t| t.album())).unwrap_or("Unknown album".into()),
            owner: text(tag.and_then(|t| t.get_string(&lofty::tag::ItemKey::AlbumArtist)).map(Into::into)).unwrap_or_else(|| artist.clone()),
            order: (tag.and_then(|t| t.disk()).unwrap_or(1), tag.and_then(|t| t.track()).unwrap_or(0)),
            seconds: (file.properties().duration().as_secs() as i32).max(1),
            source: Source::File(path.clone()),
            group: String::new(),
            picture: false,
            loved: false,
            artist,
        });
    }
    found
}

/// Sorts songs from everywhere into one library.
pub fn arrange(mut found: Vec<Found>) -> Library {
    let key = |s: &str| s.to_lowercase();
    found.sort_by_cached_key(|f| (key(&f.album), key(&f.owner), f.group.clone(), f.order, key(&f.title)));
    let mut lib = Library::default();
    let mut artists: BTreeMap<String, (String, Vec<i32>)> = BTreeMap::new();
    for f in found {
        let same = lib.albums.last().is_some_and(|a| a.group == f.group && key(&a.name) == key(&f.album) && (!f.group.is_empty() || key(&a.artist) == key(&f.owner)));
        if !same { lib.albums.push(Album { name: f.album, artist: f.owner, songs: vec![], group: f.group, picture: f.picture }) }
        let index = lib.tracks.len() as i32;
        lib.albums.last_mut().unwrap().songs.push(index);
        artists.entry(key(&f.artist)).or_insert_with(|| (f.artist.clone(), vec![])).1.push(index);
        lib.tracks.push(Track { source: f.source, title: f.title, artist: f.artist, album: lib.albums.len() - 1, seconds: f.seconds });
    }
    lib.by_title = (0..lib.tracks.len() as i32).collect();
    lib.by_title.sort_by_cached_key(|&i| key(&lib.tracks[i as usize].title));
    lib.artists = artists.into_values().collect();
    lib
}

impl Library {
    /// Titles that start with the words first, then titles, artists and albums that contain them.
    pub fn search(&self, query: &str) -> Vec<i32> {
        let q = query.trim().to_lowercase();
        if q.is_empty() { return vec![] }
        let rank = |i: &i32| {
            let t = &self.tracks[*i as usize];
            let title = t.title.to_lowercase();
            if title.starts_with(&q) { 0 }
            else if title.contains(&q) { 1 }
            else if t.artist.to_lowercase().contains(&q) || self.albums[t.album].name.to_lowercase().contains(&q) { 2 }
            else { 3 }
        };
        let mut hits: Vec<i32> = self.by_title.iter().copied().filter(|i| rank(i) < 3).collect();
        hits.sort_by_key(rank);
        hits.truncate(50);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lofty::{config::WriteOptions, tag::{Tag, TagExt, TagType}};

    fn song(dir: &Path, file: &str, tags: Option<(&str, &str, &str, u32)>) {
        let rate = 8000u32;
        let data = vec![0u8; rate as usize * 2 * 3];
        let mut w = b"RIFF".to_vec();
        w.extend((36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        w.extend(rate.to_le_bytes());
        w.extend((rate * 2).to_le_bytes());
        w.extend(b"\x02\0\x10\0data");
        w.extend((data.len() as u32).to_le_bytes());
        w.extend(data);
        std::fs::write(dir.join(file), w).unwrap();
        if let Some((title, artist, album, nth)) = tags {
            let mut tag = Tag::new(TagType::Id3v2);
            tag.set_title(title.into()); tag.set_artist(artist.into()); tag.set_album(album.into()); tag.set_track(nth);
            tag.save_to_path(dir.join(file), WriteOptions::default()).unwrap();
        }
    }

    #[test]
    fn sorts_searches_and_survives_bad_files() {
        let dir = std::env::temp_dir().join(format!("turnmere-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        song(&dir, "1.wav", Some(("Second", "Ann", "Blue", 2)));
        song(&dir, "2.wav", Some(("First", "Ann", "Blue", 1)));
        song(&dir, "sub/3.wav", Some(("Another Second", "Bob", "Amber", 1)));
        song(&dir, "no tags.wav", None);
        std::fs::write(dir.join("broken.mp3"), b"not music").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", dir.join("link.mp3")).unwrap();
        let files = listing(&dir);
        let mut found = scan(&files);
        let made = cover(picture(&dir.join("1.wav")).as_deref(), "Blue", SMALL);
        std::fs::remove_dir_all(&dir).unwrap();
        // the same album on a server stays apart from the files
        found.push(Found { source: Source::Remote("s1".into()), title: "Third".into(), artist: "Ann".into(), album: "Blue".into(), owner: "Ann".into(), order: (1, 1), seconds: 9, group: "a1".into(), picture: true, loved: false });
        let lib = arrange(found);
        assert_eq!(files.len(), 5);
        let titles = |v: &[i32]| v.iter().map(|&i| lib.tracks[i as usize].title.as_str()).collect::<Vec<_>>();
        assert_eq!(titles(&lib.by_title), ["Another Second", "First", "no tags", "Second", "Third"]);
        assert_eq!(lib.albums.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Amber", "Blue", "Blue", "Unknown album"]);
        assert_eq!(titles(&lib.albums[1].songs), ["First", "Second"]);
        assert_eq!(lib.tracks[0].seconds, 3);
        assert_eq!(lib.artists.len(), 3);
        assert_eq!(titles(&lib.search(" SECOND ")), ["Second", "Another Second"]);
        assert_eq!(titles(&lib.search("bob")), ["Another Second"]);
        assert!(lib.search("  ").is_empty());
        assert_eq!(titles(&lib.albums[2].songs), ["Third"]);
        assert_eq!((made.rgba.len(), made.rgba[3]), ((SMALL * SMALL * 4) as usize, 0));
    }
}
