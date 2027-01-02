//! Bereitet Samples auf und verteilt sie auf die sichtbaren Ableitungen.
use ecg_core::{
    enhance::{self, Enhancer},
    filter::Monitor,
    protocol,
};
use std::rc::Rc;

use slint::{Image, Model, VecModel};

use crate::{
    gain::AutoGain,
    playout::Sample,
    sweep::{Palette, Sweep, GAP, PX_PER_MM, WIDTH},
};

const FS: f32 = protocol::SAMPLE_RATE_HZ as f32;
/// Vorläufig, nicht kalibriert.
const COUNTS_PER_MV: f32 = 6553.6;
const AREA_HEIGHT: usize = 696;
pub const LANE_GAP: usize = 4;

pub fn lane_height(lanes: usize) -> usize {
    (AREA_HEIGHT - (lanes - 1) * LANE_GAP) / lanes
}

enum Filter {
    /// "Glätten": verzögert, dafür gerade Grundlinie und ruhige Kurve.
    Smooth([Enhancer; 2]),
    Monitor([Monitor; 2]),
}

impl Filter {
    fn new(smooth: bool) -> Self {
        if smooth {
            Self::Smooth(Default::default())
        } else {
            Self::Monitor([(); 2].map(|_| Monitor::new(FS)))
        }
    }

    fn step(&mut self, sample: Sample) -> Option<(f32, f32)> {
        match self {
            Self::Smooth(leads) => {
                let i = leads[0].step(sample.map(|s| f32::from(s.0)));
                let ii = leads[1].step(sample.map(|s| f32::from(s.1)));
                i.zip(ii)
            }
            Self::Monitor(leads) => sample.map(|(i, ii)| (leads[0].step(f32::from(i)), leads[1].step(f32::from(ii)))),
        }
    }
}

pub struct Traces {
    palette: Palette,
    smooth: bool,
    /// Pixelspalten je Sekunde (Vorschub).
    columns_per_second: f32,
    filter: Filter,
    /// Indizes der sichtbaren Ableitungen.
    leads: Vec<usize>,
    sweeps: Vec<Sweep>,
    range: Vec<(f32, f32)>,
    gains: Vec<AutoGain>,
    phase: f32,
    flat_phase: f32,
}

impl Traces {
    pub fn new(leads: Vec<usize>, palette: Palette, smooth: bool, mm_per_second: u32) -> Self {
        let height = lane_height(leads.len());
        Self {
            palette,
            smooth,
            columns_per_second: (mm_per_second as usize * PX_PER_MM) as f32,
            filter: Filter::new(smooth),
            sweeps: leads.iter().map(|_| Sweep::new(height, palette)).collect(),
            range: vec![(f32::MAX, f32::MIN); leads.len()],
            gains: leads.iter().map(|_| AutoGain::new(height as f32 / 2.0 - 3.0)).collect(),
            leads,
            phase: 0.0,
            flat_phase: 0.0,
        }
    }

    pub fn reset_filters(&mut self) {
        self.filter = Filter::new(self.smooth);
    }

    /// Alte und neue Zeitachse nicht mischen: Papier leeren.
    pub fn set_speed(&mut self, mm_per_second: u32) {
        self.columns_per_second = (mm_per_second as usize * PX_PER_MM) as f32;
        self.blank();
    }

    pub fn set_smooth(&mut self, smooth: bool) {
        self.smooth = smooth;
        self.reset_filters();
    }

    /// Verzögerung durch den Filter in Sekunden.
    pub fn delay(&self) -> f32 {
        if self.smooth { enhance::DELAY as f32 / FS } else { 0.0 }
    }

    /// Störungen (`None`) erscheinen als blaue Linie im Tempo der Kurve.
    pub fn push(&mut self, sample: Sample, mm_per_mv: u32, draw: bool) {
        let filtered = self.filter.step(sample);
        if draw {
            self.plot(filtered, mm_per_mv);
        }
    }

    /// So viele Samples füllen die Breite einmal.
    pub fn page_samples(&self) -> usize {
        ((WIDTH - GAP) as f32 / self.columns_per_second * FS) as usize
    }

    /// Bereits gefilterte, gespeicherte Werte zeichnen (auf leerem Papier).
    pub fn draw_page(&mut self, samples: &[Option<(f32, f32)>], mm_per_mv: u32) {
        // Verstärkung vorab bestimmen, damit sie auf der ganzen Seite gleich ist
        let pixels_per_mm = PX_PER_MM as f32 / COUNTS_PER_MV;
        for &(i, ii) in samples.iter().flatten() {
            let values = protocol::derive(i, ii);
            for (gain, &lead) in self.gains.iter_mut().zip(&self.leads) {
                gain.limit(values[lead].abs() * pixels_per_mm, mm_per_mv);
            }
        }
        samples.iter().for_each(|&s| self.plot(s, mm_per_mv));
    }

    fn plot(&mut self, filtered: Option<(f32, f32)>, mm_per_mv: u32) {
        let Some((i, ii)) = filtered else {
            self.flat(1.0 / FS);
            return;
        };
        let values = protocol::derive(i, ii);
        let pixels_per_mm = PX_PER_MM as f32 / COUNTS_PER_MV;
        for ((range, gain), &lead) in self.range.iter_mut().zip(&mut self.gains).zip(&self.leads) {
            let y = values[lead] * pixels_per_mm * gain.step(values[lead].abs() * pixels_per_mm, mm_per_mv) as f32;
            *range = (range.0.min(y), range.1.max(y));
        }
        self.phase += self.columns_per_second / FS;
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

    /// Tatsächlich verwendete mm/mV je Spur, sobald gezeichnet wurde.
    pub fn gains(&self) -> impl Iterator<Item = Option<u32>> + '_ {
        self.gains.iter().map(AutoGain::current)
    }

    pub fn heads(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.sweeps.iter().map(Sweep::head)
    }

    /// Blaue Nulllinie für die Zeit ohne Daten.
    pub fn flat(&mut self, seconds: f32) {
        self.flat_phase += seconds * self.columns_per_second;
        while self.flat_phase >= 1.0 {
            self.flat_phase -= 1.0;
            self.sweeps.iter_mut().for_each(|s| s.push(0.0, 0.0, s.palette.no_signal));
        }
    }

    pub fn publish(&mut self, lanes: &[Rc<VecModel<Image>>]) {
        for (sweep, tiles) in self.sweeps.iter_mut().zip(lanes) {
            for (tile, image) in sweep.take_dirty() {
                tiles.set_row_data(tile, image);
            }
        }
    }
}
