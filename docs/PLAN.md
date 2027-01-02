# Q-LabECG: Bauplan (ursprünglicher Stand)

> **Überholt seit 2027-01-02:** Web-Verwaltung und KI-Anbindung sind gestrichen, Aufnahmen liegen als Dateien statt in SQLite. Aktueller Stand: `README.md` und `CLAUDE.md`.

> Keine validierte klinische Software, kein Medizinprodukt. Nicht für medizinische Diagnosen geeignet. Rein technisches Experiment.

## Architektur

    Kardia 6L --BLE--> ecgd (Rust, Systemdienst) --> SQLite
                        |  Unix-Socket                 
                        |--> ecg-display (Rust + Slint, ohne Desktop): Live + Bedienung
                        |--> Web-Verwaltung (axum, Login): Aufnahmen, PDF, KI, Einstellungen

- **Zwei Prozesse:** Stürzt die Oberfläche ab, läuft die Aufnahme weiter. systemd startet beide beim Boot und nach Fehlern neu, ohne Anmeldung.
- **Rust auch fürs Web statt Go:** Protokoll, Datenmodell, Messwerte und PDF gibt es dann nur einmal, bei 415 MB nutzbarem RAM und einem Build.
- **BLE:** `bluer` 0.17 (offizielle BlueZ-Bindung).
- **Anzeige:** Slint 1.19, LinuxKMS-Backend, 1280x800. Bildschirmtastatur wird selbst gebaut.
- **Speicher:** SQLite (`rusqlite`), Rohpakete unverändert, versionierte Migrationen.
- **Build:** Cross-Build für aarch64 im Container auf dem Mac, nicht auf dem Zero.

## Funktionen

**Am Gerät (Touch)**
- Live nur auf dem Display: 6 Ableitungen, Kanalwahl, 25/50 mm/s, 5/10/20 mm/mV.
- Aufnahmedauer wählbar: 30 s, 1 (Standard), 5, 10, 30 min. Die Kardia-App bietet höchstens 5 min, ein Grund dafür ist nicht dokumentiert. Über 5 min erst nach einem Test am Gerät freischalten (trennt die Kardia selbst?).
- Dauerüberwachung als eigener Menüpunkt, experimentell: in Blöcken speichern, automatisch neu verbinden, Lücken markieren. Grenzen: Elektrodenkontakt und Knopfzelle (laut Händlerangaben ca. 200 h Betrieb). Speicher ist unkritisch (ca. 4 MB je Stunde).
- Darstellungsfilter wählbar (roh, Standard, erweitert/geglättet), Netzfilter 50/60 Hz. Gespeichert wird immer roh.
- Aufnahmen ansehen, Notizen, PDF erzeugen, WLAN-Einstellungen, sauber herunterfahren.

**Web**
- Aufnahmen verwalten, PDF ansehen und herunterladen, Bewertungen ansehen und ins PDF aufnehmen (im EKG-Blatt oder als eigene Übersicht).
- Export: Download und lokal, dann WebDAV und SFTP, SMB später.

**Bewertung ohne KI (live)**
- Signalqualität und Kontakt, Herzfrequenz, RR-Schwankung, Hinweis auf Unregelmäßigkeit; QRS/QT erst nach Abgleich mit Referenzen.
- Immer als "technischer Messwert" beschriftet, keine Diagnose.

