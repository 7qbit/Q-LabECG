//! Jitterpuffer: Bluetooth liefert in Schüben, gezeichnet wird im Takt der Abtastrate.
use std::collections::VecDeque;

/// Angestrebter Vorrat (0,2 s).
const TARGET: f32 = 60.0;

#[derive(Default)]
pub struct Playout {
    queue: VecDeque<(i16, i16)>,
    credit: f32,
}

impl Playout {
    pub fn push(&mut self, samples: impl IntoIterator<Item = (i16, i16)>) {
        self.queue.extend(samples);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Verzögerung, mit der ein jetzt eintreffendes Sample gezeichnet wird, in s.
    pub fn delay(&self, fs: f32) -> f32 {
        self.queue.len() as f32 / fs
    }

    /// Die in `elapsed` Sekunden fälligen Samples. Weicht der Vorrat vom Ziel ab,
    /// läuft die Ausgabe sanft schneller oder langsamer statt zu springen.
    pub fn take(&mut self, elapsed: f32, fs: f32) -> impl Iterator<Item = (i16, i16)> + '_ {
        let speed = (1.0 + (self.queue.len() as f32 - TARGET) / fs).clamp(0.8, 2.0);
        self.credit += elapsed * fs * speed;
        let due = (self.credit as usize).min(self.queue.len());
        // bei leerem Puffer nichts ansparen, sonst folgt ein Sprung
        self.credit = (self.credit - due as f32).min(1.0);
        self.queue.drain(..due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_are_played_evenly_without_growing_backlog() {
        let mut playout = Playout::default();
        let mut taken = Vec::new();
        // 60 s: alle 90 ms ein Schub von 27 Samples, alle 30 ms ein Bild
        for frame in 0..2000 {
            if frame % 3 == 0 {
                playout.push([(0, 0); 27]);
            }
            taken.push(playout.take(0.03, 300.0).count());
        }
        assert!(taken[1000..].iter().all(|n| (6..=12).contains(n)));
        assert!(playout.delay(300.0) < 0.4);
    }
}
