//! Fensterweise Auswertung: erst prüfen, dann an die Anzeige weitergeben.
use ecg_core::{
    filter::Monitor,
    gate::{Gate, WindowStats, WINDOW},
    live::Message,
    protocol,
    quality::ContactMonitor,
    rate::RateDetector,
};

use crate::Hub;

const FS: u32 = protocol::SAMPLE_RATE_HZ;
/// Alle so vielen Fenster Kennzahlen ins Journal (5 s), zum Einstellen der Schwellen.
const LOG_EVERY: u32 = 20;

pub struct Signal {
    single: bool,
    pairs: Vec<(i16, i16)>,
    filters: [Monitor; 2],
    gates: [Gate; 2],
    detector: RateDetector,
    contact: ContactMonitor,
    windows: u32,
}

impl Signal {
    pub fn new(single: bool) -> Self {
        let fs = FS as f32;
        Self {
            single,
            pairs: Vec::with_capacity(WINDOW * 2),
            filters: [Monitor::new(fs), Monitor::new(fs)],
            gates: [Gate::new(fs), Gate::new(fs)],
            detector: RateDetector::new(fs),
            contact: ContactMonitor::new(FS),
            windows: 0,
        }
    }

    /// `true`, sobald das Signal verloren ist.
    pub fn push(&mut self, pairs: &[(i16, i16)], hub: &Hub) -> bool {
        self.pairs.extend_from_slice(pairs);
        let mut lost = false;
        while self.pairs.len() >= WINDOW {
            let window: Vec<(i16, i16)> = self.pairs.drain(..WINDOW).collect();
            lost |= self.window(&window, hub);
        }
        lost
    }

    fn window(&mut self, window: &[(i16, i16)], hub: &Hub) -> bool {
        let raw: [Vec<i16>; 2] = [window.iter().map(|p| p.0).collect(), window.iter().map(|p| p.1).collect()];
        let mut filtered: [Vec<f32>; 2] = Default::default();
        let mut stats = [WindowStats::default(); 2];
        let mut clean = true;
        // im 1-Kanal-Modus ist das Bein nicht angeschlossen: nur Ableitung I zählt
        for lead in 0..if self.single { 1 } else { 2 } {
            filtered[lead] = raw[lead].iter().map(|&v| self.filters[lead].step(f32::from(v))).collect();
            let (ok, s) = self.gates[lead].check(&raw[lead], &filtered[lead]);
            stats[lead] = s;
            clean &= ok;
        }
        self.windows += 1;
        if self.windows % LOG_EVERY == 0 {
            eprintln!("Signal sauber={clean} I={:?} II={:?}", stats[0], stats[1]);
        }

        let monitored = usize::from(!self.single);
        let (mut beat_age, mut lost) = (None, false);
        for (n, (&value, &sample)) in filtered[monitored].iter().zip(&raw[monitored]).enumerate() {
            let beat = self.detector.step(value).filter(|_| clean);
            if let Some(age) = beat {
                beat_age = Some(age + (WINDOW - 1 - n) as u32);
            }
            lost |= self.contact.step(sample, value, beat.is_some());
        }
        if clean {
            hub.send(Message::Samples(window.to_vec()));
        } else {
            self.detector.interrupt();
            hub.send(Message::Noise(WINDOW as u32));
        }
        if let Some(age) = beat_age {
            hub.send(Message::Beat(age));
        }
        if beat_age.is_some() || !clean {
            hub.send(Message::Rhythm(self.detector.rhythm()));
        }
        lost
    }
}
