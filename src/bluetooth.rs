//! Finds, pairs and connects Bluetooth headphones through BlueZ. bluealsa next to it carries the sound.
use crate::News;
use std::{collections::HashSet, io::{BufRead, BufReader, Read}, sync::{atomic::{AtomicBool, Ordering}, Arc}, process::{Child, Command, Stdio}, sync::mpsc::{Receiver, RecvTimeoutError, Sender}, time::Duration};

const RADIO: &str = "/org/bluez/hci0";

pub enum Ask { Search(bool), Use(String), Forget(String),
    /// the volume for these headphones, 0 to 100
    Level(String, i32) }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device { pub address: String, pub name: String, pub audio: bool, pub paired: bool, pub linked: bool,
    /// sound can go there now
    pub ready: bool }

/// "AA:BB:CC:DD:EE:FF" out of ".../dev_AA_BB_CC_DD_EE_FF"
fn address(path: &str) -> Option<String> {
    let a = path.strip_prefix("/org/bluez/hci0/dev_")?;
    (a.len() == 17 && a.bytes().enumerate().all(|(i, b)| if i % 3 == 2 { b == b'_' } else { b.is_ascii_hexdigit() })).then(|| a.replace('_', ":"))
}

fn path(address: &str) -> String { format!("/org/bluez/hci0/dev_{}", address.replace(':', "_")) }

fn bus(to: &str, path: &str, call: &str, args: &[&str], seconds: u32) -> Result<String, String> {
    let out = Command::new("dbus-send").args(["--system", "--print-reply", &format!("--reply-timeout={}", seconds * 1000), &format!("--dest={to}"), path, call]).args(args)
        .stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().into()) }
}

/// Where the sound to these headphones goes, in what dbus-send prints for all of BlueZ's objects.
fn transport<'a>(text: &'a str, address: &str) -> Option<&'a str> {
    let start = path(address) + "/";
    text.split('"').find(|p| p.starts_with(&start) && p.rsplit('/').next().is_some_and(|e| e.len() > 2 && e.starts_with("fd") && e[2..].bytes().all(|b| b.is_ascii_digit())))
}

const OWN: [&str; 2] = ["string:org.bluez.MediaTransport1", "string:Volume"];

/// Headphones count their own volume from 0 to 127, the player from 0 to 100.
fn to_own(volume: i32) -> i32 { (volume.clamp(0, 100) * 127 + 50) / 100 }
fn from_own(own: i32) -> i32 { (own.clamp(0, 127) * 100 + 63) / 127 }

/// The number behind "uint16" in what dbus-send and dbus-monitor print.
fn number(line: &str) -> Option<i32> { line.trim().strip_prefix("variant")?.trim().strip_prefix("uint16")?.trim().parse().ok() }

/// Sets the headphones' own volume. True when they really have it: only then may the player play at its full strength.
/// Some (Powerbeats Pro) begin at 0 and wait for this, others have no volume of their own.
fn set_own(address: &str, volume: i32) -> bool {
    let all = bus("org.bluez", "/", "org.freedesktop.DBus.ObjectManager.GetManagedObjects", &[], 4).unwrap_or_default();
    let Some(t) = transport(&all, address) else { return false };
    let now = || bus("org.bluez", t, "org.freedesktop.DBus.Properties.Get", &OWN, 4).ok().and_then(|s| number(s.lines().last()?));
    let want = to_own(volume);
    // no volume of their own, or they have not told it yet
    let Some(had) = now() else { return false };
    if had != want { let _ = bus("org.bluez", t, "org.freedesktop.DBus.Properties.Set", &[OWN[0], OWN[1], &format!("variant:uint16:{want}")], 4); }
    // some round to their own steps
    now().is_some_and(|n| (n - want).abs() <= 8)
}

