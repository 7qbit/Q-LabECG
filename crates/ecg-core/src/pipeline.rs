//! Fensterweise Auswertung: erst prüfen, dann an die Anzeige weitergeben. Ohne Ein-/Ausgabe.
use crate::{
    contact::ContactCheck,
    filter::Monitor,
    gate::{Gate, WindowStats, WINDOW},
    live::Message,
    protocol,
    quality::ContactMonitor,
    rate::RateDetector,
};

const FS: u32 = protocol::SAMPLE_RATE_HZ;

#[derive(Default)]
pub struct Output {
    pub messages: Vec<Message>,
    /// Das Signal ist verloren.
    pub lost: bool,
    /// Kennzahlen des letzten Fensters je Ableitung, zum Einstellen der Schwellen.
    pub stats: [WindowStats; 2],
    /// Das letzte Fenster sah nach offenen Elektroden aus.
    pub open: bool,
}

pub struct Signal {
    single: bool,
    pairs: Vec<(i16, i16)>,
    filters: [Monitor; 2],
    gates: [Gate; 2],
    detector: RateDetector,
    contact: ContactMonitor,
    electrodes: ContactCheck,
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
            electrodes: ContactCheck::new(fs, single),
        }
    }

    pub fn push(&mut self, pairs: &[(i16, i16)]) -> Output {
        self.pairs.extend_from_slice(pairs);
        let mut output = Output::default();
        while self.pairs.len() >= WINDOW {
            let window: Vec<(i16, i16)> = self.pairs.drain(..WINDOW).collect();
            self.window(&window, &mut output);
        }
        output
    }

    fn window(&mut self, window: &[(i16, i16)], output: &mut Output) {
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
        output.stats = stats;
        output.open = !self.electrodes.check(window);
        clean &= !output.open;

        let monitored = usize::from(!self.single);
        let mut beat_age = None;
        for (n, (&value, &sample)) in filtered[monitored].iter().zip(&raw[monitored]).enumerate() {
            let beat = self.detector.step(value).filter(|_| clean);
            if let Some(age) = beat {
                beat_age = Some(age + (WINDOW - 1 - n) as u32);
            }
            output.lost |= self.contact.step(sample, value, beat.is_some());
        }
        if clean {
            output.messages.push(Message::Samples(window.to_vec()));
        } else {
            self.detector.interrupt();
            output.messages.push(Message::Noise(WINDOW as u32));
        }
        if let Some(age) = beat_age {
            output.messages.push(Message::Beat(age));
        }
        if beat_age.is_some() || !clean {
            output.messages.push(Message::Rhythm(self.detector.rhythm()));
        }
    }
}
