//! Aufnahme einer festen Dauer aus den Nachrichten des Dienstes, ohne Ein-/Ausgabe.
//!
//! Die Zeit läuft über Störungen hinweg weiter, Lücken bleiben als solche erhalten.
use crate::protocol::SAMPLE_RATE_HZ;

const FS: usize = SAMPLE_RATE_HZ as usize;
/// Ohne Puls (z. B. unregelmäßiger Rhythmus) beginnt die Aufnahme nach so viel sauberem Signal.
const START_WITHOUT_PULSE: usize = 15 * FS;
/// So lange am Stück gestört bricht die Aufnahme ab.
const ABORT_AFTER: usize = 10 * FS;

pub type Sample = Option<(i16, i16)>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    /// Wartet auf sauberes Signal und Puls.
    Waiting,
    Running { seconds: u32 },
    Done,
    Aborted,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recording {
    pub single: bool,
    pub samples: Vec<Sample>,
    pub bpm: Option<f32>,
    pub rmssd_ms: Option<f32>,
}

impl Recording {
    pub fn seconds(&self) -> u32 {
        (self.samples.len() / FS) as u32
    }
}

pub struct Recorder {
    target: usize,
    waited: usize,
    noise_run: usize,
    started: bool,
    aborted: bool,
    rates: Vec<(f32, f32)>,
    recording: Recording,
}

fn median(mut values: Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied()
}

impl Recorder {
    pub fn new(seconds: u32, single: bool) -> Self {
        Self {
            target: seconds as usize * FS,
            waited: 0,
            noise_run: 0,
            started: false,
            aborted: false,
            rates: Vec::new(),
            recording: Recording { single, ..Recording::default() },
        }
    }

    pub fn progress(&self) -> Progress {
        if self.aborted {
            Progress::Aborted
        } else if !self.started {
            Progress::Waiting
        } else if self.recording.samples.len() >= self.target {
            Progress::Done
        } else {
            Progress::Running { seconds: self.recording.seconds() }
        }
    }

    fn open(&self) -> bool {
        matches!(self.progress(), Progress::Waiting | Progress::Running { .. })
    }

    fn append(&mut self, samples: impl Iterator<Item = Sample>) {
        let room = self.target.saturating_sub(self.recording.samples.len());
        self.recording.samples.extend(samples.take(room));
    }

    pub fn samples(&mut self, pairs: &[(i16, i16)]) {
        if !self.open() {
            return;
        }
        self.noise_run = 0;
        if !self.started {
            self.waited += pairs.len();
            self.started = self.waited >= START_WITHOUT_PULSE;
        }
        if self.started {
            self.append(pairs.iter().copied().map(Some));
        }
    }

    pub fn noise(&mut self, count: usize) {
        if !self.open() {
            return;
        }
        if !self.started {
            self.waited = 0;
            return;
        }
        self.noise_run += count;
        self.append(std::iter::repeat_n(None, count));
        self.aborted = self.noise_run >= ABORT_AFTER;
    }

    pub fn rhythm(&mut self, bpm: f32, rmssd_ms: f32) {
        if !self.open() {
            return;
        }
        self.started = true;
        self.rates.push((bpm, rmssd_ms));
    }

    /// Das Aufgenommene, auch nach Abbruch. `None`, wenn es zu wenig ist (unter 5 s).
    pub fn finish(mut self) -> Option<Recording> {
        // eine Störung am Ende gehört nicht dazu
        while self.recording.samples.last() == Some(&None) {
            self.recording.samples.pop();
        }
        self.recording.bpm = median(self.rates.iter().map(|r| r.0).collect());
        self.recording.rmssd_ms = median(self.rates.iter().map(|r| r.1).collect());
        (self.recording.samples.len() >= 5 * FS).then_some(self.recording)
    }
}

