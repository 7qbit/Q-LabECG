//! Bedienwahl, die Neustart und Ausschalten überlebt.
use std::{fs, io, path::PathBuf};

use crate::records::KEEP;

/// systemd setzt `STATE_DIRECTORY` (siehe Unit).
pub fn state_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("STATE_DIRECTORY").unwrap_or_else(|| ".".into()))
}

/// Passt eine Ableitung nicht in ihre Spur, wird nur sie kleiner gezeichnet.
pub const GAINS: [u32; 6] = [5, 10, 15, 20, 25, 30];
pub const SPEEDS: [u32; 3] = [25, 30, 35];
pub const DURATIONS: [u32; 9] = [0, 15, 30, 60, 90, 120, 180, 300, 600];
pub const DISPLAY_OFF: [u32; 6] = [0, 1, 2, 5, 10, 30];
pub const STANDBY: [u32; 5] = [0, 10, 15, 30, 60];
pub const POWER_OFF: [u32; 5] = [0, 15, 30, 60, 120];
/// Aus oder Nummer des Netzwerkziels.
pub const AUTO_SEND: [u32; 4] = [0, 1, 2, 3];
pub const ZONES: [&str; 16] = [
    "Europe/Berlin", "Europe/Vienna", "Europe/Zurich", "Europe/London",
    "Europe/Istanbul", "Europe/Moscow", "Asia/Dubai", "Asia/Tehran",
    "Asia/Kolkata", "Asia/Shanghai", "Asia/Tokyo", "Australia/Sydney",
    "America/New_York", "America/Chicago", "America/Los_Angeles", "UTC",
];

/// Nächster Wert der Auswahl, reihum.
pub fn next(options: &[u32], current: u32) -> u32 {
    let index = options.iter().position(|&o| o == current).map_or(0, |i| i + 1);
    options[index % options.len()]
}

fn choice(options: &[u32], text: &str, fallback: u32) -> u32 {
    text.parse().ok().filter(|v| options.contains(v)).unwrap_or(fallback)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub dark: bool,
    pub sound: bool,
    pub smooth: bool,
    pub single_lead: bool,
    /// mm je mV und mm je Sekunde, wie auf EKG-Papier.
    pub gain: u32,
    pub speed: u32,
    /// Aufnahmedauer in Sekunden, 0 = nur Live.
    pub duration: u32,
    pub zone: &'static str,
    /// Energiesparzeiten in Minuten, 0 = nie.
    pub display_off: u32,
    pub standby: u32,
    pub power_off: u32,
    /// Höchstzahl gespeicherter Aufnahmen.
    pub keep: u32,
    /// Gespeicherte PDFs selbst in diesem Netzwerkziel ablegen (1 bis 3), 0 = nicht.
    pub auto_send: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { dark: true, sound: false, smooth: true, single_lead: false, gain: 15, speed: 25, duration: 0, zone: ZONES[0], display_off: 10, standby: 30, power_off: 0, keep: 50, auto_send: 1 }
    }
}

impl Settings {
    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let flag = value == "true";
            match key {
                "dark" => settings.dark = flag,
                "sound" => settings.sound = flag,
                "smooth" => settings.smooth = flag,
                "single_lead" => settings.single_lead = flag,
                "gain_mm" => settings.gain = choice(&GAINS, value, settings.gain),
                "speed" => settings.speed = choice(&SPEEDS, value, settings.speed),
                "duration" => settings.duration = choice(&DURATIONS, value, settings.duration),
                "zone" => settings.zone = ZONES.into_iter().find(|&z| z == value).unwrap_or(settings.zone),
                "display_off" => settings.display_off = choice(&DISPLAY_OFF, value, settings.display_off),
                "standby" => settings.standby = choice(&STANDBY, value, settings.standby),
                "keep" => settings.keep = choice(&KEEP, value, settings.keep),
                "auto_send" => settings.auto_send = choice(&AUTO_SEND, value, settings.auto_send),
                "power_off" => settings.power_off = choice(&POWER_OFF, value, settings.power_off),
                _ => {}
            }
        }
        settings
    }

    fn render(&self) -> String {
        let Self { dark, sound, smooth, single_lead, gain, speed, duration, zone, display_off, standby, power_off, keep, auto_send } = self;
        format!("dark={dark}\nsound={sound}\nsmooth={smooth}\nsingle_lead={single_lead}\ngain_mm={gain}\nspeed={speed}\nduration={duration}\nzone={zone}\ndisplay_off={display_off}\nstandby={standby}\npower_off={power_off}\nkeep={keep}\nauto_send={auto_send}\n")
    }

    fn path() -> PathBuf {
        state_dir().join("settings")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path()).map_or_else(|_| Self::default(), |t| Self::parse(&t))
    }

    /// Erst vollständig schreiben, dann umbenennen: kein halber Stand bei Stromausfall.
    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        let temporary = path.with_extension("tmp");
        let mut file = fs::File::create(&temporary)?;
        io::Write::write_all(&mut file, self.render().as_bytes())?;
        file.sync_all()?;
        fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tolerates_garbage() {
        let changed = Settings { dark: false, sound: false, smooth: false, single_lead: true, gain: 20, speed: 35, duration: 90, zone: "UTC", display_off: 0, standby: 60, power_off: 120, keep: 100, auto_send: 0 };
        assert_eq!(Settings::parse(&changed.render()), changed);
        assert_eq!(Settings::parse("x\ngain=abc\n"), Settings::default());
    }
}
