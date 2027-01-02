<p align="center"><img src="docs/logo.png" alt="Q-LabECG" width="128"></p>

<h1 align="center">Q-LabECG</h1>

> ⚠️ **Keine validierte klinische Software, kein Medizinprodukt. Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.**
>
> ❗ **Not a validated clinical product, not a medical device. Not suitable for medical diagnosis. Technical experiment only.**

Ein EKG-Gerät zum Anfassen aus **KardiaMobile 6L**, **Raspberry Pi Zero 2 W** und einem 8-Zoll-Touchscreen: Live-Anzeige mit 6 Ableitungen, Aufnahme als PDF, Verlauf und automatische Ablage in einer Netzwerkfreigabe. Ohne Desktop, startet von selbst.

![Live-Anzeige](docs/screenshots/live-dunkel.png)

**Inhalt:** [Hardware](#-hardware) · [Installation](#-installation) · [Bedienung](#-bedienung) · [KI-Bewertung](#-ki-bewertung) · [Screenshots](#-screenshots) · [Entwicklung](#-entwicklung) · [Roadmap](#-roadmap) · [Lizenz](#-lizenz-und-quellen)

## 🔩 Hardware

| Teil | Verwendet | Hinweis |
|---|---|---|
| EKG-Sensor | AliveCor KardiaMobile 6L | Bluetooth LE, läuft mit Knopfzelle |
| Rechner | Raspberry Pi Zero 2 W (512 MB) | nur 2,4-GHz-WLAN |
| Display | Raspberry Pi 8-Zoll-Touchscreen IPS 1920x1200 (CX080PI-C) | HDMI und USB-Touch, Ausgabe hier in 1280x800 |
| Speicherkarte | microSD, 32 GB | |
| Kabel | Mini-HDMI auf HDMI, USB-OTG-Adapter für Touch | |

<img src="docs/hardware/display.png" alt="8-Zoll-Touchdisplay CX080PI-C (Herstellerbild)" width="320">

*Herstellerbild des Displays. Es zeigt einen Pi 5 auf der Rückseite, dieses Projekt nutzt den Zero 2 W.*

Verkabelung: Das Display bekommt 12 V. Sein `R_PI PWR OUT` versorgt den Pi an `PWR IN`. Der 3-Pin-Anschluss `R PI_Touch` geht über USB-A und den OTG-Adapter an den Pi-Port `USB`.

## 📦 Installation

### 1. Betriebssystem

Mit dem Raspberry Pi Imager **Raspberry Pi OS Lite (64-bit)** (Debian trixie) auf die Karte schreiben. Dabei Benutzer `pi`, WLAN, SSH, Sprache und Zeitzone vorab setzen.

### 2. Pakete auf dem Pi

    sudo apt update
    sudo apt install -y bluez libasound2 libinput10 libxkbcommon0 libudev1 libfontconfig1 libdbus-1-3 curl

### 3. Bauen (auf einem Rechner mit Docker, arm64)

Nicht auf dem Zero bauen, dafür reicht der Arbeitsspeicher nicht.

    git clone https://github.com/7qbit/Q-LabECG.git && cd Q-LabECG
    docker build -t qlabecg-build -f Containerfile .
    docker run --rm -v "$PWD":/src qlabecg-build cargo build --release

Auf einem x86-Rechner bei beiden Docker-Befehlen `--platform linux/arm64` ergänzen (deutlich langsamer).

### 4. Auf den Pi kopieren

    scp target/release/ecgd target/release/ecg-display deploy/*.service deploy/50-qlabecg-poweroff.rules deploy/zz-qlabecg-journal.conf pi@qlabecg.local:/tmp/

Dann auf dem Pi:

    cd /tmp
    sudo install -m755 ecgd ecg-display /usr/local/bin/
    sudo install -m644 ecgd.service ecg-display.service /etc/systemd/system/
    sudo install -m644 50-qlabecg-poweroff.rules /etc/polkit-1/rules.d/
    sudo install -D -m644 zz-qlabecg-journal.conf /etc/systemd/journald.conf.d/zz-qlabecg.conf
    sudo systemctl daemon-reload
    sudo systemctl restart systemd-journald && sudo journalctl --flush

Die letzte Datei speichert das Systemprotokoll dauerhaft (höchstens 32 MB), damit sich Fehler nach einem Neustart nachvollziehen lassen.

### 5. Auflösung

Optional: Ohne diese Zeile läuft die Anzeige in der Auflösung des Bildschirms und wird skaliert. Für das 8-Zoll-Display ist 1280x800 schärfer und braucht weniger Rechenzeit.

An die eine Zeile in `/boot/firmware/cmdline.txt` anhängen (vorher sichern):

    video=HDMI-A-1:1280x800@60 vt.global_cursor_default=0

### 6. Kardia einmalig koppeln

Handy-App beenden, obere Elektroden berührt halten:

    sudo rfkill unblock bluetooth
    bluetoothctl
    agent NoInputNoOutput
    default-agent
    scan le
    pair <MAC von "Kardia6L ...">
    trust <MAC>
    scan off

`Bonded: yes` in `info <MAC>` abwarten, dann `quit`. Alle Befehle in **derselben** Sitzung, sonst schlägt das Koppeln fehl.

### 7. Starten

    sudo systemctl enable --now ecgd ecg-display
    sudo reboot

## 👆 Bedienung

**Messen:** Beide Daumen auf die oberen Elektroden, die Unterseite auf die nackte Haut am linken Bein. Nur mit den Daumen gibt es eine Ableitung (Taste **1 KANAL**).

| Taste | Wirkung |
|---|---|
| **LIVE / STOP** | Messung starten und beenden. Nach dem Start wartet das Gerät auf **LIVE**, erst dann sucht es die Kardia. Grüner Punkt: läuft, roter: angehalten |
| **PAUSE** | Kurve anhalten |
| **DAUER** | Nur Live oder Aufnahme von 15 s bis 10 min |
| **1 KANAL** | Nur Ableitung I |
| **SKALA** | 5 bis 30 mm/mV. Passt eine Ableitung nicht in ihre Spur, wird nur sie kleiner gezeichnet und beschriftet |
| **TEMPO** | 25, 30 oder 35 mm/s |
| **GLÄTTEN** | Ruhige Darstellung mit gerader Grundlinie (nur zur Ansicht, 0,56 s Verzögerung) |
| **TON** | Ton je Herzschlag, Standard aus |
| **HELL / DUNKEL** | Farbschema |
| **SETUP** | Verlauf, Profil, Speicher, Netzwerk, Energie, Zeit, System |
| **AUS** | Herunterfahren. Zum Einschalten Strom kurz trennen |

Antippen einer Kurve zeigt sie groß. Eine **blaue Linie** heißt: gestört oder kein Kontakt, dort wird nichts berechnet. Bleibt das Signal weg, trennt das Gerät die Verbindung, das schont die Knopfzelle der Kardia.

### Maus, Tastatur, andere Bildschirme

Eine angeschlossene Maus funktioniert wie der Finger, eine Tastatur schreibt in die Eingabefelder (deutsches Layout) und kennt diese Befehle:

| Taste | Wirkung |
|---|---|
| Leertaste | LIVE / STOP |
| P, D, S | Pause, Dauer, Setup |
| ← → | im Verlauf und in gespeicherten Aufnahmen blättern |
| Esc | Fenster schließen, zurück |
| Enter | Eingabe übernehmen |

Die Oberfläche ist für 1280x800 gezeichnet. Bei anderer Auflösung wird sie proportional skaliert, der Rest bleibt als Rand. Geprüft am Pi mit 1024x600 und 1920x1080: Unter 1280x800 verschwinden die feinen Rasterlinien, darüber braucht die Anzeige mehr Rechenzeit. Hat der Pi nur einen USB-Anschluss (Zero 2 W), braucht es für Maus und Tastatur neben dem Touch einen USB-Hub. Maus und Tastatur sind noch nicht mit echten Geräten geprüft.

### Aufnahme und PDF

1. Mit **DAUER** eine Zeit wählen, dann messen.
2. Die Aufnahme beginnt, sobald der Puls erkannt ist (spätestens nach 15 s sauberem Signal). Störungen bleiben als Lücke sichtbar, die Zeit läuft weiter.
3. Nach 10 s ohne brauchbares Signal bricht sie ab. Ab 5 s lässt sich der Teil trotzdem speichern.
4. **PDF SPEICHERN** oder **VERWERFEN**. Das PDF ist A4 quer mit 25 mm/s und 10 mm/mV (Skala unkalibriert), 10 s je Seite, mit Name und Geburtsdatum aus dem Profil und **ohne Bewertung**.

### Verlauf und Versand

**SETUP → VERLAUF** listet die Aufnahmen seitenweise. Antippen zeigt die Kurven, dort gibt es **SENDEN** und **LÖSCHEN**. Gespeichert wird lokal unter `/var/lib/ecg-display/recordings`, bis zur eingestellten Höchstzahl (20 bis 200). Ist der Speicher voll, sagt das Gerät vor dem Speichern, dass die älteste Aufnahme gelöscht wird.

Bis zu drei Netzwerkziele unter **SETUP → SPEICHER**. Jedes gespeicherte PDF wird von selbst in **Ziel 1** abgelegt, sobald es eingerichtet ist (**PDF SELBST ABLEGEN**: Ziel wählen oder aus). Ist das Ziel nicht erreichbar, bleibt die Aufnahme vorgemerkt und wird alle 5 Minuten erneut versucht, auch nach einem Neustart:

| Art | Für | Eintragen |
|---|---|---|
| SMB 2/3 | Windows, NAS, Mac mit aktivierter Dateifreigabe | Server, Freigabe, Ordner, Benutzer, Passwort |
| WebDAV / FTPS | NAS oder Cloud mit `https://` oder `ftps://` | Adresse des Ordners, Benutzer, Passwort |

SMB ist in die Anwendung eingebaut, es muss nichts eingehängt oder nachinstalliert werden. Das alte Apple-Protokoll AFP wird nicht unterstützt, ein Mac gibt Ordner heute per SMB frei. **TESTDATEI SENDEN** prüft ein Ziel.

### Datenschutz

Aufnahmen, Profil und Zugangsdaten liegen **unverschlüsselt** auf der SD-Karte, lesbar nur für den Dienstbenutzer und Administratoren. Die Passwörter der Netzwerkziele stehen im Klartext, weil das Gerät sie zum Anmelden braucht: dafür am besten ein eigenes Konto nur für diesen Ordner anlegen. Die freiwillige PIN sperrt Verlauf, Profil und Speicher am Bildschirm, mehr nicht.

## 🤖 KI-Bewertung

Das Gerät bewertet nichts und ist an keine KI angebunden. KI-Chats lesen PDF-Anhänge selbst und entwickeln sich schneller, als sich eine eigene Anbindung pflegen ließe. Der Weg ist deshalb: **PDF in die Freigabe legen lassen, in einem KI-Chat der eigenen Wahl anhängen, Frage und Zusammenhang dazuschreiben.** Eine Web-Verwaltung braucht es dafür nicht.

Beispiel für eine Anfrage:

> Im Anhang ist ein EKG aus einem Bastelprojekt (KardiaMobile 6L, kein Medizinprodukt, Skala unkalibriert, 25 mm/s). Zusammenhang: *in Ruhe, sitzend, keine Beschwerden*. Beschreibe, was auf den Kurven erkennbar ist: Rhythmus, Regelmäßigkeit, Puls, Störungen. Sage dazu, wie sicher du bist und was sich aus diesem PDF nicht beurteilen lässt. Gib keine Diagnose.

Vorher bedenken:

- Name und Geburtsdatum aus dem Profil stehen im PDF und gehen mit an den Anbieter. Wer das nicht will, lässt das Profil leer.
- Eine KI kann EKG-Kurven falsch lesen und ersetzt keine ärztliche Beurteilung.
- Bei Brustschmerz, Atemnot oder Ohnmacht nicht messen und fragen, sondern den Notruf 112 wählen.

## 🖼 Screenshots

Alle Bilder zeigen ein **künstliches Testsignal**, keine echte Messung.

| Dunkel, 6 Ableitungen | Hell |
|---|---|
| ![Live dunkel](docs/screenshots/live-dunkel.png) | ![Live hell](docs/screenshots/live-hell.png) |

| 1 Kanal | Kein Signal |
|---|---|
| ![1 Kanal](docs/screenshots/live-1kanal.png) | ![Signal verloren](docs/screenshots/signal-verloren.png) |

| Aufnahme läuft | Aufnahme fertig |
|---|---|
| ![Aufnahme](docs/screenshots/aufnahme-laeuft.png) | ![Speichern](docs/screenshots/aufnahme-fertig.png) |

| Verlauf | Gespeicherte Aufnahme |
|---|---|
| ![Verlauf](docs/screenshots/verlauf.png) | ![Ansicht](docs/screenshots/ansicht.png) |

| Profil | Speicher |
|---|---|
| ![Profil](docs/screenshots/setup-profil.png) | ![Speicher](docs/screenshots/setup-speicher.png) |

| KI-Hinweise | Ziel nicht erreichbar |
|---|---|
| ![KI](docs/screenshots/setup-ki.png) | ![Wartet](docs/screenshots/verlauf-wartet.png) |

| Netzwerkziel | Bildschirmtastatur |
|---|---|
| ![Ziel](docs/screenshots/setup-ziel.png) | ![Tastatur](docs/screenshots/tastatur.png) |

So sieht eine Seite des PDF aus (Testsignal, Beispielprofil):

![PDF](docs/screenshots/pdf.png)

| Dauer wählen | Setup: Energie | Setup: Zeit |
|---|---|---|
| ![Dauer](docs/screenshots/dauer.png) | ![Energie](docs/screenshots/setup-energie.png) | ![Zeit](docs/screenshots/setup-zeit.png) |

| System | | |
|---|---|---|
| ![System](docs/screenshots/setup-system.png) | | |

## 🛠 Entwicklung

Rust-Workspace: `ecg-core` (Protokoll, Filter, Auswertung), `ecgd` (Bluetooth-Dienst), `ecg-display` (Oberfläche mit Slint). Die beiden Prozesse reden über den lokalen Socket `/run/ecgd/live.sock`.

    docker run --rm -v "$PWD":/src qlabecg-build cargo test --release

**Werkzeuge in Python** zum Prüfen der Rohdaten (`record.py`, `report.py`): `sudo apt install -y python3-bleak python3-numpy python3-scipy python3-matplotlib` bzw. `pip install -r requirements.txt`, Tests mit `python3 -m unittest`. Nicht gleichzeitig mit `ecgd` starten.

**Bekannte Grenzen:** Die Skala ist unkalibriert. Die Erkennung von Störungen und Herzschlägen ist an wenigen Aufnahmen abgestimmt. Für eine ST-Beurteilung taugt die Darstellung nicht.

## 🗺 Roadmap

| Stufe | Inhalt | Stand |
|---|---|---|
| 1 Gerät | Live-Anzeige, Setup, Energie | läuft |
| 1 Gerät | Aufnahme, Verlauf, Profil, PIN, PDF, Versand auf Netzlaufwerke | an echter Hardware noch zu prüfen |
| 1 Gerät | PDF selbst in der Freigabe ablegen | neu in 0.3.0 |
| 2 Web | Web-Verwaltung | gestrichen, die Freigabe reicht |
| 3 KI | Eigene KI-Anbindung | gestrichen, siehe [KI-Bewertung](#-ki-bewertung) |
| später | Installationsskript, das nicht benötigte Dienste entfernt | offen |

## 🏷 Releases

Tags nur mit `./tag-release.sh v0.3.0 "Beschreibung"` anlegen: Das Skript hängt den Hinweis an jede Tag-Nachricht an. Nach `git push origin v0.3.0` erstellt GitHub Actions das Release, und der Stand wird nach Codeberg gespiegelt.

## 📄 Lizenz und Quellen

**AGPL-3.0**, siehe `LICENSE`. Inoffiziell, nicht mit AliveCor verbunden oder von AliveCor unterstützt.

Schriften Arimo und Orbitron: SIL Open Font License, Texte in `crates/ecg-display/ui/fonts/`.

Die Protokollangaben stammen aus öffentlichem Reverse Engineering:

- [ShaneBreazeale/kardia-rs](https://github.com/ShaneBreazeale/kardia-rs)
- [cmorche/cardiolocal](https://github.com/cmorche/cardiolocal)
- [Skjld-labs/kardia-ecg-reader-macos-public](https://github.com/Skjld-labs/kardia-ecg-reader-macos-public)
- [ipanalytics/KardiaMobile-6L-Unlocked-Reverse-Engineering](https://github.com/ipanalytics/KardiaMobile-6L-Unlocked-Reverse-Engineering)
