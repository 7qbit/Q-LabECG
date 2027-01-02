//! Kausale Biquad-Filter für die Live-Anzeige (nicht für ST-Beurteilung).
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

#[derive(Clone, Copy)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    /// Koeffizienten nach dem "Audio EQ Cookbook" (R. Bristow-Johnson).
    fn new(fs: f32, f0: f32, q: f32, b: impl Fn(f32) -> [f32; 3]) -> Self {
        let w = TAU * f0 / fs;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b: b(w.cos()).map(|v| v / a0),
            a: [-2.0 * w.cos() / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }

    /// Zustand so setzen, als läge `x` schon ewig an. Liefert den Ausgang dazu.
    fn prime(&mut self, x: f32) -> f32 {
        let y = x * self.b.iter().sum::<f32>() / (1.0 + self.a[0] + self.a[1]);
        self.z = [y - self.b[0] * x, self.b[2] * x - self.a[1] * y];
        y
    }

    fn step(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

/// Durchlass für die QRS-Zacke (8 bis 18 Hz): dämpft T-Welle, Grundlinie und Muskelzittern.
pub struct QrsBand {
    stages: [Biquad; 2],
    primed: bool,
}

impl QrsBand {
    pub fn new(fs: f32) -> Self {
        let stages = [
            Biquad::new(fs, 8.0, FRAC_1_SQRT_2, |c| [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0]),
            Biquad::new(fs, 18.0, FRAC_1_SQRT_2, |c| [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0]),
        ];
        Self { stages, primed: false }
    }

    pub fn step(&mut self, x: f32) -> f32 {
        if !self.primed {
            self.primed = true;
            self.stages.iter_mut().fold(x, |v, f| f.prime(v));
        }
        self.stages.iter_mut().fold(x, |v, f| f.step(v))
    }
}

/// Nur die 50-Hz-Kerbe; die Differenz zum Eingang ist das Netzbrummen.
pub struct Notch {
    stage: Biquad,
    primed: bool,
}

impl Notch {
    pub fn new(fs: f32) -> Self {
        Self { stage: Biquad::new(fs, 50.0, 5.0, |c| [1.0, -2.0 * c, 1.0]), primed: false }
    }

    pub fn step(&mut self, x: f32) -> f32 {
        if !self.primed {
            self.primed = true;
            self.stage.prime(x);
        }
        self.stage.step(x)
    }
}

/// 0,5 Hz Hochpass, 50 Hz Kerbe, 40 Hz Tiefpass.
#[derive(Clone)]
pub struct Monitor {
    stages: [Biquad; 3],
    primed: bool,
}

const LOWPASS_HZ: f32 = 40.0;

impl Monitor {
    pub fn new(fs: f32) -> Self {
        let stages = [
            Biquad::new(fs, 0.5, FRAC_1_SQRT_2, |c| [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0]),
            Biquad::new(fs, 50.0, 30.0, |c| [1.0, -2.0 * c, 1.0]),
            Biquad::new(fs, LOWPASS_HZ, FRAC_1_SQRT_2, |c| [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0]),
        ];
        Self { stages, primed: false }
    }

    pub fn step(&mut self, x: f32) -> f32 {
        // Ohne Vorladen erzeugt der Gleichanteil beim Start einen großen Ausschlag
        if !self.primed {
            self.primed = true;
            self.stages.iter_mut().fold(x, |v, f| f.prime(v));
        }
        self.stages.iter_mut().fold(x, |v, f| f.step(v))
    }
}

/// Für gespeicherte Aufnahmen: vorwärts und rückwärts gefiltert, daher ohne Phasenverschiebung.
/// Jeder zusammenhängende Abschnitt für sich.
pub fn offline(samples: &[Option<(i16, i16)>]) -> Vec<Option<(f32, f32)>> {
    let fs = crate::protocol::SAMPLE_RATE_HZ as f32;
    let both_ways = |mut values: Vec<f32>| {
        for _ in 0..2 {
            let mut filter = Monitor::new(fs);
            values.iter_mut().for_each(|v| *v = filter.step(*v));
            values.reverse();
        }
        values
    };
    let mut out = vec![None; samples.len()];
    let mut start = 0;
    for run in samples.split(Option::is_none) {
        let lead = |pick: fn((i16, i16)) -> i16| both_ways(run.iter().flatten().map(|&s| f32::from(pick(s))).collect());
        for (n, (i, ii)) in lead(|s| s.0).into_iter().zip(lead(|s| s.1)).enumerate() {
            out[start + n] = Some((i, ii));
        }
        start += run.len() + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(hz: f32) -> f32 {
        let mut filter = Monitor::new(300.0);
        (0..3000)
            .map(|n| filter.step((TAU * hz * n as f32 / 300.0).sin()))
            .skip(1500)
            .fold(0.0, |m, v| m.max(v.abs()))
    }

    #[test]
    fn offline_keeps_gaps_and_alignment() {
        let samples: Vec<_> = (0..900).map(|n| (n != 300 && n != 899).then_some((500, -500))).collect();
        let out = offline(&samples);
        assert!(out.iter().zip(&samples).all(|(o, s)| o.is_some() == s.is_some()));
        assert!(out.iter().flatten().all(|v| v.0.abs() < 1.0));
    }

    #[test]
    fn offset_causes_no_start_transient() {
        let mut filter = Monitor::new(300.0);
        assert!((0..600).all(|_| filter.step(-8000.0).abs() < 1.0));
    }

    #[test]
    fn passes_signal_band_and_rejects_mains_and_offset() {
        assert!(gain(10.0) > 0.95);
        assert!(gain(50.0) < 0.05);
        let mut filter = Monitor::new(300.0);
        let last = (0..3000).map(|_| filter.step(1000.0)).last().unwrap();
        assert!(last.abs() < 1.0);
    }
}
