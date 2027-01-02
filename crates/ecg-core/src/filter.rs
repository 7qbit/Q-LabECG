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

    fn step(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

/// 0,5 Hz Hochpass, 50 Hz Kerbe, 40 Hz Tiefpass.
#[derive(Clone)]
pub struct Monitor([Biquad; 3]);

impl Monitor {
    pub fn new(fs: f32) -> Self {
        Self([
            Biquad::new(fs, 0.5, FRAC_1_SQRT_2, |c| [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0]),
            Biquad::new(fs, 50.0, 30.0, |c| [1.0, -2.0 * c, 1.0]),
            Biquad::new(fs, 40.0, FRAC_1_SQRT_2, |c| [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0]),
        ])
    }

    pub fn step(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |v, f| f.step(v))
    }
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
    fn passes_signal_band_and_rejects_mains_and_offset() {
        assert!(gain(10.0) > 0.95);
        assert!(gain(50.0) < 0.05);
        let mut filter = Monitor::new(300.0);
        let last = (0..3000).map(|_| filter.step(1000.0)).last().unwrap();
        assert!(last.abs() < 1.0);
    }
}
