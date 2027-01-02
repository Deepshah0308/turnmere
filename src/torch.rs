//! The light beside the camera.
use std::{fs, os::fd::{AsRawFd, FromRawFd, OwnedFd}};

/// Only known for this phone: on another one these pins may do something else.
const BOARD: &str = "apple,n53";
const ENABLE: u32 = 95;
/// The camera's wires. Linux has no driver for them, so this speaks I2C by hand; nothing else there has power.
const WIRES: [u32; 2] = [85, 84];
const CLOCK: u64 = 1;
const DATA: u64 = 2;
/// The pins of the main chip, and not those of the power chip.
const PINS: u32 = 200;
/// A relative of TI's LM3646, whose registers are in Linux's lm3646.c.
const CHIP_AT: u8 = 0x63;
const CHIP_IS: u8 = 0x11;
/// all with the light off; how bright together, step 4 of 0 to 7: 117 mA of the 187 it may have; half of it for the cool light, the rest for the warm one; on
const SHINE: [(u8, u8); 4] = [(1, 0xE0), (5, 0x40), (7, 0x26), (1, 0xE2)];

// as in linux/gpio.h
#[repr(C)]
struct Chip { name: [u8; 32], label: [u8; 32], lines: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Values { bits: u64, mask: u64 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Attribute { id: u32, padding: u32, value: u64, mask: u64 }
#[repr(C)]
struct Request { offsets: [u32; 64], consumer: [u8; 32], flags: u64, attributes: u32, padding: [u32; 5], attribute: [Attribute; 10], lines: u32, events: u32, more: [u32; 5], fd: i32 }
const CHIP: u64 = 0x8044_B401;
const LINE: u64 = 0xC250_B407;
const SET: u64 = 0xC010_B40F;

const GET: u64 = 0xC010_B40E;
const OUTPUT: u64 = 1 << 3;
const OPEN_DRAIN: u64 = 1 << 6;

/// Pins that this program holds.
struct Lines(OwnedFd);
impl Lines {
    fn take(chip: &fs::File, pins: &[u32], flags: u64, values: u64) -> Option<Lines> {
        // Safe: the struct is plain numbers laid out as the kernel's, and lives until the call returns
        unsafe {
            let mut ask: Request = std::mem::zeroed();
            ask.offsets[..pins.len()].copy_from_slice(pins);
            ask.lines = pins.len() as u32;
            ask.consumer[..10].copy_from_slice(b"flashlight");
            (ask.flags, ask.attributes) = (flags, 1);
            ask.attribute[0] = Attribute { id: 2, padding: 0, value: values, mask: (1 << pins.len()) - 1 };
            if libc::ioctl(chip.as_raw_fd(), LINE as _, &mut ask) != 0 { eprintln!("cannot use the light's pins: {}", std::io::Error::last_os_error()); return None }
            Some(Lines(OwnedFd::from_raw_fd(ask.fd)))
        }
    }
    fn put(&self, which: u64, high: bool) {
        let mut v = Values { bits: if high { which } else { 0 }, mask: which };
        // Safe: as above
        unsafe { libc::ioctl(self.0.as_raw_fd(), SET as _, &mut v); }
    }
    fn high(&self, which: u64) -> bool {
        let mut v = Values { bits: 0, mask: which };
        // Safe: as above
        unsafe { libc::ioctl(self.0.as_raw_fd(), GET as _, &mut v); }
        v.bits & which != 0
    }

    // I2C: each system call takes longer than the chip needs, so there are no waits
    fn start(&self) { self.put(DATA, true); self.put(CLOCK, true); self.put(DATA, false); self.put(CLOCK, false); }
    fn stop(&self) { self.put(DATA, false); self.put(CLOCK, true); self.put(DATA, true); }
    fn bit(&self, bit: bool) -> bool { self.put(DATA, bit); self.put(CLOCK, true); let b = self.high(DATA); self.put(CLOCK, false); b }
    /// Sends a byte; true if the chip took it.
    fn say(&self, byte: u8) -> bool { for i in (0..8).rev() { self.bit(byte >> i & 1 == 1); } !self.bit(true) }
    fn write(&self, at: u8, value: u8) -> bool { self.start(); let ok = self.say(CHIP_AT << 1) && self.say(at) && self.say(value); self.stop(); ok }
    fn read(&self, at: u8) -> Option<u8> {
        self.start();
        let ok = self.say(CHIP_AT << 1) && self.say(at) && { self.start(); self.say(CHIP_AT << 1 | 1) };
        let byte = ok.then(|| { let b = (0..8).fold(0, |b, _| b << 1 | self.bit(true) as u8); self.bit(true); b });
        self.stop();
        byte
    }
}

/// The light is on while this exists. Without power its chip forgets everything and goes dark.
pub struct Torch(Lines);

impl Torch {
    /// The chip, awake but dark: nothing if this is not the phone, or another chip answers.
    fn wake() -> Option<(Torch, Lines)> {
        if !fs::read_to_string("/proc/device-tree/compatible").ok()?.split('\0').any(|c| c == BOARD) { return None }
        let chip = fs::read_dir("/dev").ok()?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("gpiochip")).find_map(|e| {
            let chip = fs::OpenOptions::new().read(true).write(true).open(e.path()).ok()?;
            // Safe: as above
            let mut info: Chip = unsafe { std::mem::zeroed() };
            (unsafe { libc::ioctl(chip.as_raw_fd(), CHIP as _, &mut info) } == 0 && info.lines == PINS).then_some(chip)
        })?;
        let wires = Lines::take(&chip, &WIRES, OUTPUT | OPEN_DRAIN, CLOCK | DATA)?;
        let torch = Torch(Lines::take(&chip, &[ENABLE], OUTPUT, 1)?);
        std::thread::sleep(std::time::Duration::from_millis(5));
        (wires.read(0) == Some(CHIP_IS)).then_some((torch, wires))
    }
    /// Also puts out a light that a crash left on.
    pub fn there() -> bool { Torch::wake().is_some() }
    pub fn light() -> Option<Torch> {
        let (torch, wires) = Torch::wake()?;
        SHINE.iter().all(|&(at, value)| wires.write(at, value)).then_some(torch)
    }
}

impl Drop for Torch { fn drop(&mut self) { self.0.put(1, false) } }

#[test]
fn sizes_are_the_kernels() {
    assert_eq!((std::mem::size_of::<Chip>(), std::mem::size_of::<Request>(), std::mem::size_of::<Values>()), (0x44, 0x250, 0x10));
}
