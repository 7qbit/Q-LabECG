//! Zeilenprotokoll vom Dienst zur Anzeige (Unix-Socket).
use std::fmt;

pub const SOCKET: &str = "/run/ecgd/live.sock";

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Searching,
    Connected { battery: Option<u8> },
    Samples(Vec<(i16, i16)>),
    Rhythm(Option<crate::rate::Rhythm>),
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Searching => write!(f, "S"),
            Self::Connected { battery: Some(b) } => write!(f, "C {b}"),
            Self::Connected { battery: None } => write!(f, "C"),
            Self::Samples(pairs) => {
                write!(f, "D")?;
                pairs.iter().try_for_each(|(i, ii)| write!(f, " {i} {ii}"))
            }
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
            ("S", []) => Self::Searching,
            ("C", []) => Self::Connected { battery: None },
            ("C", [b]) => Self::Connected { battery: Some(b.parse().ok()?) },
            ("D", values) if values.len() % 2 == 0 => Self::Samples(
                values.chunks(2).map(|c| Some((c[0].parse().ok()?, c[1].parse().ok()?))).collect::<Option<_>>()?,
            ),
            ("R", []) => Self::Rhythm(None),
            ("R", [bpm, rmssd]) => Self::Rhythm(Some(crate::rate::Rhythm {
                bpm: bpm.parse().ok()?,
                rmssd_ms: rmssd.parse().ok()?,
            })),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for message in [
            Message::Searching,
            Message::Connected { battery: Some(92) },
            Message::Samples(vec![(1, -2), (300, 4)]),
            Message::Rhythm(Some(crate::rate::Rhythm { bpm: 60.0, rmssd_ms: 12.5 })),
            Message::Rhythm(None),
        ] {
            assert_eq!(Message::parse(&message.to_string()), Some(message));
        }
        assert_eq!(Message::parse("D 1"), None);
    }
}
