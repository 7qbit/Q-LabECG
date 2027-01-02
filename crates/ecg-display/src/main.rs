//! Live-Anzeige auf dem Gerät. Technisches Experiment, kein Medizinprodukt.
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
use slint::{Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use sweep::{Palette, DARK, LIGHT};
use traces::{lane_height, Traces, LANE_GAP};

slint::include_modules!();

/// mm je mV, wie auf EKG-Papier.
const GAINS: [f32; 4] = [10.0, 20.0, 40.0, 5.0];
const TREND_SECONDS: usize = 120;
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
    gain: usize,
    traces: Traces,
    palette: Palette,
    tiles: Rc<VecModel<Image>>,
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
        let names: Vec<SharedString> = leads.iter().map(|&l| protocol::LEADS[l].into()).collect();
        self.tiles = Rc::new(VecModel::from(vec![Image::default(); leads.len() * sweep::TILES]));
        ui.set_lane_height(lane_height(leads.len()) as i32 as f32);
        ui.set_tiles(ModelRc::from(self.tiles.clone()));
        ui.set_leads(ModelRc::new(VecModel::from(names)));
        ui.set_single_mode(view == View::Single);
        self.traces = Traces::new(leads, self.palette);
        self.traces.publish(&self.tiles);
    }

    /// Messung zu Ende: nichts Altes stehen lassen.
    fn end_live(&mut self) {
        if std::mem::take(&mut self.live) {
            self.traces.blank();
        }
    }

    fn clear_values(ui: &Main) {
        ui.set_bpm("--".into());
        ui.set_rmssd("--".into());
        ui.set_signal("--".into());
    }

    fn handle(&mut self, ui: &Main, message: Message, beeper: &mpsc::Sender<()>) {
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
                let railed = pairs.iter().any(|&(i, _)| i.unsigned_abs() >= 30_000);
                ui.set_signal(if railed { "Kontakt?" } else { "ok" }.into());
                let draw = !ui.get_paused();
                for pair in pairs {
                    self.traces.push(pair, GAINS[self.gain], draw);
                }
            }
            Message::Beat => {
                if ui.get_blink() {
                    ui.set_beat(true);
                    self.beat_until = Some(Instant::now() + Duration::from_millis(150));
                }
                if ui.get_sound() {
                    let _ = beeper.send(());
                }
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

    fn tick(&mut self, ui: &Main, elapsed: f32) {
        let silent = !self.live || self.last_data.elapsed() > Duration::from_millis(500);
        if silent && !ui.get_paused() {
            self.traces.flat(elapsed);
        }
        if self.beat_until.is_some_and(|t| Instant::now() >= t) {
            self.beat_until = None;
            ui.set_beat(false);
        }
        self.traces.publish(&self.tiles);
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
    const H: usize = 42;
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

fn main() -> Result<(), slint::PlatformError> {
    let ui = Main::new()?;
    ui.set_lane_gap(LANE_GAP as f32);
    let state = Rc::new(RefCell::new(State {
        view: View::Six,
        gain: 0,
        traces: Traces::new(ALL.to_vec(), DARK),
        palette: DARK,
        tiles: Rc::default(),
        trend: VecDeque::new(),
        live: false,
        last_data: Instant::now(),
        beat_until: None,
    }));
    state.borrow_mut().show(&ui, View::Six);
    let daemon = Daemon::default();

    let (weak, link) = (ui.as_weak(), daemon.clone());
    ui.on_toggle_live(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_show_hint(false);
        link.send(if ui.get_running() { Command::Stop } else { Command::Start });
    });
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
    let (weak, shared, link) = (ui.as_weak(), state.clone(), daemon.clone());
    ui.on_set_single(move |single| {
        let Some(ui) = weak.upgrade() else { return };
        link.send(Command::SingleLead(single));
        shared.borrow_mut().show(&ui, if single { View::Single } else { View::Six });
    });
    let (weak, shared) = (ui.as_weak(), state.clone());
    ui.on_next_gain(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = shared.borrow_mut();
        state.gain = (state.gain + 1) % GAINS.len();
        ui.set_gain(format!("{} mm/mV", GAINS[state.gain]).into());
    });

    let (weak, shared) = (ui.as_weak(), state.clone());
    ui.on_toggle_theme(move || {
        let Some(ui) = weak.upgrade() else { return };
        let dark = !ui.get_dark();
        ui.set_dark(dark);
        let mut state = shared.borrow_mut();
        state.palette = if dark { DARK } else { LIGHT };
        let palette = state.palette;
        state.traces.set_palette(palette);
    });

    let inbox = daemon.receive();
    let beeper = sound::start();
    let weak = ui.as_weak();
    let mut last = Instant::now();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(40), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut state = state.borrow_mut();
        for message in inbox.try_iter() {
            state.handle(&ui, message, &beeper);
        }
        let elapsed = last.elapsed().as_secs_f32().min(0.2);
        last = Instant::now();
        state.tick(&ui, elapsed);
    });
    ui.run()
}
