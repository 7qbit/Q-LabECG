//! Was nach wie langer Ruhe passiert. Ohne Ein-/Ausgabe.
use std::time::Duration;

use crate::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum Stage {
    Active,
    DisplayOff,
    /// Anzeige aus und keine Suche nach der Kardia.
    Standby,
    PowerOff,
}

/// Ruhe heißt: keine Berührung und keine Messung.
pub fn stage(idle: Duration, settings: &Settings) -> Stage {
    let reached = |minutes: u32| minutes > 0 && idle >= Duration::from_secs(u64::from(minutes) * 60);
    if reached(settings.power_off) {
        Stage::PowerOff
    } else if reached(settings.standby) {
        Stage::Standby
    } else if reached(settings.display_off) {
        Stage::DisplayOff
    } else {
        Stage::Active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_follow_the_configured_minutes() {
        let settings = Settings { display_off: 5, standby: 15, power_off: 0, ..Settings::default() };
        let at = |minutes: u64| stage(Duration::from_secs(minutes * 60), &settings);
        assert_eq!(at(4), Stage::Active);
        assert_eq!(at(5), Stage::DisplayOff);
        assert_eq!(at(600), Stage::Standby);
    }

    #[test]
    fn everything_off_never_sleeps() {
        let settings = Settings { display_off: 0, standby: 0, power_off: 0, ..Settings::default() };
        assert_eq!(stage(Duration::from_secs(1 << 30), &settings), Stage::Active);
    }
}
