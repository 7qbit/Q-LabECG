//! Live-Anzeige auf dem Gerät. Technisches Experiment, kein Medizinprodukt.
mod clock;
mod gain;
mod input;
mod manage;
mod personal;
mod playout;
mod power;
mod records;
mod scale;
mod settings;
mod share;
mod sound;
mod store;
mod sysinfo;
mod sweep;
mod traces;
mod upload;

use std::{
    cell::RefCell,
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use ecg_core::{
    live::{Command, Message},
    protocol,
};
use slint::{platform::WindowEvent, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use playout::Playout;
use sound::Sound;
use settings::{Settings, DISPLAY_OFF, GAINS, POWER_OFF, SPEEDS, STANDBY, ZONES};
use power::Stage;
use personal::Personal;
use manage::Edit;
use records::Viewing;
use store::Library;
use ecg_core::recording::{Recorder, Recording};
use sweep::{Palette, DARK, LIGHT};
use traces::{lane_height, Traces, LANE_GAP};

slint::include_modules!();

const TREND_SECONDS: usize = 120;
const FS: f32 = protocol::SAMPLE_RATE_HZ as f32;
const FRAME: Duration = Duration::from_millis(25);
const ALL: [usize; 6] = [0, 1, 2, 3, 4, 5];

#[derive(Clone, Copy, PartialEq)]
enum View {
    Six,
    Focus(usize),
    /// Nur Ableitung I mit beiden Daumen.
    Single,
}

struct State {
    view: View,
    settings: Settings,
    playout: Playout,
    /// Schläge, deren Kurve noch im Puffer steckt.
    beats: VecDeque<Instant>,
    traces: Traces,
    palette: Palette,
    lanes: Vec<Rc<VecModel<Image>>>,
    heads: Rc<VecModel<Head>>,
    names: Rc<VecModel<SharedString>>,
    /// Indizes der sichtbaren Ableitungen.
    shown: Vec<usize>,
    trend: VecDeque<Option<f32>>,
    live: bool,
    last_data: Instant,
    beat_until: Option<Instant>,
    /// Letzte Berührung oder Messung.
    active_at: Instant,
    stage: Stage,
    /// Standby hat die Suche angehalten und setzt sie beim Wecken fort.
    resume: bool,
    info_at: Option<(i32, Instant)>,
    recorder: Option<Recorder>,
    /// Beendet, aber noch nicht gespeichert oder verworfen.
    finished: Option<(String, Recording)>,
    library: Library,
    personal: Personal,
    viewing: Option<Viewing>,
    edit: Option<Edit>,
    buffer: String,
    unlocked: bool,
    pin_failures: u32,
    pin_blocked: Option<Instant>,
    /// Erster Eintrag der Verlaufsseite.
    first: usize,
    /// Geöffnetes Netzwerkziel.
    target: Option<usize>,
    sending: Option<mpsc::Receiver<Result<(), String>>>,
    upload: upload::Upload,
}

impl State {
    fn show(&mut self, ui: &Main, view: View) {
        self.view = view;
        let leads: Vec<usize> = match view {
            View::Six => ALL.to_vec(),
            View::Focus(lead) => vec![lead],
            View::Single => vec![0],
        };
        self.lanes = leads.iter().map(|_| Rc::new(VecModel::from(vec![Image::default(); sweep::TILES]))).collect();
        let lanes: Vec<ModelRc<Image>> = self.lanes.iter().map(|l| ModelRc::from(l.clone())).collect();
        ui.set_lane_height(lane_height(leads.len()) as i32 as f32);
        self.heads = Rc::new(VecModel::from(vec![Head::default(); leads.len()]));
        ui.set_heads(ModelRc::from(self.heads.clone()));
        ui.set_lanes(ModelRc::new(VecModel::from(lanes)));
        self.names = Rc::new(VecModel::from(leads.iter().map(|&l| SharedString::from(protocol::LEADS[l])).collect::<Vec<_>>()));
        ui.set_leads(ModelRc::from(self.names.clone()));
        self.shown = leads.clone();
        ui.set_single_mode(view == View::Single);
        self.traces = Traces::new(leads, self.palette, self.settings.smooth, self.settings.speed);
        self.traces.publish(&self.lanes);
    }

    /// Einstellungen in die Oberfläche übernehmen und speichern.
    fn apply(&mut self, ui: &Main, save: bool) {
        let s = self.settings;
        ui.set_dark(s.dark);
        ui.set_sound(s.sound);
        ui.set_smooth(s.smooth);
        ui.set_gain(format!("{} mm/mV", s.gain).into());
        ui.set_speed(format!("{} mm/s", s.speed).into());
        ui.set_duration(s.duration as i32);
        ui.set_duration_text(duration_text(s.duration).into());
        ui.set_zone(ZONES.iter().position(|&z| z == s.zone).unwrap_or(0) as i32);
        ui.set_display_off(minutes_text(s.display_off).into());
        ui.set_standby(minutes_text(s.standby).into());
        ui.set_auto_off(minutes_text(s.power_off).into());
        if save {
            if let Err(error) = s.save() {
                eprintln!("Einstellungen: {error}");
            }
        }
    }

    /// Messung zu Ende: nichts Altes stehen lassen.
    fn end_live(&mut self) {
        self.playout.clear();
        self.beats.clear();
        if std::mem::take(&mut self.live) && self.viewing.is_none() {
            self.traces.blank();
        }
    }

    fn update_clock(&self, ui: &Main) {
        let (date, time) = clock::format(jiff::Timestamp::now(), self.settings.zone);
        if ui.get_time() != time.as_str() {
            ui.set_time(time.into());
            ui.set_date(date.into());
            ui.set_synced(clock::synchronised());
        }
    }

    /// Systemangaben nur lesen, während die Seite offen ist.
    fn update_info(&mut self, ui: &Main) {
        let page = ui.get_page();
        if !ui.get_setup() || self.info_at.is_some_and(|(p, at)| p == page && at.elapsed() < Duration::from_secs(5)) {
            return;
        }
        match page {
            6 => {
                ui.set_hardware(rows(sysinfo::hardware()));
                ui.set_software(rows(sysinfo::software()));
            }
            3 => ui.set_network(rows(sysinfo::network())),
            _ => {}
        }
        self.info_at = Some((page, Instant::now()));
    }

    /// Bildschirm wecken und eine angehaltene Suche fortsetzen.
    fn touch(&mut self, ui: &Main, daemon: &Daemon) {
        self.active_at = Instant::now();
        self.rest(ui, daemon, Stage::Active);
    }

    fn rest(&mut self, ui: &Main, daemon: &Daemon, stage: Stage) {
        if stage == self.stage {
            return;
        }
        let dark = stage != Stage::Active;
        // nach dem Wecken wieder gesperrt
        if dark && self.personal.has_pin() {
            self.unlocked = false;
            self.cancel_edit(ui);
            self.close_view(ui, false);
            self.show_pages(ui);
        }
        if dark != (self.stage != Stage::Active) {
            // Nur schwarz zeichnen: HDMI abzuschalten hat den Touch-Controller aufgehängt
            ui.set_asleep(dark);
            eprintln!("Anzeige {}", if dark { "aus" } else { "an" });
        }
        if stage >= Stage::Standby && self.stage < Stage::Standby && ui.get_running() {
            self.resume = true;
            daemon.send(Command::Stop);
        }
        if stage == Stage::Active && std::mem::take(&mut self.resume) {
            daemon.send(Command::Start);
        }
        if stage == Stage::PowerOff {
            daemon.send(Command::PowerOff);
        }
        self.stage = stage;
    }

    /// Abweichende Verstärkung einer Spur immer anschreiben.
    fn label_lanes(&self) {
        for (row, (&lead, used)) in self.shown.iter().zip(self.traces.gains()).enumerate() {
            let name = match used {
                Some(g) if g != self.settings.gain => format!("{} ·{g}", protocol::LEADS[lead]),
                _ => protocol::LEADS[lead].to_owned(),
            };
            if self.names.row_data(row).is_some_and(|n| n != name.as_str()) {
                self.names.set_row_data(row, name.into());
            }
        }
    }

    fn clear_values(ui: &Main) {
        ui.set_bpm("--".into());
        ui.set_rmssd("--".into());
        ui.set_signal("--".into());
    }

    fn handle(&mut self, ui: &Main, message: Message) {
        self.record(ui, &message);
        match message {
            Message::Idle { lost } => {
                self.end_live();
                ui.set_running(false);
                ui.set_status(if lost { "Signal verloren" } else { "Bereit" }.into());
                Self::clear_values(ui);
                if lost && !ui.get_show_result() {
                    ui.set_show_hint(true);
                }
            }
            Message::Searching => {
                self.end_live();
                ui.set_running(true);
                ui.set_show_hint(false);
                ui.set_status("Finger auflegen".into());
                Self::clear_values(ui);
            }
            Message::Connected { battery } => {
                self.live = true;
                self.last_data = Instant::now();
                self.traces.reset_filters();
                ui.set_running(true);
                ui.set_status("Live".into());
                ui.set_battery(battery.map_or("--".into(), |b| format!("{b} %").into()));
                self.arm();
            }
            Message::Samples(pairs) => {
                self.last_data = Instant::now();
                ui.set_signal("ok".into());
                self.playout.push(pairs.into_iter().map(Some));
            }
            Message::Noise(count) => {
                self.last_data = Instant::now();
                ui.set_signal("Kontakt?".into());
                self.playout.push((0..count).map(|_| None));
            }
            Message::Beat(age) => {
                // Ton und Herz dann, wenn die Spitze gezeichnet wird
                let delay = (self.playout.delay(FS) + self.traces.delay() - age as f32 / FS).max(0.0);
                self.beats.push_back(Instant::now() + Duration::from_secs_f32(delay));
            }
            Message::Rhythm(rhythm) => {
                ui.set_bpm(rhythm.map_or("--".into(), |r| format!("{:.0}", r.bpm).into()));
                ui.set_rmssd(rhythm.map_or("--".into(), |r| format!("{:.0}", r.rmssd_ms).into()));
                self.trend.push_back(rhythm.map(|r| r.bpm));
                if self.trend.len() > TREND_SECONDS {
                    self.trend.pop_front();
                }
                ui.set_trend(trend_image(&self.trend));
            }
        }
    }

    fn tick(&mut self, ui: &Main, elapsed: f32, sound: &Sound) {
        if self.viewing.is_some() {
            self.playout.clear();
            self.beats.clear();
            return;
        }
        let draw = !ui.get_paused();
        let gain = self.settings.gain;
        for sample in self.playout.take(elapsed, FS) {
            self.traces.push(sample, gain, draw);
        }
        let silent = !self.live || self.last_data.elapsed() > Duration::from_millis(500);
        if silent && draw && self.playout.delay(FS) == 0.0 {
            self.traces.flat(elapsed);
        }
        while self.beats.front().is_some_and(|&t| Instant::now() >= t) {
            self.beats.pop_front();
            ui.set_beat(true);
            self.beat_until = Some(Instant::now() + Duration::from_millis(130));
            if self.settings.sound {
                sound.beep();
            }
        }
        if self.beat_until.is_some_and(|t| Instant::now() >= t) {
            self.beat_until = None;
            ui.set_beat(false);
        }
        self.traces.publish(&self.lanes);
        self.label_lanes();
        for (row, (x, y)) in self.traces.heads().enumerate() {
            let head = Head { x, y };
            if self.heads.row_data(row) != Some(head.clone()) {
                self.heads.set_row_data(row, head);
            }
        }
    }
}

fn rows(values: Vec<(&str, String)>) -> ModelRc<Row> {
    let rows: Vec<Row> = values.into_iter().map(|(label, value)| Row { label: label.into(), value: value.into() }).collect();
    ModelRc::new(VecModel::from(rows))
}

fn duration_text(seconds: u32) -> String {
    match seconds {
        0 => "aus (Live)".into(),
        s if s < 60 => format!("{s} s"),
        s if s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{}:{:02} min", s / 60, s % 60),
    }
}

fn minutes_text(minutes: u32) -> String {
    match minutes {
        0 => "nie".into(),
        m => format!("nach {m} min"),
    }
}

/// Verbindung zum Dienst: eigener Lese-Thread, Befehle über denselben Socket.
#[derive(Clone, Default)]
struct Daemon {
    stream: Arc<Mutex<Option<UnixStream>>>,
    /// Gewählter Modus; wird nach jedem Verbinden erneut gemeldet.
    single_lead: Arc<AtomicBool>,
    /// Aufnahmedauer gewählt: der Dienst trennt später.
    patient: Arc<AtomicBool>,
}

impl Daemon {
    fn send(&self, command: Command) {
        match command {
            Command::SingleLead(single) => self.single_lead.store(single, Ordering::Relaxed),
            Command::Patient(patient) => self.patient.store(patient, Ordering::Relaxed),
            _ => {}
        }
        if let Some(stream) = self.stream.lock().expect("Socket").as_mut() {
            let _ = writeln!(stream, "{command}");
        }
    }

    fn receive(&self) -> mpsc::Receiver<Message> {
        let (tx, rx) = mpsc::channel();
        let daemon = self.clone();
        std::thread::spawn(move || loop {
            if let Ok(stream) = UnixStream::connect(ecg_core::live::SOCKET) {
                *daemon.stream.lock().expect("Socket") = stream.try_clone().ok();
                daemon.send(Command::SingleLead(daemon.single_lead.load(Ordering::Relaxed)));
                daemon.send(Command::Patient(daemon.patient.load(Ordering::Relaxed)));
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    if let Some(message) = Message::parse(&line) {
                        if tx.send(message).is_err() {
                            return;
                        }
                    }
                }
                *daemon.stream.lock().expect("Socket") = None;
                let _ = tx.send(Message::Idle { lost: false });
            }
            std::thread::sleep(Duration::from_secs(1));
        });
        rx
    }
}

fn trend_image(values: &VecDeque<Option<f32>>) -> Image {
    const W: usize = 240;
    const H: usize = 32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(W as u32, H as u32);
    let pixels = buffer.make_mut_slice();
    for (n, bpm) in values.iter().enumerate() {
        let Some(bpm) = bpm else { continue };
        // Achse 40 bis 160 Schläge je Minute
        let y = ((1.0 - (bpm - 40.0) / 120.0) * (H - 2) as f32).clamp(0.0, (H - 2) as f32) as usize;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            pixels[(y + dy) * W + n * W / TREND_SECONDS + dx] = Rgba8Pixel { r: 255, g: 165, b: 0, a: 255 };
        }
    }
    Image::from_rgba8_premultiplied(buffer)
}

