//! Erkennt, ob ein brauchbares Signal ankommt (Kontakt), ohne es zu bewerten.

/// Nach dem Verbinden schwingen Kontakt und Filter ein.
const GRACE_S: u32 = 12;
/// So viele unbrauchbare Sekunden in Folge gelten als Signalverlust.
const BAD_LIMIT_S: u32 = 5;
/// Während einer Aufnahme: mehr Anlauf und mehr Geduld.
const PATIENT_GRACE_S: u32 = 30;
const PATIENT_BAD_LIMIT_S: u32 = 10;
const RAIL: u16 = 30_000;
const FLAT_RAW: i32 = 40;
const WILD_FILTERED: f32 = 15_000.0;

#[derive(Default)]
pub struct ContactMonitor {
    fs: u32,
    n: u32,
    seconds: u32,
    bad_seconds: u32,
    railed: u32,
    raw: Option<(i16, i16)>,
    filtered: Option<(f32, f32)>,
    since_beat: u32,
    patient: bool,
}

impl ContactMonitor {
    pub fn new(fs: u32) -> Self {
        Self { fs, ..Self::default() }
    }

    pub fn set_patient(&mut self, patient: bool) {
        self.patient = patient;
    }

    /// Ein Sample der überwachten Ableitung. `true`, sobald das Signal verloren ist.
    pub fn step(&mut self, raw: i16, filtered: f32, beat: bool) -> bool {
        self.n += 1;
        self.since_beat = if beat { 0 } else { self.since_beat + 1 };
        self.railed += u32::from(raw.unsigned_abs() >= RAIL);
        let (lo, hi) = self.raw.unwrap_or((raw, raw));
        self.raw = Some((lo.min(raw), hi.max(raw)));
        let (lo, hi) = self.filtered.unwrap_or((filtered, filtered));
        self.filtered = Some((lo.min(filtered), hi.max(filtered)));
        if self.n < self.fs {
            return false;
        }
        let flat = self.raw.take().is_some_and(|(lo, hi)| i32::from(hi) - i32::from(lo) < FLAT_RAW);
        let wild = self.filtered.take().is_some_and(|(lo, hi)| hi - lo > WILD_FILTERED);
        let bad = flat || wild || self.railed > self.fs / 20 || self.since_beat > 3 * self.fs;
        self.n = 0;
        self.railed = 0;
        self.seconds += 1;
        let (grace, limit) =
            if self.patient { (PATIENT_GRACE_S, PATIENT_BAD_LIMIT_S) } else { (GRACE_S, BAD_LIMIT_S) };
        self.bad_seconds = if bad && self.seconds > grace { self.bad_seconds + 1 } else { 0 };
        self.bad_seconds >= limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sekunden bis zum gemeldeten Verlust.
    fn lost_after(signal: impl Fn(u32) -> (i16, bool)) -> Option<u32> {
        let mut monitor = ContactMonitor::new(300);
        (0..300 * 30).find_map(|n| {
            let (v, beat) = signal(n);
            monitor.step(v, f32::from(v), beat).then_some((n + 1) / 300)
        })
    }

    fn good(n: u32) -> (i16, bool) {
        (if n % 240 < 6 { 3000 } else { (n % 7) as i16 * 20 }, n % 240 == 0)
    }

    #[test]
    fn good_signal_stays() {
        assert_eq!(lost_after(good), None);
    }

    #[test]
    fn bad_seconds_after_good_signal() {
        for bad in [0i16, 32_000] {
            let seconds = lost_after(|n| if n < 6000 { good(n) } else { (bad, false) }).expect("Verlust");
            assert!((24..=28).contains(&seconds), "{seconds}");
        }
    }

    #[test]
    fn grace_period_after_connect() {
        assert_eq!(lost_after(|_| (0, false)), Some(GRACE_S + BAD_LIMIT_S));
    }
}
