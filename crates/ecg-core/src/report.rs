//! PDF-Bericht einer Aufnahme: 25 mm/s, 10 mm/mV (unkalibriert), 10 s je Seite.
//! Keine Bewertung, nur Kurven und Messwerte.
use crate::{
    filter,
    pdf::{self, Canvas},
    protocol,
    recording::Recording,
};

const FS: usize = protocol::SAMPLE_RATE_HZ as usize;
const PAGE_SECONDS: usize = 10;
const MM_PER_SECOND: f32 = 25.0;
const MM_PER_MV: f32 = 10.0;
/// Vorläufig, nicht kalibriert.
pub const COUNTS_PER_MV: f32 = 6553.6;
const LEFT: f32 = 16.0;
const CALIBRATION: f32 = 8.0;
const TOP: f32 = 180.0;
const BOTTOM: f32 = 12.0;

pub struct Header<'a> {
    pub name: &'a str,
    pub birthday: &'a str,
    /// Datum und Uhrzeit der Aufnahme.
    pub recorded: &'a str,
    pub version: &'a str,
}

fn lane_middle(lane: usize, lanes: usize) -> f32 {
    let height = (TOP - BOTTOM) / lanes as f32;
    TOP - height * (lane as f32 + 0.5)
}

fn paper(lanes: usize) -> Canvas {
    let mut c = Canvas::default();
    let width = CALIBRATION + PAGE_SECONDS as f32 * MM_PER_SECOND;
    let rows = (TOP - BOTTOM) as usize;
    let columns = width as usize;
    for (step, line_width, color) in [(1, 0.05, [0.97, 0.84, 0.84]), (5, 0.12, [0.92, 0.66, 0.66])] {
        c.stroke(line_width, color);
        (0..=columns).step_by(step).for_each(|x| c.line((LEFT + x as f32, BOTTOM), (LEFT + x as f32, TOP)));
        (0..=rows).step_by(step).for_each(|y| c.line((LEFT, BOTTOM + y as f32), (LEFT + width, BOTTOM + y as f32)));
    }
    // Eichzacke 1 mV, 0,2 s
    c.stroke(0.25, [0.0, 0.0, 0.0]);
    for lane in 0..lanes {
        let y = lane_middle(lane, lanes);
        c.polyline([(LEFT, y), (LEFT + 1.5, y), (LEFT + 1.5, y + MM_PER_MV), (LEFT + 6.5, y + MM_PER_MV), (LEFT + 6.5, y), (LEFT + 8.0, y)]);
    }
    c
}

pub fn pdf(recording: &Recording, header: &Header) -> Vec<u8> {
    let leads: &[usize] = if recording.single { &[0] } else { &[0, 1, 2, 3, 4, 5] };
    let filtered = filter::offline(&recording.samples);
    let derived: Vec<Option<[f32; 6]>> = filtered.iter().map(|s| s.map(|(i, ii)| protocol::derive(i, ii))).collect();
    let count = recording.samples.len().div_ceil(PAGE_SECONDS * FS).max(1);
    let kind = if recording.single { "1-Kanal-EKG" } else { "6-Kanal-EKG" };
    let value = |v: Option<f32>, unit: &str| v.map_or("–".to_owned(), |v| format!("{v:.0} {unit}"));
    let or_dash = |s: &str| if s.is_empty() { "–".to_owned() } else { s.to_owned() };

    let pages: Vec<Canvas> = (0..count)
        .map(|page| {
            let mut c = Canvas::default();
            c.background();
            c.text(16.0, 200.0, 15.0, true, &format!("Q-LabECG  {kind}"));
            c.text(16.0, 193.0, 10.0, false, &format!("Name: {}    Geburtsdatum: {}", or_dash(header.name), or_dash(header.birthday)));
            c.text(
                16.0,
                187.5,
                10.0,
                false,
                &format!(
                    "Aufnahme: {}    Dauer: {} s    Puls (Median): {}    RMSSD: {}",
                    header.recorded,
                    recording.seconds(),
                    value(recording.bpm, "/min"),
                    value(recording.rmssd_ms, "ms")
                ),
            );
            c.text(250.0, 200.0, 9.0, false, &format!("Seite {} von {count}", page + 1));
            c.text(
                16.0,
                7.0,
                8.0,
                true,
                "Keine validierte klinische Software, kein Medizinprodukt. Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.",
            );
            c.text(
                16.0,
                3.0,
                7.0,
                false,
                &format!("25 mm/s, 10 mm/mV (Skala unkalibriert), 0,5–40 Hz, 50-Hz-Kerbfilter. Lücken: Störung oder kein Kontakt. Keine Bewertung. Version {}", header.version),
            );
            let start = page * PAGE_SECONDS * FS;
            let window = &derived[start.min(derived.len())..(start + PAGE_SECONDS * FS).min(derived.len())];
            c.stroke(0.22, [0.0, 0.0, 0.0]);
            for (lane, &lead) in leads.iter().enumerate() {
                let middle = lane_middle(lane, leads.len());
                c.text(3.0, middle - 1.0, 10.0, true, protocol::LEADS[lead]);
                let mut run = Vec::new();
                for (n, sample) in window.iter().enumerate() {
                    match sample {
                        Some(values) => run.push((
                            LEFT + CALIBRATION + n as f32 * MM_PER_SECOND / FS as f32,
                            (middle + values[lead] / COUNTS_PER_MV * MM_PER_MV).clamp(BOTTOM, TOP),
                        )),
                        None => c.polyline(run.drain(..)),
                    }
                }
                c.polyline(run);
            }
            c
        })
        .collect();
    pdf::document(&paper(leads.len()), &pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produces_one_page_per_ten_seconds() {
        let recording = Recording { samples: vec![Some((100, 200)); 25 * FS], ..Recording::default() };
        let header = Header { name: "Testperson Müller", birthday: "01.01.2000", recorded: "02.01.2027 12:00", version: "test" };
        let data = pdf(&recording, &header);
        assert!(data.starts_with(b"%PDF-1.5") && data.ends_with(b"%%EOF\n"));
        assert!(String::from_utf8_lossy(&data).contains("/Count 3"));
        assert!(data.len() < 200_000, "{}", data.len());
    }
}