/// Rückrufe für Aufnahme, Verlauf, Profil und Speicher.
fn bind(ui: &Main, state: &Rc<RefCell<State>>, daemon: &Daemon) {
    macro_rules! on {
        ($setter:ident, |$u:ident, $s:ident $(, $arg:ident)*| $body:expr) => {{
            let (weak, shared) = (ui.as_weak(), state.clone());
            ui.$setter(move |$($arg),*| {
                let Some($u) = weak.upgrade() else { return };
                let mut $s = shared.borrow_mut();
                $body;
            });
        }};
    }
    on!(on_save_result, |ui, state| state.save_result(&ui));
    on!(on_discard_result, |ui, state| state.discard_result(&ui));
    on!(on_show_page, |ui, state, page| {
        state.target = None;
        if page < 0 {
            state.unlocked = false;
        } else {
            ui.set_page(page);
            state.show_pages(&ui);
        }
    });
    on!(on_unlock, |ui, state| state.edit(&ui, Edit::Unlock));
    let link = daemon.clone();
    on!(on_open_entry, |ui, state, index| state.open_entry(&ui, &link, index.max(0) as usize));
    on!(on_list_previous, |ui, state| state.turn_list(&ui, false));
    on!(on_list_next, |ui, state| state.turn_list(&ui, true));
    on!(on_view_previous, |ui, state| state.turn_view(&ui, false));
    on!(on_view_next, |ui, state| state.turn_view(&ui, true));
    on!(on_view_close, |ui, state, to_list| state.close_view(&ui, to_list));
    on!(on_view_delete, |ui, state| state.delete_viewed(&ui));
    on!(on_open_send, |ui, state| state.open_send(&ui));
    on!(on_send_to, |ui, state, target| state.send_viewed(&ui, target.max(0) as usize));
    on!(on_edit_name, |ui, state| state.edit(&ui, Edit::Name));
    on!(on_edit_birthday, |ui, state| state.edit(&ui, Edit::Birthday));
    on!(on_set_pin, |ui, state| state.edit(&ui, Edit::PinNew));
    on!(on_clear_pin, |ui, state| state.clear_pin(&ui));
    on!(on_next_keep, |ui, state| state.next_keep(&ui));
    on!(on_next_auto_send, |ui, state| state.next_auto_send(&ui));
    on!(on_edit_target, |ui, state, index| state.open_target(&ui, Some(index.max(0) as usize)));
    on!(on_edit_field, |ui, state, index| state.edit(&ui, Edit::Field(index.max(0) as usize)));
    on!(on_toggle_kind, |ui, state| state.toggle_kind(&ui));
    on!(on_test_target, |ui, state| state.test_target(&ui));
    on!(on_clear_target, |ui, state| state.clear_target(&ui));
    on!(on_close_target, |ui, state| state.open_target(&ui, None));
    on!(on_type_key, |ui, state, key| state.type_key(&ui, &key));
    on!(on_backspace, |ui, state| state.backspace(&ui));
    on!(on_accept_edit, |ui, state| state.accept_edit(&ui));
    on!(on_cancel_edit, |ui, state| state.cancel_edit(&ui));
}

