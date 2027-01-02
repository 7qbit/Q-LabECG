//! Live-Anzeige auf dem Gerät. Technisches Experiment, kein Medizinprodukt.
mod gain;
mod playout;
mod settings;
mod sound;
mod sweep;
mod traces;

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
use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use playout::Playout;
use sound::Sound;
use settings::{Settings, GAINS, SPEEDS};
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
        if std::mem::take(&mut self.live) {
            self.traces.blank();
        }
    }

    fn clear_values(ui: &Main) {
        ui.set_bpm("--".into());
        ui.set_rmssd("--".into());
        ui.set_signal("--".into());
    }

    fn handle(&mut self, ui: &Main, message: Message) {
        match message {
            Message::Idle { lost } => {
                self.end_live();
                ui.set_running(false);
                ui.set_status(if lost { "Signal verloren" } else { "Bereit" }.into());
                Self::clear_values(ui);
                if lost {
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
        // abweichende Verstärkung einer Spur immer anschreiben
        for (row, (&lead, used)) in self.shown.iter().zip(self.traces.gains()).enumerate() {
            let name = match used {
                Some(g) if g != self.settings.gain => format!("{} ·{g}", protocol::LEADS[lead]),
                _ => protocol::LEADS[lead].to_owned(),
            };
            if self.names.row_data(row).is_some_and(|n| n != name.as_str()) {
                self.names.set_row_data(row, name.into());
            }
        }
        for (row, (x, y)) in self.traces.heads().enumerate() {
            let head = Head { x, y };
            if self.heads.row_data(row) != Some(head.clone()) {
                self.heads.set_row_data(row, head);
            }
        }
    }
}

/// Verbindung zum Dienst: eigener Lese-Thread, Befehle über denselben Socket.
#[derive(Clone, Default)]
struct Daemon {
    stream: Arc<Mutex<Option<UnixStream>>>,
    /// Gewählter Modus; wird nach jedem Verbinden erneut gemeldet.
    single_lead: Arc<AtomicBool>,
}

impl Daemon {
    fn send(&self, command: Command) {
        if let Command::SingleLead(single) = command {
            self.single_lead.store(single, Ordering::Relaxed);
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
    }));
    state.borrow_mut().apply(&ui, false);
    state.borrow_mut().show(&ui, if settings.single_lead { View::Single } else { View::Six });
    let daemon = Daemon::default();
    daemon.single_lead.store(settings.single_lead, Ordering::Relaxed);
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
    }));
    ui.on_next_gain(action(&ui, &state, |ui, state| {
        state.settings.gain = settings::next(&GAINS, state.settings.gain);
        state.apply(ui, true);
    }));
    ui.on_next_speed(action(&ui, &state, |ui, state| {
        state.settings.speed = settings::next(&SPEEDS, state.settings.speed);
        state.traces.set_speed(state.settings.speed);
        state.apply(ui, true);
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
    });

    let inbox = daemon.receive();
    let weak = ui.as_weak();
    let mut last = Instant::now();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, FRAME, move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = state.borrow_mut();
        for message in inbox.try_iter() {
            state.handle(&ui, message);
        }
        let elapsed = last.elapsed().as_secs_f32().min(0.2);
        last = Instant::now();
        state.tick(&ui, elapsed, &sound);
    });
    ui.run()
}
