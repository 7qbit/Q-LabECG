//! Darstellungsfilter "Glätten": gerade Grundlinie, ruhige flache Abschnitte, QRS bleibt.
//!
//! Alle Stufen sind symmetrisch (keine Phasenverzerrung) und kosten dafür eine feste
//! Verzögerung von [`DELAY`] Samples. Nur für die Anzeige, nicht zum Messen.
use std::{
    collections::VecDeque,
    f32::consts::{PI, TAU},
};

const FS: f32 = 300.0;
const FIR_HALF: usize = 30;
const FIR_CUTOFF_HZ: f32 = 35.0;
/// Grundlinie: Median über 200 ms, darüber Median über 600 ms.
const SHORT_HALF: usize = 30;
const LONG_HALF: usize = 90;
const SMOOTH_HALF: usize = 12;
const SMOOTH_SIGMA: f32 = 4.0;
const SLOPE_HALF: usize = 7;
/// Steigung (Counts je Sample), unter der voll bzw. über der nicht geglättet wird.
const FLAT_SLOPE: f32 = 50.0;
const STEEP_SLOPE: f32 = 130.0;

const ADAPTIVE_HALF: usize = SMOOTH_HALF + SLOPE_HALF;
pub const DELAY: usize = FIR_HALF + SHORT_HALF + LONG_HALF + ADAPTIVE_HALF;

/// Gleitendes Fenster fester Länge, beim ersten Wert vollständig damit gefüllt.
struct Window {
    values: VecDeque<f32>,
    len: usize,
}

impl Window {
    fn new(half: usize) -> Self {
        Self { values: VecDeque::with_capacity(2 * half + 1), len: 2 * half + 1 }
    }

    /// Liefert den herausgefallenen Wert.
    fn push(&mut self, x: f32) -> f32 {
        if self.values.is_empty() {
            self.values.extend(std::iter::repeat_n(x, self.len));
        }
        self.values.push_back(x);
        self.values.pop_front().unwrap_or(x)
    }

    fn centre(&self) -> f32 {
        self.values[self.len / 2]
    }
}

struct Median {
    window: Window,
    sorted: Vec<f32>,
}

impl Median {
    fn new(half: usize) -> Self {
        Self { window: Window::new(half), sorted: Vec::new() }
    }

    fn step(&mut self, x: f32) -> f32 {
        if self.sorted.is_empty() {
            self.sorted = vec![x; self.window.len];
        }
        let old = self.window.push(x);
        let at = self.sorted.partition_point(|v| v.total_cmp(&old).is_lt());
        self.sorted.remove(at);
        let at = self.sorted.partition_point(|v| v.total_cmp(&x).is_lt());
        self.sorted.insert(at, x);
        self.sorted[self.sorted.len() / 2]
    }
}

struct Chain {
    fir: Window,
    taps: Vec<f32>,
    short: Median,
    long: Median,
    /// Wartet auf die Grundlinie, die um beide Mediane nachläuft.
    centred: Window,
    level: Window,
    slope: Window,
    kernel: Vec<f32>,
}

fn normalised(values: impl Iterator<Item = f32>) -> Vec<f32> {
    let values: Vec<f32> = values.collect();
    let sum: f32 = values.iter().sum();
    values.iter().map(|v| v / sum).collect()
}

impl Chain {
    fn new() -> Self {
        // gefensterter Sinc (Hamming)
        let taps = normalised((0..=2 * FIR_HALF).map(|n| {
            let m = n as f32 - FIR_HALF as f32;
            let w = TAU * FIR_CUTOFF_HZ / FS;
            let sinc = if m == 0.0 { w / PI } else { (w * m).sin() / (PI * m) };
            sinc * (0.54 - 0.46 * (TAU * n as f32 / (2 * FIR_HALF) as f32).cos())
        }));
        let kernel = normalised((0..=2 * SMOOTH_HALF).map(|n| {
            (-0.5 * ((n as f32 - SMOOTH_HALF as f32) / SMOOTH_SIGMA).powi(2)).exp()
        }));
        Self {
            fir: Window::new(FIR_HALF),
            taps,
            short: Median::new(SHORT_HALF),
            long: Median::new(LONG_HALF),
            centred: Window::new((SHORT_HALF + LONG_HALF) / 2),
            level: Window::new(ADAPTIVE_HALF),
            slope: Window::new(ADAPTIVE_HALF),
            kernel,
        }
    }