/// Tells when the volume is changed on the headphones.
fn listen(news: Sender<News>) {
    std::thread::spawn(move || loop {
        let child = Command::new("dbus-monitor").args(["--system", "type='signal',sender='org.bluez',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',arg0='org.bluez.MediaTransport1'"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        if let Ok(mut child) = child {
            let mut next = false;
            for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
                if let (true, Some(own)) = (next, number(&line)) { if news.send(News::Level(from_own(own))).is_err() { let _ = (child.kill(), child.wait()); return } }
                next = line.trim() == "string \"Volume\"";
            }
            let _ = (child.kill(), child.wait());
        }
        // Bluetooth is not there, or starts later
        std::thread::sleep(Duration::from_secs(10));
    });
}

/// The buttons on the headphones: BlueZ makes a keyboard of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button { Toggle, Play, Pause, Next, Previous }

/// One struct input_event: 16 bytes of time, then kind, code and value.
fn button(event: &[u8; 24]) -> Option<Button> {
    let (kind, code) = (u16::from_le_bytes([event[16], event[17]]), u16::from_le_bytes([event[18], event[19]]));
    if kind != 1 || event[20] != 1 { return None }
    Some(match code { 164 => Button::Toggle, 200 | 207 => Button::Play, 201 | 119 | 166 => Button::Pause, 163 => Button::Next, 165 => Button::Previous, _ => return None })
}

/// Reads the buttons until the headphones are gone.
fn buttons(news: Sender<News>, reading: Arc<AtomicBool>) {
    let found = std::fs::read_dir("/sys/class/input").into_iter().flatten().flatten().find(|d| {
        d.file_name().to_string_lossy().starts_with("event") && std::fs::read_to_string(d.path().join("device/name")).is_ok_and(|n| n.trim().ends_with("(AVRCP)"))
    });
    let Some(mut file) = found.and_then(|d| std::fs::File::open(std::path::Path::new("/dev/input").join(d.file_name())).ok()) else { return };
    if reading.swap(true, Ordering::SeqCst) { return }
    std::thread::spawn(move || {
        let mut event = [0; 24];
        while file.read_exact(&mut event).is_ok() {
            if let Some(b) = button(&event) { if news.send(News::Button(b)).is_err() { break } }
        }
        reading.store(false, Ordering::SeqCst);
    });
}

/// Reads what dbus-send prints for all of BlueZ's objects.
fn devices(text: &str) -> Vec<Device> {
    let (mut all, mut here, mut key) = (Vec::<Device>::new(), false, "");
    for line in text.lines().map(str::trim) {
        let quoted = |l: &'_ str, start: &str| l.strip_prefix(start).and_then(|l| l.trim_start().strip_suffix('"')).map(String::from);
        if let Some(p) = quoted(line, "object path \"") {
            here = address(&p).is_some();
            if let Some(address) = address(&p) { all.push(Device { address, ..Default::default() }) }
            key = "";
        } else if let Some(rest) = line.strip_prefix("string \"") {
            let word = rest.trim_end_matches('"');
            // the same words also appear for parts of a device
            if word.starts_with("org.") { here &= word == "org.bluez.Device1" || all.last().is_some_and(|d| d.name.is_empty()) }
            if here && word.starts_with("0000110b-") { all.last_mut().unwrap().audio = true }
            key = word;
        } else if let (true, Some(value)) = (here, line.strip_prefix("variant").map(str::trim)) {
            let d = all.last_mut().unwrap();
            match key {
                "Alias" => d.name = value.trim_start_matches("string").trim().trim_matches('"').chars().filter(|c| !c.is_control()).take(40).collect(),
                "Icon" => d.audio |= value.contains("\"audio-"),
                "Paired" => d.paired = value == "boolean true",
                "Connected" => d.linked = value == "boolean true",
                _ => {}
            }
        }
    }
    // without a name BlueZ shows the address with dashes
    all.retain(|d| (d.audio || d.paired) && (d.paired || d.name.replace('-', ":") != d.address));
    all
}

fn set(path: &str, interface: &str, name: &str, on: bool) {
    let args = [&format!("string:org.bluez.{interface}"), &format!("string:{name}"), &format!("variant:boolean:{on}")];
    if let Err(e) = bus("org.bluez", path, "org.freedesktop.DBus.Properties.Set", &args.map(String::as_str), 5) { eprintln!("cannot set {name}: {e}") }
}

fn look() -> Vec<Device> {
    const ALL: &str = "org.freedesktop.DBus.ObjectManager.GetManagedObjects";
    let mut all = devices(&bus("org.bluez", "/", ALL, &[], 4).unwrap_or_default());
    if all.iter().any(|d| d.linked) {
        let sound = bus("org.bluealsa", "/org/bluealsa", ALL, &[], 4).unwrap_or_default();
        for d in &mut all { d.ready = d.linked && sound.contains(&format!("dev_{}/a2dp", d.address.replace(':', "_"))) }
    }
    all.sort_by_key(|d| (!d.ready, !d.paired, d.name.to_lowercase()));
    all
}

fn connect(d: &Device) -> Result<(), &'static str> {
    let (p, device) = (path(&d.address), "org.bluez.Device1.");
    if !d.paired {
        // only for this moment: without it the keys are forgotten, and always on strangers could pair
        set(RADIO, "Adapter1", "Pairable", true);
        let paired = bus("org.bluez", &p, &format!("{device}Pair"), &[], 30);
        set(RADIO, "Adapter1", "Pairable", false);
        if let Err(e) = paired {
            eprintln!("cannot pair: {e}");
            if !e.contains("AlreadyExists") { return Err("Pairing did not work. Are the headphones in pairing mode?") }
        }
    }
    // trusted headphones may connect by themselves later
    set(&p, "Device1", "Trusted", true);
    bus("org.bluez", &p, &format!("{device}Connect"), &[], 25).map(|_| ()).map_err(|e| { eprintln!("cannot connect: {e}"); "Could not connect. Are the headphones on?" })
}

