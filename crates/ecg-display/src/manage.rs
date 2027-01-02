//! Profil, PIN, Netzwerkziele und die Bildschirmtastatur dazu.
use std::time::{Duration, Instant};

use crate::{
    personal::{Kind, Target, PIN_LENGTH},
    records::{count_text, strings, KEEP},
    settings, share, store, Main, Row, State,
};

const MAX_LENGTH: usize = 80;
const PIN_TRIES: u32 = 5;
const PIN_PAUSE: Duration = Duration::from_secs(30);

/// Was die Tastatur gerade bearbeitet.
pub enum Edit {
    Name,
    Birthday,
    /// Feld des geöffneten Ziels.
    Field(usize),
    Unlock,
    PinNew,
    PinRepeat(String),
}

impl Edit {
    pub fn is_pin(&self) -> bool {
        matches!(self, Self::Unlock | Self::PinNew | Self::PinRepeat(_))
    }

    fn secret(&self, kind: Kind) -> bool {
        self.is_pin() || matches!(self, Self::Field(n) if fields(kind).get(*n) == Some(&Field::Password))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Address,
    Share,
    Folder,
    User,
    Password,
}

fn fields(kind: Kind) -> &'static [Field] {
    match kind {
        Kind::Smb => &[Field::Address, Field::Share, Field::Folder, Field::User, Field::Password],
        Kind::Web => &[Field::Address, Field::User, Field::Password],
    }
}

fn label(field: Field, kind: Kind) -> &'static str {
    match (field, kind) {
        (Field::Address, Kind::Smb) => "SERVER (Name oder IP)",
        (Field::Address, Kind::Web) => "ADRESSE (https://… oder ftps://…)",
        (Field::Share, _) => "FREIGABE",
        (Field::Folder, _) => "ORDNER (freiwillig)",
        (Field::User, _) => "BENUTZER",
        (Field::Password, _) => "PASSWORT",
    }
}

fn value(target: &mut Target, field: Field) -> &mut String {
    match field {
        Field::Address => &mut target.address,
        Field::Share => &mut target.share,
        Field::Folder => &mut target.folder,
        Field::User => &mut target.user,
        Field::Password => &mut target.password,
    }
}

impl State {
    pub fn locked(&self) -> bool {
        self.personal.has_pin() && !self.unlocked
    }

    fn store_personal(&self) {
        if let Err(error) = self.personal.save() {
            eprintln!("Profil: {error}");
        }
    }

    /// Alle Angaben der Seiten Verlauf, Profil und Speicher neu übernehmen.
    pub fn show_pages(&mut self, ui: &Main) {
        let locked = self.locked();
        ui.set_locked(locked);
        ui.set_has_pin(self.personal.has_pin());
        // Gesperrtes gar nicht erst an die Oberfläche geben
        let personal = if locked { Default::default() } else { self.personal.clone() };
        ui.set_profile_name(personal.name.as_str().into());
        ui.set_birthday(personal.birthday.as_str().into());
        ui.set_local_path(self.library.dir.to_string_lossy().as_ref().into());
        ui.set_keep(format!("{}", self.settings.keep).into());
        ui.set_used(format!("{} gespeichert.", count_text(self.library.ids().len())).into());
        ui.set_targets(strings(personal.targets.iter().map(Target::summary)));
        ui.set_auto_send(
            match self.settings.auto_send {
                0 => "aus".to_owned(),
                n if self.auto_target().is_some() => format!("in Ziel {n}"),
                n => format!("in Ziel {n}, noch nicht eingerichtet"),
            }
            .into(),
        );
        if locked {
            ui.set_entries(strings([]));
            ui.set_list_info("".into());
        } else {
            self.show_list(ui);
        }
        self.show_target(ui);
    }

