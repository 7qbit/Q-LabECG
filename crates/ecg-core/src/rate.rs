//! Herzfrequenz aus Flankenenergie (vereinfacht nach Pan-Tompkins). Nur ein technischer Messwert.
use std::collections::VecDeque;

use crate::filter::QrsBand;

const HISTORY: usize = 10;
const MIN_INTERVALS: usize = 4;

pub struct RateDetector {
    fs: f32,
    band: QrsBand,
    /// Erst nach zueinander passenden Abständen wird ein Wert gezeigt.
    locked: bool,
    previous: f32,
    window: VecDeque<f32>,
    sum: f32,
    peak: f32,
    n: u64,
    last_beat: Option<u64>,
    rr: VecDeque<f32>,
    /// Nach Überschreiten der Schwelle läuft die Suche nach der Spitze.
    candidate: Option<Candidate>,
}

struct Candidate {
    peak_at: u64,
    height: f32,
    left: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rhythm {
    pub bpm: f32,
    /// RMSSD der letzten RR-Abstände in ms.
    pub rmssd_ms: f32,
}

impl RateDetector {
    pub fn new(fs: f32) -> Self {
        Self { fs, band: QrsBand::new(fs), locked: false, previous: 0.0, window: VecDeque::new(), sum: 0.0, peak: 0.0, n: 0, last_beat: None, rr: VecDeque::new(), candidate: None }
    }

    /// Vergisst die Abstände, z. B. nach Störung.
    pub fn interrupt(&mut self) {
        self.rr.clear();
        self.locked = false;
        self.last_beat = None;
        self.candidate = None;
    }

    /// Erwartet ein gefiltertes Signal. Bei einem Schlag: Samples seit seiner Spitze.
    pub fn step(&mut self, x: f32) -> Option<u32> {
        self.n += 1;
        let x = self.band.step(x);
        let slope = (x - self.previous).powi(2);
        self.previous = x;
        self.window.push_back(slope);
        self.sum += slope;
        if self.window.len() > (0.12 * self.fs) as usize {
            self.sum -= self.window.pop_front().unwrap_or(0.0);
        }
        // Schwelle folgt der Spitzenenergie und klingt in wenigen Sekunden ab
        self.peak = (self.peak * (1.0 - 0.5 / self.fs)).max(self.sum);
        // Zeitpunkt ist die Spitze, nicht die Schwelle: das verringert das Zittern der RR-Abstände
        if let Some(c) = &mut self.candidate {
            if x.abs() > c.height {
                (c.height, c.peak_at) = (x.abs(), self.n);
            }
            c.left -= 1;
            if c.left == 0 {
                let peak_at = c.peak_at;
                self.candidate = None;
                self.beat(peak_at);
                return Some((self.n - peak_at) as u32);
            }
            return None;
        }
        let since = self.last_beat.map(|b| (self.n - b) as f32 / self.fs);
        // erste Sekunde: Filter schwingt ein
        // Sperrzeit wächst mit dem laufenden Rhythmus, damit T-Wellen nicht mitzählen
        let refractory = self.median().map_or(0.3, |ms| (0.45 * ms / 1000.0).max(0.3));
        if self.n < self.fs as u64 || self.sum <= 0.4 * self.peak || since.is_some_and(|s| s < refractory) {
            return None;
        }
        self.candidate = Some(Candidate { peak_at: self.n, height: x.abs(), left: (0.12 * self.fs) as u32 });
        None
    }

    fn beat(&mut self, at: u64) {
        match self.last_beat.map(|b| (at - b) as f32 / self.fs) {
            Some(s) if s <= 2.0 => {
                self.rr.push_back(s * 1000.0);
                if self.rr.len() > HISTORY {
                    self.rr.pop_front();
                }
            }
            Some(_) => {
                self.rr.clear();
                self.locked = false;
            }
            None => {}
        }
        self.last_beat = Some(at);
        // bei dauerhaft unregelmäßigem Rhythmus nach voller Historie trotzdem anzeigen
        self.locked |= self.rr.len() >= HISTORY
            || self.median().is_some_and(|m| self.rr.iter().all(|&v| (v - m).abs() < 0.2 * m));
    }

    /// Median der Abstände in ms, sobald genug vorliegen.
    fn median(&self) -> Option<f32> {
        if self.rr.len() < MIN_INTERVALS {
            return None;
        }
        let mut sorted: Vec<f32> = self.rr.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        Some(sorted[sorted.len() / 2])
    }

    /// `None`, solange zu wenige Schläge vorliegen oder seit 3 s keiner kam.
    pub fn rhythm(&self) -> Option<Rhythm> {
        let stale = self.last_beat.is_none_or(|b| (self.n - b) as f32 > 3.0 * self.fs);
        if !self.locked || stale {
            return None;
        }
        let median = self.median()?;
        let squares: f32 = self.rr.iter().zip(self.rr.iter().skip(1)).map(|(a, b)| (b - a).powi(2)).sum();
        Some(Rhythm {
            bpm: 60_000.0 / median,
            rmssd_ms: (squares / (self.rr.len() - 1) as f32).sqrt(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::Monitor;

    /// Künstliche Zacken mit breiter Nachwelle, die nicht mitgezählt werden darf.
    fn run(bpm: f32, seconds: f32) -> Option<Rhythm> {
        let (mut filter, mut detector) = (Monitor::new(300.0), RateDetector::new(300.0));
        for n in 0..(300.0 * seconds) as u32 {
            let t = (n as f32 / 300.0) % (60.0 / bpm) - 0.2;
            let v = 3000.0 * (-(t / 0.012).powi(2)).exp() + 900.0 * (-((t - 0.25) / 0.05).powi(2)).exp();
            detector.step(filter.step(v));
        }
        detector.rhythm()
    }

    #[test]
    fn counts_beats_not_trailing_waves() {
        for bpm in [50.0, 75.0, 120.0] {
            let found = run(bpm, 12.0).expect("Rhythmus");
            assert!((found.bpm - bpm).abs() < 2.0, "{bpm}: {found:?}");
            assert!(found.rmssd_ms < 5.0, "{found:?}");
        }
    }

    #[test]
    fn silence_has_no_rate() {
        let mut detector = RateDetector::new(300.0);
        assert!((0..3000).all(|_| detector.step(0.0).is_none()));
        assert_eq!(detector.rhythm(), None);
    }
}
