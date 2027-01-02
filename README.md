<p align="center"><img src="docs/logo.png" alt="Q-LabECG" width="128"></p>

<h1 align="center">Q-LabECG</h1>

> ⚠️ **Keine validierte klinische Software, kein Medizinprodukt. Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.**
>
> ❗ **Not a validated clinical product, not a medical device. Not suitable for medical diagnosis. Technical experiment only.**

🏁 Ziel: Verbindung, Datenrate, Paketverluste, Polarität und Skala klären.

## 💻 Pi Zero 2 W

1. Raspberry Pi Imager: **Raspberry Pi OS Lite (64-bit)**, SSH, WLAN und Benutzer vorab setzen.
2. Pakete (apt statt pip, damit nichts auf dem Zero kompiliert):

       sudo apt update
       sudo apt install -y bluez python3-bleak python3-numpy python3-scipy python3-matplotlib

Auf einem anderen Linux-Rechner: `python3 -m venv .venv && .venv/bin/pip install -r requirements.txt`

## Einmalig bonden

Handy-App beenden, obere Elektroden berührt halten:

    bluetoothctl
    scan le
    pair <MAC von "Kardia6L ...">
    trust <MAC>
    scan off

`Bonded: yes` in `info <MAC>` abwarten, dann `quit`.

## Aufnehmen und prüfen

    python3 -m unittest
    python3 record.py --seconds 60
    python3 report.py

Alle drei Kontakte (beide Daumen/Finger, linkes Bein) halten.

## Was wir prüfen

- `rate_hz` nahe 300, `max_luecke_ms` klein, `paketgroessen` (36 erwartet). Einmal mit WLAN-Last wiederholen.
- Polarität: R in Ableitung II so gerichtet wie in deiner Kardia-PDF?
- Skala: R-Amplitude mit der Kardia-PDF vergleichen (nacheinander aufgenommen, daher nur grob).
  Belastbar nur mit 1-mV-Simulator.

Der Empfangszeitstempel zeigt Stockungen, aber keine sicheren Verluste: ein Sequenzzähler ist nicht bekannt.

## 📺 Live-Anzeige (Rust)

Dienst `ecgd` liest die Kardia, `ecg-display` zeigt 6 Ableitungen ohne Desktop. Noch ohne Speicherung. Die Skala ist unkalibriert.

    docker build -t qlabecg-build -f Containerfile .
    docker run --rm -v "$PWD":/src qlabecg-build cargo build --release

Auf den Pi: die beiden Programme aus `target/release/` nach `/usr/local/bin/`, die Units aus `deploy/` nach `/etc/systemd/system/`, dann `sudo systemctl enable --now ecgd ecg-display`.
Für die Taste "AUS": `deploy/50-qlabecg-poweroff.rules` nach `/etc/polkit-1/rules.d/`.
Auflösung: in `/boot/firmware/cmdline.txt` (eine Zeile) `video=HDMI-A-1:1280x800@60 vt.global_cursor_default=0` anhängen, neu starten.
Solange `ecgd` läuft, nicht gleichzeitig `record.py` starten.

## Screenshots

Alle Bilder zeigen ein **künstliches Testsignal**, keine echte Messung.

| Dunkel, 6 Ableitungen | Hell |
|---|---|
| ![Live dunkel](docs/screenshots/live-dunkel.png) | ![Live hell](docs/screenshots/live-hell.png) |

| 1 Kanal | Kein Signal |
|---|---|
| ![1 Kanal](docs/screenshots/live-1kanal.png) | ![Signal verloren](docs/screenshots/signal-verloren.png) |

| Dauer wählen | Setup: Energie | Setup: Zeit |
|---|---|---|
| ![Dauer](docs/screenshots/dauer.png) | ![Energie](docs/screenshots/setup-energie.png) | ![Zeit](docs/screenshots/setup-zeit.png) |

## Releases

Tags nur mit `./tag-release.sh v0.1.0 "Beschreibung"` anlegen: Das Skript hängt den Hinweis an jede Tag-Nachricht an.
GitHub-Release mit `gh release create v0.1.0 --notes-from-tag`.

## Lizenz und Quellen

Schriften Arimo und Orbitron: SIL Open Font License, Texte in `crates/ecg-display/ui/fonts/`.

GPL-3.0, siehe `LICENSE`. Inoffiziell, nicht mit AliveCor verbunden oder von AliveCor unterstützt.

Die Protokollangaben stammen aus öffentlichem Reverse Engineering:

- [ShaneBreazeale/kardia-rs](https://github.com/ShaneBreazeale/kardia-rs)
- [cmorche/cardiolocal](https://github.com/cmorche/cardiolocal)
- [Skjld-labs/kardia-ecg-reader-macos-public](https://github.com/Skjld-labs/kardia-ecg-reader-macos-public)
- [ipanalytics/KardiaMobile-6L-Unlocked-Reverse-Engineering](https://github.com/ipanalytics/KardiaMobile-6L-Unlocked-Reverse-Engineering)
