//! Bedienwahl, die Neustart und Ausschalten überlebt.
use std::{fs, io, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub dark: bool,
    pub sound: bool,
    pub blink: bool,
    pub smooth: bool,
    pub single_lead: bool,
    pub gain: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { dark: true, sound: false, blink: true, smooth: true, single_lead: false, gain: 0 }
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
                "blink" => settings.blink = flag,
                "smooth" => settings.smooth = flag,
                "single_lead" => settings.single_lead = flag,
                "gain" => settings.gain = value.parse().unwrap_or(0),
                _ => {}
            }
        }
        settings
    }

    fn render(&self) -> String {
        let Self { dark, sound, blink, smooth, single_lead, gain } = self;
        format!("dark={dark}\nsound={sound}\nblink={blink}\nsmooth={smooth}\nsingle_lead={single_lead}\ngain={gain}\n")
    }

    /// systemd setzt `STATE_DIRECTORY` (siehe Unit).
    fn path() -> PathBuf {
        PathBuf::from(std::env::var_os("STATE_DIRECTORY").unwrap_or_else(|| ".".into())).join("settings")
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
        let changed = Settings { dark: false, sound: false, blink: true, smooth: false, single_lead: true, gain: 2 };
        assert_eq!(Settings::parse(&changed.render()), changed);
        assert_eq!(Settings::parse("x\ngain=abc\n"), Settings::default());
    }
}
