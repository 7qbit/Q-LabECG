//! Uhrzeit in der gewählten Zeitzone (aus der Zeitzonen-Datenbank des Systems).
use jiff::{tz::TimeZone, Timestamp};

const WEEKDAYS: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

/// Datum und Uhrzeit (24 Stunden, mit Sekunden). Unbekannte Zone: UTC.
pub fn format(now: Timestamp, zone: &str) -> (String, String) {
    let local = now.to_zoned_datetime(TimeZone::get(zone).unwrap_or(TimeZone::UTC));
    let weekday = WEEKDAYS[local.weekday().to_monday_zero_offset() as usize];
    (
        format!("{weekday} {:02}.{:02}.{}", local.day(), local.month(), local.year()),
        format!("{:02}:{:02}:{:02}", local.hour(), local.minute(), local.second()),
    )
}

/// Kennung einer Aufnahme: `JJJJMMTT-HHMMSS`.
pub fn id(at: Timestamp, zone: &str) -> String {
    let local = at.to_zoned_datetime(TimeZone::get(zone).unwrap_or(TimeZone::UTC));
    format!("{}{:02}{:02}-{:02}{:02}{:02}", local.year(), local.month(), local.day(), local.hour(), local.minute(), local.second())
}

/// Der Pi hat keine Batterieuhr: Ohne Netzabgleich kann die Zeit falsch sein.
pub fn synchronised() -> bool {
    std::path::Path::new("/run/systemd/timesync/synchronized").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_zone_and_daylight_saving() {
        let winter: Timestamp = "2027-01-02T23:30:05Z".parse().unwrap();
        assert_eq!(format(winter, "Europe/Berlin"), ("So 03.01.2027".into(), "00:30:05".into()));
        let summer: Timestamp = "2027-07-01T12:00:00Z".parse().unwrap();
        assert_eq!(format(summer, "Europe/Berlin").1, "14:00:00");
        assert_eq!(id(summer, "Europe/Berlin"), "20270701-140000");
        assert_eq!(format(summer, "Nirgendwo/Stadt").1, "12:00:00");
    }
}
