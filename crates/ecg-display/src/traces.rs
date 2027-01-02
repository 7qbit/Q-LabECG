//! Bereitet Samples auf und verteilt sie auf die sichtbaren Ableitungen.
use ecg_core::{filter::Monitor, protocol};
use slint::{Model, VecModel, Image};

use crate::sweep::{Palette, Sweep, PX_PER_MM, TILES, WIDTH};

const FS: f32 = protocol::SAMPLE_RATE_HZ as f32;
const MM_PER_SECOND: f32 = 25.0;
const COLUMNS_PER_SAMPLE: f32 = MM_PER_SECOND * PX_PER_MM as f32 / FS;
/// Vorläufig, nicht kalibriert.
const COUNTS_PER_MV: f32 = 6553.6;
const AREA_HEIGHT: usize = 696;
pub const LANE_GAP: usize = 4;

pub fn lane_height(lanes: usize) -> usize {
    (AREA_HEIGHT - (lanes - 1) * LANE_GAP) / lanes
}

pub struct Traces {
    palette: Palette,
    filters: [Monitor; 2],
    /// Indizes der sichtbaren Ableitungen.
    leads: Vec<usize>,
    sweeps: Vec<Sweep>,
    range: Vec<(f32, f32)>,
    phase: f32,
    flat_phase: f32,
}

impl Traces {
    pub fn new(leads: Vec<usize>, palette: Palette) -> Self {
        let height = lane_height(leads.len());
        Self {
            palette,
            filters: [Monitor::new(FS), Monitor::new(FS)],
            sweeps: leads.iter().map(|_| Sweep::new(height, palette)).collect(),
            range: vec![(f32::MAX, f32::MIN); leads.len()],
            leads,
            phase: 0.0,
            flat_phase: 0.0,
        }
    }

    pub fn reset_filters(&mut self) {
        self.filters = [Monitor::new(FS), Monitor::new(FS)];
    }

    pub fn push(&mut self, (i, ii): (i16, i16), mm_per_mv: f32, draw: bool) {
        let i = self.filters[0].step(f32::from(i));
        let ii = self.filters[1].step(f32::from(ii));
        if !draw {
            return;
        }
        let values = protocol::derive(i, ii);
        let scale = mm_per_mv * PX_PER_MM as f32 / COUNTS_PER_MV;
        for (range, &lead) in self.range.iter_mut().zip(&self.leads) {
            let y = values[lead] * scale;
            *range = (range.0.min(y), range.1.max(y));
        }
        self.phase += COLUMNS_PER_SAMPLE;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            for (sweep, range) in self.sweeps.iter_mut().zip(&mut self.range) {
                sweep.push(range.0, range.1, sweep.palette.signal);
                *range = (f32::MAX, f32::MIN);
            }
        }
    }

    /// Neues Papier in anderen Farben; alte Kurven entfallen.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
        self.blank();
    }

    /// Entfernt alle Kurven und zeigt sofort die blaue Nulllinie.
    pub fn blank(&mut self) {
        let height = lane_height(self.leads.len());
        for sweep in &mut self.sweeps {
            *sweep = Sweep::new(height, self.palette);
            (0..WIDTH).for_each(|_| sweep.push(0.0, 0.0, self.palette.no_signal));
        }
    }

    /// Blaue Nulllinie für die Zeit ohne Daten.
    pub fn flat(&mut self, seconds: f32) {
        self.flat_phase += seconds * MM_PER_SECOND * PX_PER_MM as f32;
        while self.flat_phase >= 1.0 {
            self.flat_phase -= 1.0;
            self.sweeps.iter_mut().for_each(|s| s.push(0.0, 0.0, s.palette.no_signal));
        }
    }

    pub fn publish(&mut self, tiles: &VecModel<Image>) {
        for (lane, sweep) in self.sweeps.iter_mut().enumerate() {
            for (tile, image) in sweep.take_dirty() {
                tiles.set_row_data(lane * TILES + tile, image);
            }
        }
    }
}
