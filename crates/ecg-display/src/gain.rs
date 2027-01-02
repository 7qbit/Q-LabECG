//! Verstärkung je Spur: die gewählte, außer die Ableitung passt damit nicht hinein.
use crate::settings::GAINS;

const BLOCK: u32 = 300; // 1 s
const BLOCKS: usize = 4;

pub struct AutoGain {
    /// Nutzbare Höhe über bzw. unter der Mittellinie in Pixeln.
    half_height: f32,
    /// Größte Auslenkung je Sekunde, in Pixeln bei 1 mm/mV.
    peaks: [f32; BLOCKS],
    block: usize,
    samples: u32,
    selected: u32,
    current: Option<u32>,
}

impl AutoGain {
    pub fn new(half_height: f32) -> Self {
        Self { half_height, peaks: [0.0; BLOCKS], block: 0, samples: 0, selected: 0, current: None }
    }

    pub fn current(&self) -> Option<u32> {
        self.current
    }

    fn fitting(&self, selected: u32) -> u32 {
        let peak = self.peaks.iter().fold(0.0f32, |m, &v| m.max(v));
        GAINS
            .into_iter()
            .rev()
            .find(|&g| g <= selected && peak * g as f32 <= self.half_height)
            .unwrap_or(GAINS[0])
    }

    /// Für ganze Seiten: Ausschlag dauerhaft berücksichtigen, ohne Erholung.
    pub fn limit(&mut self, deflection: f32, selected: u32) {
        self.peaks[self.block] = self.peaks[self.block].max(deflection);
        self.selected = selected;
        self.current = Some(self.fitting(selected));
        // Zählung nicht anstoßen: die Spitze bleibt für die ganze Seite gültig
        self.samples = 0;
    }

    /// Kleiner wird sofort, größer erst nach Sekunden ohne große Ausschläge.
    pub fn step(&mut self, deflection: f32, selected: u32) -> u32 {
        self.peaks[self.block] = self.peaks[self.block].max(deflection);
        self.samples += 1;
        let block_done = self.samples == BLOCK;
        let fitting = self.fitting(selected);
        let next = match self.current {
            Some(current) if selected == self.selected && fitting > current && !block_done => current,
            _ => fitting,
        };
        if block_done {
            self.samples = 0;
            self.block = (self.block + 1) % BLOCKS;
            self.peaks[self.block] = 0.0;
        }
        self.selected = selected;
        self.current = Some(next);
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_at_once_and_recovers_after_quiet_seconds() {
        let mut gain = AutoGain::new(50.0);
        assert_eq!(gain.step(1.0, 30), 30);
        assert_eq!(gain.step(3.0, 30), 15);
        assert_eq!(gain.step(1.0, 30), 15);
        let after: Vec<u32> = (0..BLOCK * BLOCKS as u32 + BLOCK).map(|_| gain.step(1.0, 30)).collect();
        assert_eq!((after[0], after[after.len() - 1]), (15, 30));
    }

    #[test]
    fn never_exceeds_selection_and_follows_it() {
        let mut gain = AutoGain::new(50.0);
        assert_eq!(gain.step(1.0, 10), 10);
        assert_eq!(gain.step(1.0, 25), 25);
        assert_eq!(gain.step(100.0, 25), 5);
    }
}
