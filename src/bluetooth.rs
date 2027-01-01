//! Finds, pairs and connects Bluetooth headphones through BlueZ. bluealsa next to it carries the sound.
use crate::News;
use std::{collections::HashSet, process::{Child, Command, Stdio}, sync::mpsc::{Receiver, RecvTimeoutError, Sender}, time::Duration};

const RADIO: &str = "/org/bluez/hci0";

pub enum Ask { Search(bool), Use(String), Forget(String) }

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
    std::thread::spawn(move || {
        let (mut searching, mut scan, mut last, mut seen) = (false, None::<Child>, None, HashSet::new());
        loop {
            let mut trouble = String::new();
            let wait = if searching { 2 } else if last.as_ref().is_some_and(|l: &Vec<Device>| l.iter().any(|d| d.paired)) { 3 } else { 10 };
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
                Ok(Ask::Forget(address)) => if look().iter().any(|d| d.address == address) {
                    let _ = bus("org.bluez", RADIO, "org.bluez.Adapter1.RemoveDevice", &[&format!("objpath:{}", path(&address))], 10);
                },
            }
            // BlueZ searches as long as the one who asked stays
            let over = scan.as_mut().is_none_or(|c| c.try_wait().map_or(true, |s| s.is_some()));
            if searching && over { scan = Command::new("bluetoothctl").args(["--timeout", "30", "scan", "on"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok() }
            if !searching { if let Some(mut c) = scan.take() { let _ = (c.kill(), c.wait()); } }
            let now = look();
            for d in &now { if d.ready && seen.insert(d.address.clone()) { eprintln!("headphones connected") } }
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