    fn show_target(&mut self, ui: &Main) {
        let Some(index) = self.target.filter(|_| !self.locked()) else {
            ui.set_target(-1);
            return;
        };
        let mut target = self.personal.targets[index].clone();
        let kind = target.kind;
        let rows: Vec<Row> = fields(kind)
            .iter()
            .map(|&f| {
                let text = value(&mut target, f);
                let shown = match f {
                    _ if text.is_empty() => "antippen".to_owned(),
                    Field::Password => "••••••".to_owned(),
                    _ => text.clone(),
                };
                Row { label: label(f, kind).into(), value: shown.into() }
            })
            .collect();
        ui.set_fields(slint::ModelRc::new(slint::VecModel::from(rows)));
        ui.set_target_web(kind == Kind::Web);
        ui.set_target(index as i32);
    }

    pub fn open_target(&mut self, ui: &Main, index: Option<usize>) {
        self.target = index.filter(|&i| i < self.personal.targets.len());
        ui.set_target_status("".into());
        self.show_pages(ui);
    }

    pub fn toggle_kind(&mut self, ui: &Main) {
        let Some(index) = self.target else { return };
        let target = &mut self.personal.targets[index];
        target.kind = if target.kind == Kind::Smb { Kind::Web } else { Kind::Smb };
        self.store_personal();
        self.show_target(ui);
    }

    pub fn clear_target(&mut self, ui: &Main) {
        let Some(index) = self.target else { return };
        self.personal.targets[index] = Target::default();
        self.store_personal();
        self.open_target(ui, None);
    }

    pub fn test_target(&mut self, ui: &Main) {
        let Some(index) = self.target else { return };
        let target = self.personal.targets[index].clone();
        if !target.configured() || self.sending.is_some() {
            ui.set_target_status("Bitte zuerst Server und Freigabe bzw. Adresse eintragen.".into());
            return;
        }
        let path = settings::state_dir().join("test.txt");
        if let Err(error) = store::write_private(&path, b"Q-LabECG Testdatei (technisches Experiment)\n") {
            ui.set_target_status(format!("Fehlgeschlagen: {error}").into());
            return;
        }
        ui.set_target_status("Sende …".into());
        self.sending = Some(share::send(target, "q-labecg-test.txt".into(), path));
    }

    pub fn next_keep(&mut self, ui: &Main) {
        self.settings.keep = settings::next(&KEEP, self.settings.keep);
        self.apply(ui, true);
        self.show_pages(ui);
    }

    pub fn next_auto_send(&mut self, ui: &Main) {
        if self.locked() {
            return;
        }
        self.settings.auto_send = settings::next(&settings::AUTO_SEND, self.settings.auto_send);
        // "aus" verwirft auch Wartendes, damit später nichts überraschend verschickt wird
        if self.settings.auto_send == 0 {
            self.library.ids().iter().for_each(|id| self.library.unqueue(id));
        }
        self.upload.now();
        self.apply(ui, true);
        self.show_pages(ui);
    }

    pub fn clear_pin(&mut self, ui: &Main) {
        if !self.locked() && self.personal.set_pin(None).is_ok() {
            self.store_personal();
            self.show_pages(ui);
        }
    }

    pub fn edit(&mut self, ui: &Main, edit: Edit) {
        // außer zum Entsperren nur mit offener Sperre
        if self.locked() && !matches!(edit, Edit::Unlock) {
            return;
        }
        let (title, hint, start) = match &edit {
            Edit::Name => ("Name", "", self.personal.name.clone()),
            Edit::Birthday => ("Geburtsdatum", "TT.MM.JJJJ", self.personal.birthday.clone()),
            Edit::Field(n) => {
                let Some(index) = self.target else { return };
                let mut target = self.personal.targets[index].clone();
                let Some(&field) = fields(target.kind).get(*n) else { return };
                let start = value(&mut target, field).clone();
                (label(field, target.kind), "", start)
            }
            Edit::Unlock => ("PIN eingeben", "", String::new()),
            Edit::PinNew => ("Neue PIN", "4 Ziffern", String::new()),
            Edit::PinRepeat(_) => ("PIN wiederholen", "", String::new()),
        };
        ui.set_edit_title(title.into());
        ui.set_edit_hint(hint.into());
        ui.set_edit_numeric(edit.is_pin());
        self.buffer = start;
        self.edit = Some(edit);
        self.show_buffer(ui);
        ui.set_editing(true);
    }