pub fn run(asked: Receiver<Ask>, news: Sender<News>) {
    listen(news.clone());
    std::thread::spawn(move || {
        let (mut searching, mut scan, mut last, mut seen) = (false, None::<Child>, None, HashSet::new());
        // the volume the headphones still have to take, and how often to try
        let mut owed = None::<(String, i32, i32)>;
        let reading = Arc::new(AtomicBool::new(false));
        loop {
            let mut trouble = String::new();
            // they tell that they have a volume a moment after connecting
            if let Some((address, volume, left)) = owed.take() {
                if set_own(&address, volume) { if news.send(News::Own(address)).is_err() { return } }
                else if left > 1 { owed = Some((address, volume, left - 1)) }
            }
            let wait = if owed.is_some() { 1 } else if searching { 2 } else if last.as_ref().is_some_and(|l: &Vec<Device>| l.iter().any(|d| d.paired)) { 3 } else { 10 };
            match asked.recv_timeout(Duration::from_secs(wait)) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Ask::Search(on)) => {
                    searching = on;
                    if on { set(RADIO, "Adapter1", "Powered", true) }
                }
                Ok(Ask::Use(address)) => if let Some(d) = look().into_iter().find(|d| d.address == address) {
                    // searching at the same time makes connecting slow
                    if let Some(mut c) = scan.take() { let _ = (c.kill(), c.wait()); }
                    if d.linked { let _ = bus("org.bluez", &path(&address), "org.bluez.Device1.Disconnect", &[], 10); }
                    else if let Err(why) = connect(&d) { trouble = why.into() }
                    last = None;
                },
                Ok(Ask::Level(address, volume)) => { owed = Some((address, volume, 8)); continue }
                Ok(Ask::Forget(address)) => if look().iter().any(|d| d.address == address) {
                    let _ = bus("org.bluez", RADIO, "org.bluez.Adapter1.RemoveDevice", &[&format!("objpath:{}", path(&address))], 10);
                },
            }
            // BlueZ searches as long as the one who asked stays
            let over = scan.as_mut().is_none_or(|c| c.try_wait().map_or(true, |s| s.is_some()));
            if searching && over { scan = Command::new("bluetoothctl").args(["--timeout", "30", "scan", "on"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok() }
            if !searching { if let Some(mut c) = scan.take() { let _ = (c.kill(), c.wait()); } }
            let now = look();
            for d in &now { if d.ready && seen.insert(d.address.clone()) { eprintln!("headphones connected"); } }
            if now.iter().any(|d| d.ready) && !reading.load(Ordering::SeqCst) { buttons(news.clone(), reading.clone()) }
            seen.retain(|a| now.iter().any(|d| d.ready && d.address == *a));
            if last.as_ref() != Some(&now) || !trouble.is_empty() {
                if news.send(News::Devices(now.clone(), trouble)).is_err() { return }
                last = Some(now);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_volume_and_buttons() {
        for v in 0..=100 { assert_eq!(from_own(to_own(v)), v) }
        assert_eq!((to_own(100), from_own(127), from_own(0)), (127, 100, 0));
        assert_eq!(number("         variant             uint16 79"), Some(79));
        assert_eq!(number("   variant   string \"active\""), None);
        let event = |kind: u8, code: u8, value: u8| { let mut e = [0; 24]; (e[16], e[18], e[20]) = (kind, code, value); e };
        assert_eq!(button(&event(1, 200, 1)), Some(Button::Play));
        assert_eq!(button(&event(1, 163, 1)), Some(Button::Next));
        // letting go, and the end of each report
        assert_eq!((button(&event(1, 200, 0)), button(&event(0, 0, 0))), (None, None));
    }

    #[test]
    fn finds_where_the_sound_goes() {
        let text = "object path \"/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01\"\nobject path \"/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01/sep1\"\nobject path \"/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01/sep1/fd5\"";
        assert_eq!(transport(text, "AA:BB:CC:DD:EE:01"), Some("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01/sep1/fd5"));
        assert_eq!(transport(text, "AA:BB:CC:DD:EE:02"), None);
    }

    #[test]
    fn reads_the_list_of_devices() {
        let entry = |address: &str, more: &str| format!("      dict entry(\n         object path \"/org/bluez/hci0/dev_{address}\"\n         array [\n            dict entry(\n               string \"org.freedesktop.DBus.Introspectable\"\n               array [\n               ]\n            )\n            dict entry(\n               string \"org.bluez.Device1\"\n               array [\n{more}               ]\n            )\n         ]\n      )\n");
        let value = |key: &str, v: &str| format!("                  dict entry(\n                     string \"{key}\"\n                     variant                         {v}\n                  )\n");
        let text = entry("AA_BB_CC_DD_EE_01", &(value("Alias", "string \"Ann's headphones\"") + &value("Icon", "string \"audio-headset\"") + &value("Paired", "boolean true") + &value("Connected", "boolean true")))
            + "      dict entry(\n         object path \"/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01/sep1\"\n         array [\n            dict entry(\n               string \"org.bluez.MediaEndpoint1\"\n" + &value("Connected", "boolean false")
            + &entry("AA_BB_CC_DD_EE_02", &(value("Alias", "string \"TV\"") + "                     string \"UUIDs\"\n                     variant                         array [\n                           string \"0000110b-0000-1000-8000-00805f9b34fb\"\n                        ]\n"))
            + &entry("AA_BB_CC_DD_EE_03", &(value("Alias", "string \"A lamp\"") + &value("Paired", "boolean false")))
            + &entry("AA_BB_CC_DD_EE_04", &(value("Alias", "string \"AA-BB-CC-DD-EE-04\"") + &value("Icon", "string \"audio-card\"")));
        let all = devices(&text);
        assert_eq!(all.iter().map(|d| (d.name.as_str(), d.paired, d.linked)).collect::<Vec<_>>(), [("Ann's headphones", true, true), ("TV", false, false)]);
        assert_eq!(all[0].address, "AA:BB:CC:DD:EE:01");
        assert_eq!(path(&all[0].address), "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01");
        for bad in ["/org/bluez/hci0", "/org/bluez/hci0/dev_AA_BB", "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_0g"] { assert_eq!(address(bad), None) }
    }
}
