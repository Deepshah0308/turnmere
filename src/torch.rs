//! The light beside the camera. Its chip listens to one pin, which Apple's hardware description calls "torch_enable".
use std::{fs, os::fd::{AsRawFd, FromRawFd, OwnedFd}};

/// Only known for this phone. On another one the pin may do something else, so only its screen gives light.
const BOARD: &str = "apple,n53";
const PIN: u32 = 95;
/// The pins of the main chip, and not those of the power chip.
const PINS: u32 = 200;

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

/// The light is on while this exists.
pub struct Torch(OwnedFd);

impl Torch {
    pub fn light() -> Option<Torch> {
        if !fs::read_to_string("/proc/device-tree/compatible").ok()?.split('\0').any(|c| c == BOARD) { return None }
        fs::read_dir("/dev").ok()?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("gpiochip")).find_map(|e| {
            let chip = fs::OpenOptions::new().read(true).write(true).open(e.path()).ok()?;
            // Safe: the structs are plain numbers laid out as the kernel's, and live until the calls return
            unsafe {
                let mut info: Chip = std::mem::zeroed();
                if libc::ioctl(chip.as_raw_fd(), CHIP as _, &mut info) != 0 || info.lines != PINS { return None }
                let mut ask: Request = std::mem::zeroed();
                (ask.offsets[0], ask.lines) = (PIN, 1);
                ask.consumer[..10].copy_from_slice(b"flashlight");
                // an output, already on
                (ask.flags, ask.attributes) = (1 << 3, 1);
                ask.attribute[0] = Attribute { id: 2, padding: 0, value: 1, mask: 1 };
                if libc::ioctl(chip.as_raw_fd(), LINE as _, &mut ask) != 0 { eprintln!("cannot switch the light: {}", std::io::Error::last_os_error()); return None }
                Some(Torch(OwnedFd::from_raw_fd(ask.fd)))
            }
        })
    }
}

impl Drop for Torch {
    fn drop(&mut self) {
        let mut off = Values { bits: 0, mask: 1 };
        // Safe: as above. Letting go alone would leave the light on
        unsafe { libc::ioctl(self.0.as_raw_fd(), SET as _, &mut off); }
    }
}

#[test]
fn sizes_are_the_kernels() {
    assert_eq!((std::mem::size_of::<Chip>(), std::mem::size_of::<Request>(), std::mem::size_of::<Values>()), (0x44, 0x250, 0x10));
}
