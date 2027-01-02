//! Angaben für die Setup-Seiten, direkt vom System gelesen.
use std::{fs, net::UdpSocket, process::Command};

pub const REPOSITORY: &str = "github.com/7qbit/Q-LabECG";

fn read(path: &str) -> String {
    fs::read_to_string(path).map_or_else(|_| String::new(), |s| s.trim_end_matches(['\0', '\n']).to_owned())
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let result = Command::new(program).args(args).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

/// Wert einer Zeile wie `MemTotal:  425000 kB` aus `/proc/meminfo`, in MB.
fn memory_mb(meminfo: &str, key: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?;
    Some(line.split_whitespace().next()?.parse::<u64>().ok()? / 1024)
}

/// Eigene Adresse im Netz. Es wird nichts gesendet.
fn address() -> String {
    let local = UdpSocket::bind("0.0.0.0:0").and_then(|s| {
        s.connect("192.0.2.1:9")?;
        s.local_addr()
    });
    local.map_or_else(|_| "nicht verbunden".into(), |a| a.ip().to_string())
}

fn or_unknown(value: Option<String>) -> String {
    value.filter(|v| !v.is_empty()).unwrap_or_else(|| "unbekannt".into())
}

pub fn network() -> Vec<(&'static str, String)> {
    vec![
        ("Gerätename", read("/proc/sys/kernel/hostname")),
        ("IP-Adresse", address()),
        ("Web-Verwaltung", "folgt in Etappe 2".into()),
    ]
}

pub fn hardware() -> Vec<(&'static str, String)> {
    let meminfo = read("/proc/meminfo");
    let memory = memory_mb(&meminfo, "MemAvailable")
        .zip(memory_mb(&meminfo, "MemTotal"))
        .map(|(free, total)| format!("{free} von {total} MB frei"));
    let temperature = read("/sys/class/thermal/thermal_zone0/temp").parse::<f32>().ok();
    let disk = output("df", &["--output=avail,size", "-BM", "/"]).and_then(|t| {
        let mut values = t.lines().last()?.split_whitespace().map(|v| v.trim_end_matches('M').parse::<f32>().ok());
        Some(format!("{:.1} von {:.1} GB frei", values.next()?? / 1024.0, values.next()?? / 1024.0))
    });
    // 0x0 heißt: weder Unterspannung noch gedrosselt
    let supply = output("vcgencmd", &["get_throttled"]).map(|t| match t.rsplit('=').next() {
        Some("0x0") => "in Ordnung".to_owned(),
        Some(flags) => format!("Auffällig ({flags})"),
        None => t,
    });
    vec![
        ("Rechner", or_unknown(Some(read("/proc/device-tree/model")))),
        ("Prozessorkerne", std::thread::available_parallelism().map_or(1, |n| n.get()).to_string()),
        ("Arbeitsspeicher", or_unknown(memory)),
        ("SD-Karte", or_unknown(disk)),
        ("Temperatur", or_unknown(temperature.map(|t| format!("{:.0} °C", t / 1000.0)))),
        ("Stromversorgung", or_unknown(supply)),
    ]
}

pub fn software() -> Vec<(&'static str, String)> {
    let os = read("/etc/os-release")
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_owned()));
    let uptime = read("/proc/uptime").split('.').next().and_then(|s| s.parse::<u64>().ok());
    vec![
        ("Version", env!("CARGO_PKG_VERSION").into()),
        ("Commit", format!("{} vom {}", env!("GIT_COMMIT"), env!("GIT_DATE"))),
        ("Quelltext", REPOSITORY.into()),
        ("System", or_unknown(os)),
        ("Kernel", read("/proc/sys/kernel/osrelease")),
        ("Läuft seit", or_unknown(uptime.map(|s| format!("{} h {:02} min", s / 3600, s % 3600 / 60)))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_memory_lines() {
        let text = "MemTotal:         425984 kB\nMemFree:  1 kB\nMemAvailable:  204800 kB\n";
        assert_eq!(memory_mb(text, "MemTotal"), Some(416));
        assert_eq!(memory_mb(text, "MemAvailable"), Some(200));
        assert_eq!(memory_mb(text, "Swap"), None);
    }
}
