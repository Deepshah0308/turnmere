//! Notices that somebody picks the phone up to look at it.
use std::{fs, path::PathBuf};

/// Where the sensor is: x to the right, y up and z out of the screen, in m/s².
pub struct Sensor { at: PathBuf, scale: f32, turn: [f32; 3] }

impl Sensor {
    pub fn find() -> Option<Sensor> {
        fs::read_dir("/sys/bus/iio/devices").ok()?.flatten().map(|e| e.path()).find_map(|at| {
            let read = |n: &str| fs::read_to_string(at.join(n)).ok();
            let scale = read("in_accel_scale")?.trim().parse().ok()?;
            // shortcut: only the signs on the diagonal, which is all the iPhone 5S needs; a sensor that is turned by 90 degrees needs the whole matrix
            let turn = read("in_mount_matrix").map_or([1.; 3], |m| { let m: Vec<f32> = m.split([',', ';']).filter_map(|v| v.trim().parse().ok()).collect(); if m.len() == 9 { [m[0], m[4], m[8]] } else { [1.; 3] } });
            Some(Sensor { at, scale, turn })
        })
    }
    pub fn read(&self) -> Option<[f32; 3]> {
        let axis = |n: usize| Some(fs::read_to_string(self.at.join(["in_accel_x_raw", "in_accel_y_raw", "in_accel_z_raw"][n])).ok()?.trim().parse::<f32>().ok()? * self.scale * self.turn[n]);
        Some([axis(0)?, axis(1)?, axis(2)?])
    }
}

/// Flat, upside down or in a pocket first, and then leaning back in front of a face, for two looks.
#[derive(Default)]
pub struct Raise { away: bool, seen: u8 }

impl Raise {
    pub fn look(&mut self, [x, y, z]: [f32; 3]) -> bool {
        // between the two it may be either: a phone at the edge must not go on and off
        if y < 2. || z < 1. || x.abs() > 6. { *self = Raise { away: true, seen: 0 }; return false }
        if !(y > 3.5 && z > 2. && x.abs() < 4. && (7. ..13.).contains(&(x * x + y * y + z * z).sqrt())) { self.seen = 0; return false }
        self.seen += 1;
        let up = self.away && self.seen >= 2;
        if up { self.away = false }
        up
    }
}

#[test]
fn wakes_when_picked_up_and_only_then() {
    let (flat, hand, pocket, side) = ([0., 0.2, 9.8], [0.5, 6.5, 7.2], [0.3, 9.7, 0.2], [9., 2.5, 2.]);
    let wakes = |way: &[[f32; 3]]| { let mut r = Raise::default(); way.iter().map(|&g| r.look(g) as u8).collect::<Vec<_>>() };
    assert_eq!(wakes(&[flat, hand, hand, hand, hand]), [0, 0, 1, 0, 0]);
    assert_eq!(wakes(&[pocket, hand, hand, flat, hand, hand]), [0, 0, 1, 0, 0, 1]);
    // switched off in the hand, a knock on the table, walking, lying on its side
    assert_eq!(wakes(&[hand, hand, hand]), [0, 0, 0]);
    assert_eq!(wakes(&[flat, hand, flat, pocket, side, pocket]), [0; 6]);
}
