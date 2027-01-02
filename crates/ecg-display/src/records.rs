//! Aufnahme, Speichern, Verlauf und Ansicht gespeicherter Aufnahmen.
use ecg_core::{
    filter,
    live::{Command, Message},
    protocol,
    recording::{Progress, Recorder, Recording},
    report,
};
use slint::{ModelRc, SharedString, VecModel};

use crate::{clock, share, store, Daemon, Main, State, View};

const FS: f32 = protocol::SAMPLE_RATE_HZ as f32;
/// Einträge je Seite im Verlauf.
const PAGE: usize = 6;
pub const KEEP: [u32; 4] = [20, 50, 100, 200];

pub struct Viewing {
    pub id: String,
    samples: Vec<Option<(f32, f32)>>,
    offset: usize,
}

pub fn strings(values: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(values.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

pub fn count_text(n: usize) -> String {
    if n == 1 { "1 Aufnahme".into() } else { format!("{n} Aufnahmen") }
}

fn minutes(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl State {
    /// Aufnahme vorbereiten, sobald gemessen wird und eine Dauer gewählt ist.
    pub fn arm(&mut self) {
        if self.live && self.settings.duration > 0 && self.recorder.is_none() && self.finished.is_none() {
            self.recorder = Some(Recorder::new(self.settings.duration, self.settings.single_lead));
        }
    }

    pub fn record(&mut self, ui: &Main, message: &Message) {
        match message {
            Message::Idle { .. } => self.conclude(ui),
            Message::Searching => {}
            _ => {
                let Some(recorder) = &mut self.recorder else { return };
                match message {
                    Message::Samples(pairs) => recorder.samples(pairs),
                    Message::Noise(count) => recorder.noise(*count as usize),
                    Message::Rhythm(Some(r)) => recorder.rhythm(r.bpm, r.rmssd_ms),
                    _ => {}
                }
            }
        }
    }

    /// Fortschritt anzeigen und nach Ablauf beenden.
    pub fn poll_recording(&mut self, ui: &Main, daemon: &Daemon) {
        let Some(recorder) = &self.recorder else {
            ui.set_recording(false);
            return;
        };
        let status = match recorder.progress() {
            Progress::Waiting => "Warte auf Puls".to_owned(),
            Progress::Running { seconds } => format!("● {} / {}", minutes(seconds), minutes(self.settings.duration)),
            Progress::Done | Progress::Aborted => {
                self.conclude(ui);
                daemon.send(Command::Stop);
                return;
            }
        };
        if ui.get_status() != status.as_str() {
            ui.set_status(status.into());
        }
        ui.set_recording(true);
    }

    /// Aufnahme abschließen und fragen, ob sie gespeichert werden soll.
    fn conclude(&mut self, ui: &Main) {
        let Some(recorder) = self.recorder.take() else { return };
        ui.set_recording(false);
        let waiting = recorder.progress() == Progress::Waiting;
        let complete = recorder.progress() == Progress::Done;
        let Some(data) = recorder.finish() else {
            if !waiting {
                ui.set_result_text("Zu kurz zum Speichern (unter 5 Sekunden).".into());
                ui.set_result_savable(false);
                ui.set_show_result(true);
            }
            return;
        };
        let started = jiff::Timestamp::now() - std::time::Duration::from_secs(u64::from(data.seconds()));
        let id = clock::id(started, self.settings.zone);
        let pulse = data.bpm.map_or("unbekannt".into(), |b| format!("{b:.0}/min"));
        let mut text = format!(
            "{}: {} Sekunden, Puls {pulse}.",
            if complete { "Aufnahme fertig" } else { "Vorzeitig beendet" },
            data.seconds()
        );
        let full = self.library.ids().len() >= self.settings.keep as usize;
        if full {
            text += " Der Speicher ist voll: Beim Speichern wird die älteste Aufnahme gelöscht.";
        }
        ui.set_result_text(text.into());
        ui.set_result_savable(true);
        ui.set_show_hint(false);
        ui.set_show_result(true);
        self.finished = Some((id, data));
    }

    pub fn save_result(&mut self, ui: &Main) {
        let Some((id, data)) = self.finished.take() else { return };
        let recorded = store::date_of(&id);
        let header = report::Header {
            name: &self.personal.name,
            birthday: &self.personal.birthday,
            recorded: &recorded,
            version: env!("GIT_COMMIT"),
        };
        let pdf = report::pdf(&data, &header);
        // Platz schaffen, wie in der Nachfrage angekündigt
        for old in self.library.ids().iter().skip((self.settings.keep as usize).saturating_sub(1)) {
            if let Err(error) = self.library.delete(old) {
                eprintln!("Löschen: {error}");
            }
        }
        if let Err(error) = self.library.save(&id, &data, &pdf) {
            eprintln!("Speichern: {error}");
            ui.set_result_text(format!("Speichern fehlgeschlagen: {error}").into());
            self.finished = Some((id, data));
            return;
        }
        if self.auto_target().is_some() {
            if let Err(error) = self.library.queue(&id) {
                eprintln!("Vormerken: {error}");
            }
            self.upload.now();
        }
        ui.set_show_result(false);
        ui.set_status("Gespeichert".into());
    }

    pub fn discard_result(&mut self, ui: &Main) {
        self.finished = None;
        ui.set_show_result(false);
    }

    pub fn show_list(&mut self, ui: &Main) {
        let ids = self.library.ids();
        self.first = self.first.min(ids.len().saturating_sub(1) / PAGE * PAGE);
        let entries = ids.iter().skip(self.first).take(PAGE).filter_map(|id| self.library.entry(id)).map(|e| {
            let pulse = e.bpm.map_or("–".into(), |b| format!("{b:.0}"));
            let leads = if e.single { "1 Kanal" } else { "6 Kanal" };
            let waiting = if self.library.queued(&e.id) { "     noch nicht abgelegt" } else { "" };
            format!("{}     {}     {leads}     Puls {pulse}{waiting}", store::date_of(&e.id), minutes(e.seconds))
        });
        ui.set_entries(strings(entries));
        let mut info = match ids.len() {
            0 => "Noch nichts gespeichert. Unter DAUER eine Zeit wählen und messen.".to_owned(),
            n => format!("{}, Seite {} von {}. Antippen zum Ansehen.", count_text(n), self.first / PAGE + 1, n.div_ceil(PAGE)),
        };
        if let Some(error) = self.upload.error.as_ref().filter(|_| ids.iter().any(|id| self.library.queued(id))) {
            info += &format!(" Ablage fehlgeschlagen, neuer Versuch in 5 min: {error}");
        }
        ui.set_list_info(info.into());
    }

    pub fn turn_list(&mut self, ui: &Main, forward: bool) {
        if forward {
            if self.first + PAGE < self.library.ids().len() {
                self.first += PAGE;
            }
        } else {
            self.first = self.first.saturating_sub(PAGE);
        }
        self.show_list(ui);
    }

    pub fn open_entry(&mut self, ui: &Main, daemon: &Daemon, index: usize) {
        let Some(id) = self.library.ids().get(self.first + index).cloned() else { return };
        let Some(Recording { single, samples, .. }) = self.library.load(&id) else { return };
        daemon.send(Command::Stop);
        self.end_live();
        self.viewing = Some(Viewing { id, samples: filter::offline(&samples), offset: 0 });
        ui.set_setup(false);
        ui.set_viewing(true);
        self.show(ui, if single { View::Single } else { View::Six });
        self.draw_view(ui);
    }

    /// Eine Bildschirmbreite der gespeicherten Aufnahme zeichnen.
    pub fn draw_view(&mut self, ui: &Main) {
        let Some(viewing) = &self.viewing else { return };
        let view = self.view;
        let page = self.traces.page_samples();
        let end = (viewing.offset + page).min(viewing.samples.len());
        let window = viewing.samples[viewing.offset.min(end)..end].to_vec();
        let seconds = |n: usize| (n as f32 / FS) as u32;
        ui.set_view_title(
            format!("{}   {} – {}", store::date_of(&viewing.id), minutes(seconds(viewing.offset)), minutes(seconds(end))).into(),
        );
        self.show(ui, view);
        self.traces.draw_page(&window, self.settings.gain);
        self.traces.publish(&self.lanes);
        self.label_lanes();
    }

    pub fn turn_view(&mut self, ui: &Main, forward: bool) {
        let page = self.traces.page_samples();
        let Some(viewing) = &mut self.viewing else { return };
        if !forward {
            viewing.offset = viewing.offset.saturating_sub(page);
        } else if viewing.offset + page < viewing.samples.len() {
            viewing.offset += page;
        }
        self.draw_view(ui);
    }

    /// Ansicht verlassen, zurück in den Verlauf (oder zur Live-Anzeige).
    pub fn close_view(&mut self, ui: &Main, to_list: bool) {
        if self.viewing.take().is_none() {
            return;
        }
        ui.set_viewing(false);
        ui.set_show_send(false);
        ui.set_ask_delete(false);
        let view = if self.settings.single_lead { View::Single } else { View::Six };
        self.show(ui, view);
        self.traces.blank();
        if to_list {
            ui.set_page(0);
            ui.set_setup(true);
            self.show_list(ui);
        }
    }

    pub fn delete_viewed(&mut self, ui: &Main) {
        if let Some(viewing) = &self.viewing {
            if let Err(error) = self.library.delete(&viewing.id) {
                eprintln!("Löschen: {error}");
            }
        }
        self.close_view(ui, true);
    }

    pub fn open_send(&mut self, ui: &Main) {
        ui.set_send_targets(strings(self.personal.targets.iter().map(|t| t.summary())));
        ui.set_send_status(
            if self.personal.targets.iter().any(|t| t.configured()) {
                "Ziel antippen. Die PDF wird kopiert, die Aufnahme bleibt auf dem Gerät."
            } else {
                "Noch kein Ziel eingerichtet (SETUP, SPEICHER)."
            }
            .into(),
        );
        ui.set_show_send(true);
    }

    pub fn send_viewed(&mut self, ui: &Main, target: usize) {
        let Some(viewing) = &self.viewing else { return };
        let Some(target) = self.personal.targets.get(target).filter(|t| t.configured()) else { return };
        if self.sending.is_some() {
            return;
        }
        ui.set_send_status("Sende …".into());
        let path = self.library.pdf_path(&viewing.id);
        self.sending = Some(share::send(target.clone(), format!("ecg-{}.pdf", viewing.id), path));
    }

    /// Ergebnis eines laufenden Versands anzeigen.
    pub fn poll_sending(&mut self, ui: &Main) {
        let Some(receiver) = &self.sending else { return };
        let Ok(result) = receiver.try_recv() else { return };
        self.sending = None;
        let text: SharedString = match result {
            Ok(()) => "Gesendet.".into(),
            Err(error) => {
                eprintln!("Versand: {error}");
                format!("Fehlgeschlagen: {error}").into()
            }
        };
        ui.set_send_status(text.clone());
        ui.set_target_status(text);
    }
}