    fn step(&mut self, x: f32) -> f32 {
        self.fir.push(x);
        let clean: f32 = self.fir.values.iter().zip(&self.taps).map(|(v, t)| v * t).sum();
        let short = self.short.step(clean);
        let baseline = self.long.step(short);
        // Fenster der Länge 2n+1 liefert mit `values[0]` den Wert von vor 2n Samples
        self.centred.push(clean);
        let y = self.centred.values[0] - baseline;

        let previous = self.level.values.back().copied().unwrap_or(y);
        self.level.push(y);
        self.slope.push((y - previous).abs());
        let from = ADAPTIVE_HALF - SMOOTH_HALF;
        let smooth: f32 = self.level.values.range(from..).zip(&self.kernel).map(|(v, k)| v * k).sum();
        let from = ADAPTIVE_HALF - SLOPE_HALF;
        let steepest = self.slope.values.range(from..=ADAPTIVE_HALF + SLOPE_HALF).fold(0.0f32, |m, &v| m.max(v));
        let keep = ((steepest - FLAT_SLOPE) / (STEEP_SLOPE - FLAT_SLOPE)).clamp(0.0, 1.0);
        keep * self.level.centre() + (1.0 - keep) * smooth
    }
}

/// Filter mit Verzögerungsstrecke; `None` steht für eine Störung.
pub struct Enhancer {
    chain: Option<Chain>,
    valid: VecDeque<bool>,
    last: f32,
}

impl Default for Enhancer {
    fn default() -> Self {
        Self { chain: None, valid: std::iter::repeat_n(false, DELAY).collect(), last: 0.0 }
    }
}

impl Enhancer {
    pub fn step(&mut self, x: Option<f32>) -> Option<f32> {
        match x {
            Some(x) => self.last = x,
            None => {
                // Auch das noch Wartende verwerfen: Der Beginn einer Störung liegt davor.
                self.chain = None;
                self.valid.iter_mut().for_each(|v| *v = false);
            }
        }
        self.valid.push_back(x.is_some());
        let y = x.map(|x| self.chain.get_or_insert_with(Chain::new).step(x));
        let valid = self.valid.pop_front().unwrap_or(false);
        match y {
            Some(y) if valid => Some(y),
            // nach einer Lücke laufen die letzten gültigen Plätze noch aus
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(signal: impl Fn(usize) -> f32, n: usize) -> Vec<f32> {
        let mut filter = Enhancer::default();
        (0..n).map(|i| filter.step(Some(signal(i))).unwrap_or(f32::NAN)).collect()
    }

    fn spikes(n: usize) -> f32 {
        let t = (n % 300) as f32 - 150.0;
        3000.0 * (-(t / 3.5).powi(2)).exp()
    }

    #[test]
    fn keeps_spikes_in_place_and_height() {
        let out = run(spikes, 1500);
        // Spitze bei Sample 750, ausgegeben genau DELAY später
        let (at, peak) = (900..1100).map(|i| (i, out[i])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert_eq!(at, 750 + DELAY);
        assert!(peak > 2600.0, "{peak}");
    }

    #[test]
    fn removes_offset_wander_and_noise() {
        let noisy = |n: usize| {
            let t = n as f32 / FS;
            -4000.0 + 800.0 * (TAU * 0.15 * t).sin() + 120.0 * (TAU * 47.0 * t).sin() + 60.0 * (TAU * 22.0 * t).sin()
        };
        let out = run(noisy, 3000);
        assert!(out[900..].iter().all(|v| v.abs() < 60.0));
    }

    #[test]
    fn gap_blanks_pending_samples_and_recovers() {
        let mut filter = Enhancer::default();
        (0..600).for_each(|_| _ = filter.step(Some(100.0)));
        assert!((0..DELAY).all(|_| filter.step(None).is_none()));
        let after: Vec<_> = (0..DELAY * 2).map(|_| filter.step(Some(-5000.0))).collect();
        assert!(after[..DELAY].iter().all(Option::is_none));
        assert!(after[DELAY..].iter().all(|v| v.is_some_and(|v| v.abs() < 1.0)));
    }
}
