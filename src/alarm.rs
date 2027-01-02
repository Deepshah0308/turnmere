//! When the alarm rings, and the tone for when nothing else plays.
use crate::Tune;
use chrono::{Datelike, Duration, NaiveDateTime, Weekday};
use rodio::{buffer::SamplesBuffer, Source};

/// Whether the alarm's minute came between two looks at the clock. `days`: 0 every day, 1 weekdays, 2 once.
/// After a jump of the clock, as in summer time or after a start, it still rings within the hour, but not at noon for the morning.
pub fn due(before: NaiveDateTime, now: NaiveDateTime, minute: i32, days: i32) -> bool {
    let Some(at) = now.date().and_hms_opt(minute as u32 / 60, minute as u32 % 60, 0) else { return false };
    let free = days == 1 && matches!(now.weekday(), Weekday::Sat | Weekday::Sun);
    before < at && at <= now && now - at <= Duration::minutes(61) && !free
}

/// Two soft beeps in a second, for as long as it takes.
pub fn tone() -> Tune {
    let rate = 44100;
    let beeps: Vec<f32> = (0..rate).map(|i| {
        let t = i as f32 / rate as f32;
        let within = [0., 0.25].iter().map(|s| t - s).find(|t| (0. ..0.15).contains(t));
        within.map_or(0., |w| (t * 880. * std::f32::consts::TAU).sin() * (w * std::f32::consts::PI / 0.15).sin() * 0.7)
    }).collect();
    Box::new(SamplesBuffer::new(1, rate as u32, beeps).repeat_infinite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_once_on_the_right_days() {
        let t = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();
        // 2027-01-01 is a Friday
        for (before, now, minute, days, want) in [
            ("2027-01-01 06:59:59", "2027-01-01 07:00:00", 420, 0, true), ("2027-01-01 07:00:00", "2027-01-01 07:00:01", 420, 0, false), ("2027-01-01 06:59:58", "2027-01-01 06:59:59", 420, 0, false),
            ("2027-01-01 23:59:59", "2027-01-02 00:00:01", 0, 2, true), ("2027-01-02 06:59:59", "2027-01-02 07:00:00", 420, 1, false), ("2027-01-04 06:59:59", "2027-01-04 07:00:00", 420, 1, true),
            // the hour that summer time skips, a clock that was wrong at the start, and one that is set back
            ("2027-03-14 01:59:59", "2027-03-14 03:00:00", 150, 0, true), ("1970-01-01 00:00:05", "2027-01-01 12:00:00", 420, 0, false), ("2027-01-01 07:30:00", "2027-01-01 06:30:00", 420, 0, false)] {
            assert_eq!(due(t(before), t(now), minute, days), want, "{before} {now}");
        }
        let second: Vec<f32> = tone().take(44100 * 2).collect();
        assert!(second.len() == 88200 && second.iter().cloned().fold(0., f32::max) > 0.5 && second[44100 - 100] == 0.);
    }
}
