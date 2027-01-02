# Q-LabECG: Übergabe

> Keine validierte klinische Software, kein Medizinprodukt. Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.

## Feste Regeln
- Sprache: Deutsch, direkt und technisch präzise.
- Der Hinweis oben bleibt öffentlich sichtbar: README, jeder Tag/Release (nur `./tag-release.sh`), PDF, später Display- und Web-UI.
- Direkt auf `main` pushen ist erlaubt, solange der Hinweis sichtbar bleibt.
- Öffentliches Repo: keine EKG-Daten, Zugangsdaten, API-Keys, MAC-Adressen, Seriennummern oder vollständigen Gerätenamen.
- Code modern und sauber, Edge Cases mitdenken, Tests mit `python3 -m unittest`.

## Ziel
Eigene Linux-App für KardiaMobile 6L: Live-EKG auf Display und Web (gleiches Backend, Caddy), Datenbank, PDF-Export, Bewertung über eigenen KI-Provider per API.

## Hardware
- Raspberry Pi Zero 2 W (512 MB), Raspberry Pi OS Lite 64-bit, Hostname `qlabecg`, nur 2,4-GHz-WLAN, Zugriff per SSH
- Display 8" IPS, Board-Aufdruck 1920x1200, HDMI; Ausgabe für die UI: 1280x800
- Mini-HDMI-Kabel/-Adapter nötig
- Strom: Display (12 V) -> `R_PI PWR OUT` -> Pi `PWR IN`
- Touch: 3-Pin `R PI_Touch` -> USB-A -> OTG-Adapter -> Pi-Port `USB`

## Architektur (geplant)
BLE-Daemon (Python, bleak) -> SQLite -> FastAPI + WebSocket -> Canvas-UI (Kiosk; Cog/WPE auf dem Zero testen) und Caddy mit Login.
Messwerte (RR, QRS, QT) deterministisch berechnen; die KI bekommt Messwerte und Kurvenbild, nicht nur Rohsamples.

## Stand
- Vorhanden: `record.py`, `report.py`, `kardia/` (Protokoll, SQLite, Statistik), 5 Tests grün.
- Pi eingerichtet (OS Lite 64-bit trixie, Pakete per apt, Repo unter `/home/pi/Q-LabECG`). Bluetooth war per rfkill gesperrt.
- Bonden braucht einen registrierten Agent (`agent NoInputNoOutput`, `default-agent`) in derselben `bluetoothctl`-Sitzung wie `pair`.
- Erste Aufnahme an echter Hardware (60 s): ~299 Hz, max. Lücke ~90 ms, 0 ungültige Pakete. Paketgrößen meist 36 und 72 Bytes, vereinzelt 40/52/68.
- Polarität in II plausibel. Kanalzuordnung bestätigt (0 = I, 1 = II). **Skala offen**, siehe `docs/PLAN.md`.
- Rust-Live-Version läuft (`crates/`, `deploy/`, Autostart): Sweep mit Software-Renderer ~32-42 % eines Kerns, `ecgd` unter 2 %. Tests: `cargo test` im Container.
- Anzeige: Seitenleiste, 6 Kanal / Fokus (Antippen) / 1 Kanal (I), mm-Raster, Ton, Blinken; Trennung nach 3 s schlechtem Signal (`quality.rs`, 6 s Schonfrist), Neustart per "Live". Schwellen an echter Hardware prüfen.
- Design nach colorpalette.pro (`ui/theme.slint`), Dunkel ist Standard, Hell per Taste. Logo: `docs/logo.svg`.
- Kardia bleibt für BlueZ verbunden, wenn ein Prozess hart endet, und sendet dann nicht: `ecgd` trennt beim Beenden und vor jeder Suche.
- Anzeige muss über `SLINT_BACKEND_LINUXFB=1` laufen (KMS-Pfad zeichnet immer alles neu: 100 % CPU, so ~26 %). Auflösung über `video=` in cmdline.txt. Kein Verlauf/"drop-shadow" unter häufig neu gezeichneten Flächen.
- Signalverlust: 12 s Schonfrist, dann 5 s schlecht. Einstellungen in `/var/lib/ecg-display/settings`. "AUS" noch nicht am Gerät ausgelöst.
- `ecgd` prüft je 0,25 s auf Störung (`gate.rs`: Anschlag, flach, Ausschläge, Netzbrummen) und zeichnet sie nicht. Rhythmus ist bewusst kein Kriterium. Schwellen mit echten Daten prüfen (Kennzahlen im Journal von `ecgd`).
- Offene Elektroden (`contact.rs`): Kardia sendet Rauschen in Signalgröße; bei 6L sind dann I und II gleich (III leer). Nie Puls daraus, nach 5 s (bzw. 12+5 s ab Verbindung) trennen. 1-Kanal-Kriterium (Zackigkeit) noch nicht mit echten Daten geprüft.
- "Glätten" (`enhance.rs`): Median-Grundlinie und steigungsabhängige Glättung, 0,56 s Verzögerung, nur Anzeige.
- Mitschnitte zum Abstimmen: `btmon -w` auf dem Pi, mit `cargo run -p ecg-core --example replay` abspielen. Nie ins Repo.
- Skala bis 30 mm/mV: Passt eine Ableitung nicht in ihre Spur, wird nur sie kleiner gezeichnet und angeschrieben (`gain.rs`).
- Setup-Gerüst (`ui/setup.slint`): System, Energie, Zeit, Netzwerk fertig; Profil, Speicher, Verlauf, KI sind Platzhalter. Energie: Display aus (`FBIOBLANK`), Standby (Suche aus), Ausschalten; noch nicht per Finger geprüft.
- Als Nächstes: (2) Aufnahme in `ecgd` mit SQLite und Verlauf mit Blättern. Zeit läuft bei Störung weiter, Lücke markieren, nach 10 s ohne Signal abbrechen (Teil behalten möglich). (3) Profil, Bildschirmtastatur, PDF im Stil der Kardia-PDF ohne Bewertung, optionale PIN für Verlauf und Profil.
- Lizenz AGPL-3.0. Releases: `./tag-release.sh`, dann Tag pushen (Workflow legt das Release an). Codeberg-Spiegel per `.github/workflows/mirror.yml`, nie mit `--force`.
- Ton standardmäßig aus; Anzeige braucht mit Testsignal ~44 % eines Kerns.
- Offen: Speicherung/Aufnahmen in Rust, Puls gegen Referenz prüfen, Reconnect-Verhalten beobachten.

## Nächste Schritte
1. Aufnahme unter WLAN-Last wiederholen.
2. Polarität und Skala mit einer Kardia-PDF vergleichen. 6553,6 Counts/mV ist nur eine Annahme.
3. Daemon mit Live-Ansicht, dann PDF/Messwerte, dann KI-Anbindung und Caddy.

## Offen
- ST-Beurteilung braucht einen 0,05-Hz-Pfad (das PDF filtert 0,5-40 Hz).
- Touch-Erkennung und Display-Modi auf dem Zero prüfen.
- BLE/WLAN-Koexistenz messen.