/// Dateiformat: Kopfzeilen `schlüssel=wert`, Leerzeile, dann int16 LE je Ableitung I und II.
const MAGIC: &str = "QECG1\n";
const GAP: i16 = i16::MIN;

pub fn encode(recording: &Recording) -> Vec<u8> {
    let number = |v: Option<f32>| v.map_or_else(String::new, |v| v.to_string());
    let mut data = format!(
        "{MAGIC}single={}\nbpm={}\nrmssd={}\nseconds={}\n\n",
        recording.single,
        number(recording.bpm),
        number(recording.rmssd_ms),
        recording.seconds()
    )
    .into_bytes();
    for sample in &recording.samples {
        let (i, ii) = sample.map_or((GAP, GAP), |(i, ii)| (i.max(GAP + 1), ii.max(GAP + 1)));
        data.extend_from_slice(&i.to_le_bytes());
        data.extend_from_slice(&ii.to_le_bytes());
    }
    data
}

pub fn decode(data: &[u8]) -> Option<Recording> {
    let body = data.strip_prefix(MAGIC.as_bytes())?;
    let end = body.windows(2).position(|w| w == b"\n\n")?;
    let mut recording = Recording::default();
    for (key, value) in std::str::from_utf8(&body[..end]).ok()?.lines().filter_map(|l| l.split_once('=')) {
        match key {
            "single" => recording.single = value == "true",
            "bpm" => recording.bpm = value.parse().ok(),
            "rmssd" => recording.rmssd_ms = value.parse().ok(),
            _ => {}
        }
    }
    recording.samples = body[end + 2..]
        .chunks_exact(4)
        .map(|c| {
            let i = i16::from_le_bytes([c[0], c[1]]);
            (i != GAP).then(|| (i, i16::from_le_bytes([c[2], c[3]])))
        })
        .collect();
    Some(recording)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: [(i16, i16); FS] = [(5, -7); FS];

    #[test]
    fn starts_with_pulse_and_stops_at_duration() {
        let mut recorder = Recorder::new(8, false);
        recorder.samples(&SECOND);
        assert_eq!(recorder.progress(), Progress::Waiting);
        recorder.rhythm(60.0, 20.0);
        (0..3).for_each(|_| recorder.samples(&SECOND));
        recorder.noise(FS);
        assert_eq!(recorder.progress(), Progress::Running { seconds: 4 });
        (0..9).for_each(|_| recorder.samples(&SECOND));
        assert_eq!(recorder.progress(), Progress::Done);
        let recording = recorder.finish().unwrap();
        assert_eq!((recording.seconds(), recording.bpm), (8, Some(60.0)));
        assert_eq!(recording.samples.iter().filter(|s| s.is_none()).count(), FS);
    }

    #[test]
    fn aborts_after_ten_seconds_of_noise_and_keeps_the_rest() {
        let mut recorder = Recorder::new(60, false);
        recorder.rhythm(60.0, 20.0);
        (0..6).for_each(|_| recorder.samples(&SECOND));
        recorder.noise(9 * FS);
        assert!(matches!(recorder.progress(), Progress::Running { .. }));
        recorder.noise(FS);
        assert_eq!(recorder.progress(), Progress::Aborted);
        assert_eq!(recorder.finish().unwrap().seconds(), 6);
    }

    #[test]
    fn starts_without_pulse_after_a_while() {
        let mut recorder = Recorder::new(30, false);
        (0..14).for_each(|_| recorder.samples(&SECOND));
        assert_eq!(recorder.progress(), Progress::Waiting);
        recorder.samples(&SECOND);
        assert!(matches!(recorder.progress(), Progress::Running { .. }));
    }

    #[test]
    fn file_round_trip() {
        let recording = Recording { single: true, samples: vec![Some((1, -2)), None, Some((i16::MAX, 3))], bpm: Some(72.5), rmssd_ms: None };
        assert_eq!(decode(&encode(&recording)), Some(recording));
        assert_eq!(decode(b"nichts"), None);
    }
}
