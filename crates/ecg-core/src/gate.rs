//! Hält Störsignal (offene oder wackelnde Elektroden) von der Anzeige fern.
//!
//! Nur physikalische Merkmale. Unregelmäßiger Rhythmus oder Pausen gelten bewusst
//! nicht als Störung, sonst würde echtes Signal verschwinden.
use crate::filter::Notch;

/// Fensterlänge in Samples (0,25 s bei 300 Hz).
pub const WINDOW: usize = 75;
const RAIL: u16 = 30_000;
const FLAT_RAW: i32 = 30;
/// Spitze-Spitze nach dem Filtern; ein QRS-Komplex liegt deutlich darunter.
const WILD: f32 = 12_000.0;
/// Wandern der Grundlinie innerhalb eines Fensters: Ausschwingen nach dem Abheben.
/// Zählt nur nach einer Störung, sonst träfe es kräftige T-Wellen.
const DRIFT: i32 = 2_000;
/// Effektivwert des Netzbrummens, typisch für offene Elektroden.
const HUM_RMS: f32 = 1_200.0;
/// So viele saubere Fenster nach einer Störung, bevor wieder gezeichnet wird.
const RECOVERY: u8 = 3;

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowStats {
    pub raw_span: i32,
    pub filtered_span: f32,
    pub hum_rms: f32,
    /// Median des letzten minus Median des ersten Drittels; Zacken ändern ihn nicht.
    pub drift: i32,
    pub railed: bool,
}

impl WindowStats {
    fn is_noise(&self) -> bool {
        self.railed || self.raw_span < FLAT_RAW || self.filtered_span > WILD || self.hum_rms > HUM_RMS
    }
}

fn median(values: &[i16]) -> i32 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied().map_or(0, i32::from)
}

pub struct Gate {
    notch: Notch,
    holdoff: u8,
}

impl Gate {
    pub fn new(fs: f32) -> Self {
        Self { notch: Notch::new(fs), holdoff: 0 }
    }

    /// `raw` und `filtered` eines Fensters. Liefert "sauber" und die Kennzahlen.
    pub fn check(&mut self, raw: &[i16], filtered: &[f32]) -> (bool, WindowStats) {
        let mut hum = 0.0;
        for &v in raw {
            let v = f32::from(v);
            hum += (v - self.notch.step(v)).powi(2);
        }
        let stats = WindowStats {
            raw_span: raw.iter().max().zip(raw.iter().min()).map_or(0, |(h, l)| i32::from(*h) - i32::from(*l)),
            filtered_span: filtered.iter().fold(f32::MIN, |m, &v| m.max(v))
                - filtered.iter().fold(f32::MAX, |m, &v| m.min(v)),
            hum_rms: (hum / raw.len().max(1) as f32).sqrt(),
            drift: median(&raw[raw.len() - raw.len() / 3..]) - median(&raw[..raw.len() / 3]),
            railed: raw.iter().any(|v| v.unsigned_abs() >= RAIL),
        };
        let settling = self.holdoff > 0 && stats.drift.abs() > DRIFT;
        if stats.is_noise() || settling {
            self.holdoff = RECOVERY;
            return (false, stats);
        }
        let clean = self.holdoff == 0;
        self.holdoff = self.holdoff.saturating_sub(1);
        (clean, stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::Monitor;

    fn run(signal: impl Fn(usize) -> i16) -> Vec<bool> {
        let (mut gate, mut filter) = (Gate::new(300.0), Monitor::new(300.0));
        (0..20)
            .map(|w| {
                let raw: Vec<i16> = (w * WINDOW..(w + 1) * WINDOW).map(&signal).collect();
                let filtered: Vec<f32> = raw.iter().map(|&v| filter.step(f32::from(v))).collect();
                gate.check(&raw, &filtered).0
            })
            .collect()
    }

    fn beats(n: usize) -> i16 {
        if n % 240 < 8 { 4000 } else { -2000 + (n % 5) as i16 * 12 }
    }

    #[test]
    fn clean_signal_with_offset_passes() {
        assert!(run(beats).iter().all(|&ok| ok));
    }

    #[test]
    fn pause_without_beats_still_passes() {
        assert!(run(|n| (n % 5) as i16 * 12).iter().all(|&ok| ok));
    }

    #[test]
    fn hum_rails_and_flat_are_blocked() {
        let hum = |n: usize| (4000.0 * (std::f32::consts::TAU * 50.0 * n as f32 / 300.0).sin()) as i16;
        for ok in [run(hum), run(|_| 32_000), run(|_| 7)] {
            assert!(ok[4..].iter().all(|&ok| !ok));
        }
    }

    #[test]
    fn settling_ramp_is_blocked() {
        // ein Anschlag, danach schwingt die Grundlinie aus
        let ramp = |n: usize| match n {
            0..75 => 32_000,
            _ => (-20_000 + 60 * n as i32).min(0) as i16 + beats(n),
        };
        assert!(run(ramp)[..5].iter().all(|&ok| !ok));
    }

    #[test]
    fn strong_signal_is_not_noise() {
        let strong = |n: usize| {
            let t = (n % 270) as f32;
            let r = 8000.0 * (-((t - 60.0) / 3.5).powi(2)).exp();
            (r + 4500.0 * (-((t - 140.0) / 18.0).powi(2)).exp()) as i16 + (n % 5) as i16 * 12
        };
        assert!(run(strong).iter().all(|&ok| ok));
    }

    #[test]
    fn recovers_only_after_clean_windows() {
        let ok = run(|n| if n < WINDOW { 32_000 } else { beats(n) });
        let first = ok.iter().position(|&o| o).expect("erholt sich");
        assert!(first >= 1 + usize::from(RECOVERY), "{ok:?}");
    }
}