    fn show_buffer(&self, ui: &Main) {
        let kind = self.target.map_or(Kind::Smb, |i| self.personal.targets[i].kind);
        let secret = self.edit.as_ref().is_some_and(|e| e.secret(kind));
        let text = if secret { "•".repeat(self.buffer.chars().count()) } else { self.buffer.clone() };
        ui.set_edit_text(text.into());
    }

    pub fn type_key(&mut self, ui: &Main, key: &str) {
        let limit = if self.edit.as_ref().is_some_and(Edit::is_pin) { PIN_LENGTH } else { MAX_LENGTH };
        if self.buffer.chars().count() < limit {
            self.buffer.push_str(key);
        }
        self.show_buffer(ui);
    }

    pub fn backspace(&mut self, ui: &Main) {
        self.buffer.pop();
        self.show_buffer(ui);
    }

    pub fn cancel_edit(&mut self, ui: &Main) {
        self.edit = None;
        self.buffer.clear();
        ui.set_editing(false);
    }

    fn reject(&mut self, ui: &Main, edit: Edit, hint: &str) {
        self.buffer.clear();
        self.edit = Some(edit);
        self.show_buffer(ui);
        ui.set_edit_hint(hint.into());
    }

    pub fn accept_edit(&mut self, ui: &Main) {
        let Some(edit) = self.edit.take() else { return };
        let text = self.buffer.trim().to_owned();
        match edit {
            Edit::Name => self.personal.name = text,
            Edit::Birthday => self.personal.birthday = text,
            Edit::Field(n) => {
                let Some(index) = self.target else { return self.cancel_edit(ui) };
                let target = &mut self.personal.targets[index];
                let Some(&field) = fields(target.kind).get(n) else { return self.cancel_edit(ui) };
                // Passwörter dürfen mit Leerzeichen beginnen oder enden
                *value(target, field) = if field == Field::Password { self.buffer.clone() } else { text };
            }
            Edit::Unlock => {
                if self.pin_blocked.is_some_and(|t| t.elapsed() < PIN_PAUSE) {
                    return self.reject(ui, Edit::Unlock, "Zu viele Versuche, bitte 30 Sekunden warten.");
                }
                if !self.personal.check_pin(&self.buffer) {
                    self.pin_failures += 1;
                    if self.pin_failures >= PIN_TRIES {
                        self.pin_failures = 0;
                        self.pin_blocked = Some(Instant::now());
                    }
                    return self.reject(ui, Edit::Unlock, "Falsche PIN.");
                }
                self.pin_failures = 0;
                self.unlocked = true;
            }
            Edit::PinNew => {
                if self.buffer.len() != PIN_LENGTH {
                    return self.reject(ui, Edit::PinNew, "Bitte genau 4 Ziffern.");
                }
                let first = self.buffer.clone();
                self.edit(ui, Edit::PinRepeat(first));
                return;
            }
            Edit::PinRepeat(first) => {
                if first != self.buffer {
                    self.edit(ui, Edit::PinNew);
                    ui.set_edit_hint("Stimmte nicht überein, bitte neu eingeben.".into());
                    return;
                }
                match self.personal.set_pin(Some(&first)) {
                    Ok(()) => self.unlocked = true,
                    Err(error) => eprintln!("PIN: {error}"),
                }
            }
        }
        self.store_personal();
        // korrigierte Zugangsdaten sofort nutzen
        self.upload.now();
        self.cancel_edit(ui);
        self.show_pages(ui);
    }
}
