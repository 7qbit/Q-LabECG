# Q-LabECG: Übergabe

> Keine validierte klinische Software, kein Medizinprodukt. Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.

## Feste Regeln
- Sprache: Deutsch, direkt und technisch präzise.
- Der Hinweis oben bleibt öffentlich sichtbar: README, jeder Tag/Release (nur `./tag-release.sh`), PDF, später Display- und Web-UI.
- Direkt auf `main` pushen ist erlaubt, solange der Hinweis sichtbar bleibt.
- Öffentliches Repo: keine EKG-Daten, Zugangsdaten, API-Keys, MAC-Adressen, Seriennummern oder vollständigen Gerätenamen.
- Code modern und sauber, Edge Cases mitdenken, Tests mit `python3 -m unittest`.

## Ziel
Eigene Linux-App für KardiaMobile 6L: Live-EKG am Display, Aufnahme als PDF, Ablage in einer Netzwerkfreigabe.

Entschieden (2027-01-02): **keine Web-Verwaltung und keine KI-Anbindung.** Wer eine Einschätzung will, hängt das PDF in einem KI-Chat seiner Wahl an. Eine eigene Anbindung kostet Pflege und veraltet schneller, als das Projekt wächst.

## Hardware
- Raspberry Pi Zero 2 W (512 MB), Raspberry Pi OS Lite 64-bit, Hostname `qlabecg`, nur 2,4-GHz-WLAN, Zugriff per SSH
- Display 8" IPS, Board-Aufdruck 1920x1200, HDMI; Ausgabe für die UI: 1280x800
- Mini-HDMI-Kabel/-Adapter nötig
- Strom: Display (12 V) -> `R_PI PWR OUT` -> Pi `PWR IN`
- Touch: 3-Pin `R PI_Touch` -> USB-A -> OTG-Adapter -> Pi-Port `USB`

## Architektur
`ecgd` (Rust, BLE) -> Unix-Socket -> `ecg-display` (Slint): Live, Aufnahme, PDF, Ablage.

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
- Setup: Verlauf, Profil, Speicher, Netzwerk, Energie, Zeit, System fertig, KI-Seite ist nur ein Hinweistext. Energie (Display aus, Standby, Ausschalten) vom Nutzer bestätigt.
- Aufnahme (`recording.rs`) läuft im Anzeigeprozess auf den Rohsamples; `ecgd` bekommt dafür `patient on` (30 s Anlauf, 10 s Geduld). Dateien statt SQLite: `<JJJJMMTT-HHMMSS>.ecg/.pdf` unter `/var/lib/ecg-display/recordings` (ein Nutzer, Höchstzahl 200, kein Abfragebedarf).
- PDF (`pdf.rs`, `report.rs`) ohne Fremdbibliothek, 0,5-40 Hz vorwärts und rückwärts, Hinweis auf jeder Seite, keine Bewertung.
- Profil, PIN (gesalzener Hash, nur Bildschirmsperre) und bis zu 3 Netzwerkziele in `/var/lib/ecg-display/personal` (0600, Passwörter Klartext). SMB 2/3 per Crate `smb2`, WebDAV/FTPS per System-`curl` (Zugangsdaten über stdin). Gegen Samba testen: `SMB_TEST=host:445 cargo test -p ecg-display -- --ignored`.
- Ablage (`upload.rs`): vorgemerkt per `<id>.send`, Wiederholung alle 5 min, Standard Ziel 1.
- Nach dem Start wartet `ecgd` auf "Live".
- "Display aus" zeichnet nur schwarz: `FBIOBLANK` steht im Verdacht, den Touch-Controller aufzuhängen (2027-01-02, nur Strom aus half, Ursache nicht belegt). Nicht wieder einbauen ohne Test.
- Protokoll dauerhaft und begrenzt (`deploy/zz-qlabecg-journal.conf`); keine Meldungen in Schleifen.
- Tastatur (`input.rs`) und Maus nur mit virtuellen Geräten (uinput) geprüft. Skalierung (`scale.rs`) mit 1024x600 und 1920x1080 am Pi geprüft; braucht `ScaleFactorChanged` **und** `Resized`, sonst Absturz.
- Noch nicht an echter Hardware/Gegenstelle geprüft: Aufnahme mit der Kardia, Bedienung per Finger, echtes NAS/Mac, WebDAV/FTPS.
- Lizenz AGPL-3.0. Releases: `./tag-release.sh`, dann Tag pushen (Workflow legt das Release an). Codeberg-Spiegel per `.github/workflows/mirror.yml`, nie mit `--force`.
- Ton standardmäßig aus; Anzeige braucht mit Testsignal ~44 % eines Kerns.
- Offen: Puls gegen Referenz prüfen, Reconnect-Verhalten beobachten.

## Nächste Schritte
1. Aufnahme unter WLAN-Last wiederholen.
2. Polarität und Skala mit einer Kardia-PDF vergleichen. 6553,6 Counts/mV ist nur eine Annahme.
3. Vergleichsmessungen gleichzeitig mit der Kardia-App.

## Offen
- ST-Beurteilung braucht einen 0,05-Hz-Pfad (das PDF filtert 0,5-40 Hz).
- Touch-Erkennung und Display-Modi auf dem Zero prüfen.
- BLE/WLAN-Koexistenz messen.