**KI (optional, standardmäßig aus)**
- Anbieterbereich nach dem Vorbild von [Zammad](https://admin-docs.zammad.org/de/latest/ai/provider.html): mehrere benannte Anbieter, je Typ eigene Felder, Verbindungstest mit Abruf der Modellliste, Standardanbieter, Hauptschalter.
- Typen: OpenAI, Anthropic, Mistral, Ollama, Azure (über v1-Endpunkt), benutzerdefiniert OpenAI-kompatibel (LM Studio, vLLM, llama.cpp).
- Prompt liegt als versionierte Datei im Projekt; die Antwort erscheint als Chat zur Aufnahme mit Rückfragen.
- Abos (Claude Pro/Max, ChatGPT) lassen sich nicht als API in eigene Apps einbinden. Ersatz: ein nur lesender **MCP-Server**, über den ein MCP-fähiger Client mit eigenem Abo auf Aufnahmen zugreift. MCP ist eine Werkzeug-Schnittstelle, kein Modell-Anschluss.
- "Live mit KI" heißt: alle n Sekunden oder bei Auffälligkeit ein Ausschnitt, nicht jeder Schlag (Latenz, Kosten).
- Gesendet werden Messwerte und Kurvenbild ohne Name und Geburtsdatum; externe Anbieter erst nach ausdrücklicher Zustimmung.

## Gestaltung
Orientiert an colorpalette.pro (aus dessen CSS): heller Verlauf `#f8f8f8 -> #e3e0dc`, dunkle Bedienelemente `#23222a`, Radius 12 px, weiche Schatten, Schriften Arimo und Orbitron (beide frei, werden mitgeliefert). Eigener Name und eigene Grafik.

## Sicherheit und Stabilität
- Display ohne Passwort. Web mit lokalem Benutzer/Passwort (Argon2id-Hash, Sitzungs-Cookie, Login-Bremse) und HTTPS, weil Gesundheitsdaten im WLAN liegen. Keine IdP- oder SSO-Anbindung.
- API-Keys nur auf dem Gerät (Dateirechte), nie in DB-Exporten oder im Repo.
- BLE-Abbruch: automatisch neu verbinden, Lücke markieren statt zusammenschieben.
- Stromausfall: WAL, kurze Transaktionen. SD voll: Warnung und Aufnahmestopp, nichts automatisch löschen.

## Installation
`install.sh` für Raspberry Pi OS Lite 64-bit: wiederholbar, installiert Dienste, schaltet Unnötiges ab (SSH, WLAN, Bluetooth, mDNS bleiben). Kein eigenes OS-Image, das müsste dauerhaft gepflegt werden.

## Reihenfolge
**Etappe 1: Gerät**
- Vorversuche: Kanalzuordnung/Skala klären, Slint auf dem Zero messen (6 Kurven, Touch, CPU, RAM).
- `ecgd`: BLE, Reconnect, DB; Protokolltests aus Python übernehmen.
- Live-Display, Aufnahmen, PDF, Messwerte ohne KI.
- `install.sh`.

**Etappe 2: Web-Verwaltung** (inkl. Export-Protokolle)

**Etappe 3: KI** (Anbieter, Chat, MCP) und weitere Funktionen

Jede Etappe endet mit einem Release (`./tag-release.sh`).

## Vorversuch Anzeige (`spikes/display`, 1280x800, `SLINT_DRM_MODE=9`)
Touch und Darstellung ohne Desktop funktionieren am Gerät.

| Variante (femtovg) | Bilder/s | CPU (ein Kern) | RAM |
|---|---|---|---|
| Vektorpfade | 17,7 | 82 % | 76 MB |
| Kurven als Bild, ganze Fläche | 24 | 86 % | 105 MB |

Beides ist zu teuer. Nächster Versuch: Software-Renderer mit Teilaktualisierung und "Sweep" wie am Monitor, Kurven in Kacheln.
Beobachtet: zweimal SEGV beim Start im Thread `slint-font-coll`, in 15 weiteren Starts nicht reproduziert. Dienst braucht `Restart=on-failure`.

Build: `docker build -t qlabecg-build -f spikes/display/Containerfile spikes/display`, dann `cargo build --release` im Container.

## Kanalzuordnung (geklärt) und Skala (offen)
- Vergleich mit einem direkt davor erstellten Kardia-PDF: Form und Polarität passen in allen sechs Ableitungen. Kanal 0 = I, Kanal 1 = II.
- Die Skala mit 6553,6 Counts/mV ergibt zu kleine Werte (grob Faktor 1,4 bis 1,9). Der wahre Wert ist offen.
- Die allererste Aufnahme passt nicht ins Bild, vermutlich Haltung oder Kontakt; nicht geklärt.
- Vor einer Änderung der Konstante: weitere Wiederholungen, idealerweise mit 1-mV-Simulator. Bis dahin "unkalibriert" anzeigen und keine mV-Schwellen in Bewertungen verwenden.
