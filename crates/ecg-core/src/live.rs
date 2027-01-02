//! Zeilenprotokoll vom Dienst zur Anzeige (Unix-Socket).
use std::fmt;

pub const SOCKET: &str = "/run/ecgd/live.sock";

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Wartet auf "Start". `lost`: die letzte Messung endete durch Signalverlust.
    Idle { lost: bool },
    Searching,
    Connected { battery: Option<u8> },
    Samples(Vec<(i16, i16)>),
    /// So viele Samples waren Störung und werden nicht gezeichnet.
    Noise(u32),
    /// Alter der Schlagspitze in Samples, bezogen auf das zuletzt gesendete.
    Beat(u32),
    Rhythm(Option<crate::rate::Rhythm>),
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Idle { lost: false } => write!(f, "I"),
            Self::Idle { lost: true } => write!(f, "L"),
            Self::Searching => write!(f, "S"),
            Self::Connected { battery: Some(b) } => write!(f, "C {b}"),
            Self::Connected { battery: None } => write!(f, "C"),
            Self::Samples(pairs) => {
                write!(f, "D")?;
                pairs.iter().try_for_each(|(i, ii)| write!(f, " {i} {ii}"))
            }
            Self::Noise(n) => write!(f, "N {n}"),
            Self::Beat(age) => write!(f, "B {age}"),
            Self::Rhythm(Some(r)) => write!(f, "R {} {}", r.bpm, r.rmssd_ms),
            Self::Rhythm(None) => write!(f, "R"),
        }
    }
}

impl Message {
    pub fn parse(line: &str) -> Option<Self> {
        let mut parts = line.split_ascii_whitespace();
        let tag = parts.next()?;
        let rest: Vec<&str> = parts.collect();
        Some(match (tag, rest.as_slice()) {
            ("I", []) => Self::Idle { lost: false },
            ("L", []) => Self::Idle { lost: true },
            ("S", []) => Self::Searching,
            ("C", []) => Self::Connected { battery: None },
            ("C", [b]) => Self::Connected { battery: Some(b.parse().ok()?) },
            ("D", values) if values.len() % 2 == 0 => Self::Samples(
                values.chunks(2).map(|c| Some((c[0].parse().ok()?, c[1].parse().ok()?))).collect::<Option<_>>()?,
            ),
            ("N", [n]) => Self::Noise(n.parse().ok()?),
            ("B", [age]) => Self::Beat(age.parse().ok()?),
            ("R", []) => Self::Rhythm(None),
            ("R", [bpm, rmssd]) => Self::Rhythm(Some(crate::rate::Rhythm {
                bpm: bpm.parse().ok()?,
                rmssd_ms: rmssd.parse().ok()?,
            })),
            _ => return None,
        })
    }
}

/// Befehle der Anzeige an den Dienst, je eine Zeile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Start,
    Stop,
    /// Nur Ableitung I (zwei Daumen, kein Bein).
    SingleLead(bool),
    PowerOff,
    /// Während einer Aufnahme später trennen.
    Patient(bool),
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::SingleLead(true) => "leads 1",
            Self::SingleLead(false) => "leads 6",
            Self::PowerOff => "poweroff",
            Self::Patient(true) => "patient on",
            Self::Patient(false) => "patient off",
        })
    }
}

impl Command {
    pub fn parse(line: &str) -> Option<Self> {
        use Command::{Patient, PowerOff, SingleLead, Start, Stop};
        [Start, Stop, SingleLead(true), SingleLead(false), PowerOff, Patient(true), Patient(false)]
            .into_iter()
            .find(|c| c.to_string() == line.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for message in [
            Message::Searching,
            Message::Idle { lost: false },
            Message::Idle { lost: true },
            Message::Beat(40),
            Message::Noise(75),
            Message::Connected { battery: Some(92) },
            Message::Samples(vec![(1, -2), (300, 4)]),
            Message::Rhythm(Some(crate::rate::Rhythm { bpm: 60.0, rmssd_ms: 12.5 })),
            Message::Rhythm(None),
        ] {
            assert_eq!(Message::parse(&message.to_string()), Some(message));
        }
        assert_eq!(Message::parse("D 1"), None);
        assert_eq!(Command::parse("leads 1\n"), Some(Command::SingleLead(true)));
        assert_eq!(Command::parse("rm -rf"), None);
    }
}