/// Rückruf mit Zugriff auf Oberfläche und Zustand.
fn action(ui: &Main, state: &Rc<RefCell<State>>, f: impl Fn(&Main, &mut State) + 'static) -> impl Fn() + 'static {
    let (weak, state) = (ui.as_weak(), state.clone());
    move || {
        if let Some(ui) = weak.upgrade() {
            f(&ui, &mut state.borrow_mut());
        }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = Main::new()?;
    ui.set_lane_gap(LANE_GAP as f32);
    let settings = Settings::load();
    let palette = if settings.dark { DARK } else { LIGHT };
    let state = Rc::new(RefCell::new(State {
        view: View::Six,
        settings,
        playout: Playout::default(),
        beats: VecDeque::new(),
        traces: Traces::new(ALL.to_vec(), palette, settings.smooth, settings.speed),
        palette,
        lanes: Vec::new(),
        heads: Rc::default(),
        names: Rc::default(),
        shown: Vec::new(),
        trend: VecDeque::new(),
        live: false,
        last_data: Instant::now(),
        beat_until: None,
        active_at: Instant::now(),
        stage: Stage::Active,
        resume: false,
        info_at: None,
        recorder: None,
        finished: None,
        library: Library::new(settings::state_dir().join("recordings")),
        personal: Personal::load(),
        viewing: None,
        edit: None,
        buffer: String::new(),
        unlocked: false,
        pin_failures: 0,
        pin_blocked: None,
        first: 0,
        target: None,
        sending: None,
        upload: Default::default(),
    }));
    ui.set_zones(ModelRc::new(VecModel::from(ZONES.iter().map(|&z| SharedString::from(z)).collect::<Vec<_>>())));
    state.borrow_mut().apply(&ui, false);
    state.borrow_mut().show(&ui, if settings.single_lead { View::Single } else { View::Six });
    let daemon = Daemon::default();
    daemon.single_lead.store(settings.single_lead, Ordering::Relaxed);
    daemon.patient.store(settings.duration > 0, Ordering::Relaxed);
    let sound = Sound::start();
    sound.enable(settings.sound);

    let link = daemon.clone();
    ui.on_toggle_live(action(&ui, &state, move |ui, _| {
        ui.set_show_hint(false);
        link.send(if ui.get_running() { Command::Stop } else { Command::Start });
    }));
    let link = daemon.clone();
    ui.on_retry(action(&ui, &state, move |ui, _| {
        ui.set_show_hint(false);
        link.send(Command::Start);
    }));
    let link = daemon.clone();
    ui.on_toggle_single(action(&ui, &state, move |ui, state| {
        let single = !state.settings.single_lead;
        state.settings.single_lead = single;
        link.send(Command::SingleLead(single));
        state.show(ui, if single { View::Single } else { View::Six });
        state.apply(ui, true);
        // eine laufende Aufnahme passt nicht mehr dazu
        state.recorder = None;
        state.arm();
    }));
    ui.on_next_gain(action(&ui, &state, |ui, state| {
        state.settings.gain = settings::next(&GAINS, state.settings.gain);
        state.apply(ui, true);
        state.draw_view(ui);
    }));
    ui.on_next_speed(action(&ui, &state, |ui, state| {
        state.settings.speed = settings::next(&SPEEDS, state.settings.speed);
        state.traces.set_speed(state.settings.speed);
        state.apply(ui, true);
        state.draw_view(ui);
    }));
    ui.on_toggle_smooth(action(&ui, &state, |ui, state| {
        state.settings.smooth = !state.settings.smooth;
        state.traces.set_smooth(state.settings.smooth);
        state.apply(ui, true);
    }));
    let switch = sound.clone();
    ui.on_toggle_sound(action(&ui, &state, move |ui, state| {
        state.settings.sound = !state.settings.sound;
        switch.enable(state.settings.sound);
        state.apply(ui, true);
    }));
    ui.on_toggle_theme(action(&ui, &state, |ui, state| {
        state.settings.dark = !state.settings.dark;
        state.palette = if state.settings.dark { DARK } else { LIGHT };
        let palette = state.palette;
        state.traces.set_palette(palette);
        state.apply(ui, true);
    }));
    let link = daemon.clone();
    ui.on_power_off(action(&ui, &state, move |ui, state| {
        state.apply(ui, true);
        ui.set_status("Fährt herunter".into());
        link.send(Command::PowerOff);
    }));
    let (weak, shared) = (ui.as_weak(), state.clone());
    ui.on_tap_lane(move |lane| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = shared.borrow_mut();
        match state.view {
            View::Six => state.show(&ui, View::Focus(lane as usize)),
            View::Focus(_) => state.show(&ui, View::Six),
            View::Single => {}
        }
        state.draw_view(&ui);
    });

    let link = daemon.clone();
    let (weak, shared) = (ui.as_weak(), state.clone());
    ui.global::<Activity>().on_touched(move || {
        let Some(ui) = weak.upgrade() else { return };
        // Rückrufe, die selbst schon den Zustand halten, gibt es hier nicht
        shared.borrow_mut().touch(&ui, &link);
    });
    let (weak, shared, link) = (ui.as_weak(), state.clone(), daemon.clone());
    ui.on_set_duration(move |seconds| {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = shared.borrow_mut();
        state.settings.duration = seconds.max(0) as u32;
        state.apply(&ui, true);
        link.send(Command::Patient(state.settings.duration > 0));
        state.recorder = None;
        state.arm();
        if state.live {
            ui.set_status("Live".into());
        }
    });
    bind(&ui, &state, &daemon);
    let (weak, shared, link) = (ui.as_weak(), state.clone(), daemon.clone());
    ui.on_key_input(move |text| {
        let (Some(ui), Some(press)) = (weak.upgrade(), input::press(&text)) else { return };
        {
            let mut state = shared.borrow_mut();
            // wie bei Touch: der erste Tastendruck weckt nur
            let asleep = state.stage != Stage::Active;
            state.touch(&ui, &link);
            if asleep || input::typing(&ui, &mut state, press) {
                return;
            }
        }
        input::shortcut(&ui, press);
    });
    let (weak, shared) = (ui.as_weak(), state.clone());
    ui.on_select_zone(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(&zone) = ZONES.get(index as usize) else { return };
        let mut state = shared.borrow_mut();
        state.settings.zone = zone;
        state.apply(&ui, true);
    });
    ui.on_next_display_off(action(&ui, &state, |ui, state| {
        state.settings.display_off = settings::next(&DISPLAY_OFF, state.settings.display_off);
        state.apply(ui, true);
    }));
    ui.on_next_standby(action(&ui, &state, |ui, state| {
        state.settings.standby = settings::next(&STANDBY, state.settings.standby);
        state.apply(ui, true);
    }));
    ui.on_next_auto_off(action(&ui, &state, |ui, state| {
        state.settings.power_off = settings::next(&POWER_OFF, state.settings.power_off);
        state.apply(ui, true);
    }));

    let inbox = daemon.receive();
    let link = daemon.clone();
    let weak = ui.as_weak();
    let mut last = Instant::now();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, FRAME, move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = state.borrow_mut();
        for message in inbox.try_iter() {
            // eine sendende Kardia weckt die Anzeige
            if matches!(message, Message::Connected { .. }) {
                state.touch(&ui, &link);
            }
            state.handle(&ui, message);
        }
        state.poll_recording(&ui, &link);
        state.poll_sending(&ui);
        state.poll_upload(&ui);
        if state.live || state.sending.is_some() {
            state.active_at = Instant::now();
        }
        let stage = power::stage(state.active_at.elapsed(), &state.settings);
        state.rest(&ui, &link, stage);
        state.update_clock(&ui);
        state.update_info(&ui);
        let elapsed = last.elapsed().as_secs_f32().min(0.2);
        last = Instant::now();
        if state.stage == Stage::Active {
            state.tick(&ui, elapsed, &sound);
        }
    });
    ui.show()?;
    let size = ui.window().size();
    let scale_factor = scale::factor(size.width, size.height);
    if scale_factor != 1.0 {
        eprintln!("Bildschirm {}x{}, Skalierung {scale_factor}", size.width, size.height);
        ui.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
        // ohne passende logische Größe zeichnet der Renderer über den Puffer hinaus
        ui.window().dispatch_event(WindowEvent::Resized { size: size.to_logical(scale_factor) });
    }
    slint::run_event_loop()
}
