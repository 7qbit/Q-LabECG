//! Erkennt offene Elektroden. Die Kardia sendet dann weiter Rauschen in der Größe
//! eines echten Signals, das die Störprüfung je Kanal nicht unterscheiden kann.
//!
//! 6 Ableitungen: Beide Kanäle zeigen dasselbe, Ableitung III (II minus I) ist leer.
//! 1 Ableitung: Dem Rauschen fehlen die spitzen QRS-Zacken.
use std::collections::VecDeque;

use crate::{filter::QrsBand, gate::WINDOW};

/// Streuung von III im Verhältnis zu I (gemessen: offen bis 0,11, echt ab 0,31).
const MIN_LEAD_III: f32 = 0.15;
/// Spitze zu Effektivwert im QRS-Band über 3 s (gemessen: offen bis 4,1, echt ab 4,2).
const MIN_CREST: f32 = 4.0;
/// Bei 6 Ableitungen: so zackige Kurven sind echt, auch wenn III fast leer ist.
const SHARP_CREST: f32 = 4.4;
const PAIR_WINDOWS: usize = 4; // 1 s
const CREST_SAMPLES: usize = 12 * WINDOW; // 3 s

pub struct ContactCheck {
    single: bool,
    pairs: VecDeque<(i16, i16)>,
    band: QrsBand,
    banded: VecDeque<f32>,
}

fn deviation(values: impl Iterator<Item = f32> + Clone) -> f32 {
    let n = values.clone().count().max(1) as f32;
    let mean = values.clone().sum::<f32>() / n;
    (values.map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt()
}

impl ContactCheck {
    pub fn new(fs: f32, single: bool) -> Self {
        Self { single, pairs: VecDeque::new(), band: QrsBand::new(fs), banded: VecDeque::new() }
    }

    /// `false`, wenn das Fenster nach offenen Elektroden aussieht.
    pub fn check(&mut self, window: &[(i16, i16)]) -> bool {
        for &(i, _) in window {
            self.banded.push_back(self.band.step(f32::from(i)));
        }
        self.banded.drain(..self.banded.len().saturating_sub(CREST_SAMPLES));
        if self.single {
            // erst mit 3 s beurteilbar; bis dahin gibt es ohnehin noch keinen Puls
            self.crest().is_none_or(|c| c >= MIN_CREST)
        } else {
            self.pairs.extend(window);
            self.pairs.drain(..self.pairs.len().saturating_sub(PAIR_WINDOWS * WINDOW));
            let lead_i = deviation(self.pairs.iter().map(|p| f32::from(p.0)));
            let lead_iii = deviation(self.pairs.iter().map(|p| f32::from(p.1) - f32::from(p.0)));
            lead_iii >= MIN_LEAD_III * lead_i || self.crest().is_some_and(|c| c >= SHARP_CREST)
        }
    }

    /// Spitze zu Effektivwert im QRS-Band, sobald 3 s vorliegen.
    fn crest(&self) -> Option<f32> {
        if self.banded.len() < CREST_SAMPLES {
            return None;
        }
        let peak = self.banded.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let rms = (self.banded.iter().map(|v| v * v).sum::<f32>() / CREST_SAMPLES as f32).sqrt();
        Some(peak / rms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breitbandiges Rauschen aus Stufen, wie bei offenen Elektroden.
    fn steps(n: usize) -> i16 {
        ((n / 13 * 7919) % 1201) as i16 - 600
    }

    fn run(single: bool, signal: impl Fn(usize) -> (i16, i16)) -> bool {
        let mut check = ContactCheck::new(300.0, single);
        (0..40).map(|w| check.check(&(w * WINDOW..(w + 1) * WINDOW).map(&signal).collect::<Vec<_>>())).last().unwrap()
    }

    fn beat(n: usize) -> i16 {
        let t = (n % 270) as f32 - 100.0;
        (2500.0 * (-(t / 3.5).powi(2)).exp()) as i16 + (n % 7) as i16 * 8
    }

    #[test]
    fn identical_channels_mean_no_contact() {
        assert!(!run(false, |n| (steps(n), steps(n) + 900 + (n % 3) as i16)));
        assert!(run(false, |n| (beat(n), beat(n) * 2 - steps(n) / 8)));
    }

    #[test]
    fn similar_channels_with_sharp_beats_are_contact() {
        assert!(run(false, |n| (beat(n), beat(n) + 200)));
    }

    #[test]
    fn single_lead_needs_sharp_beats() {
        assert!(run(true, |n| (beat(n), 0)));
        assert!(!run(true, |n| (steps(n), 0)));
    }
}
