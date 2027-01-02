//! Gespeicherte PDFs von selbst in die Freigabe legen, auch nachträglich,
//! wenn das Ziel gerade nicht erreichbar war.
use std::{
    sync::mpsc::{self, TryRecvError},
    time::{Duration, Instant},
};

use crate::{personal::Target, share, Main, State};

/// Nach einem Fehlschlag.
const RETRY: Duration = Duration::from_secs(5 * 60);
/// So oft wird nachgesehen, ob etwas wartet.
const LOOK: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Upload {
    running: Option<(String, mpsc::Receiver<Result<(), String>>)>,
    next: Option<Instant>,
    pub error: Option<String>,
}

impl Upload {
    /// Ohne Wartezeit erneut versuchen, z. B. nach dem Speichern oder geänderten Angaben.
    pub fn now(&mut self) {
        self.next = None;
    }
}

impl State {
    pub fn auto_target(&self) -> Option<&Target> {
        let index = (self.settings.auto_send as usize).checked_sub(1)?;
        self.personal.targets.get(index).filter(|t| t.configured())
    }

    pub fn poll_upload(&mut self, ui: &Main) {
        if let Some((id, receiver)) = &self.upload.running {
            let result = match receiver.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("Übertragung abgebrochen".to_owned()),
                Ok(result) => result,
            };
            match result {
                Ok(()) => {
                    self.library.unqueue(id);
                    self.upload.error = None;
                    // gleich weiter mit der nächsten
                    self.upload.next = None;
                    if ui.get_status() == "Gespeichert" {
                        ui.set_status("Abgelegt".into());
                    }
                }
                Err(error) => {
                    if self.upload.error.as_ref() != Some(&error) {
                        eprintln!("Ablage: {error}");
                    }
                    self.upload.error = Some(error);
                    self.upload.next = Some(Instant::now() + RETRY);
                }
            }
            self.upload.running = None;
            if ui.get_setup() && ui.get_page() == 0 && !self.locked() {
                self.show_list(ui);
            }
            return;
        }
        if self.upload.next.is_some_and(|at| at > Instant::now()) {
            return;
        }
        self.upload.next = Some(Instant::now() + LOOK);
        let Some(target) = self.auto_target().cloned() else { return };
        // älteste zuerst
        let Some(id) = self.library.ids().into_iter().rev().find(|id| self.library.queued(id)) else { return };
        let receiver = share::send(target, format!("ecg-{id}.pdf"), self.library.pdf_path(&id));
        self.upload.running = Some((id, receiver));
    }
}
