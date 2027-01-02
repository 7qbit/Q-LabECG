//! Live-Anzeige auf dem Gerät. Technisches Experiment, kein Medizinprodukt.
mod sweep;

use std::{
    cell::Cell,
    collections::VecDeque,
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

use ecg_core::{filter::Monitor, live::Message, protocol};
use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel};
use sweep::{Sweep, TILES, WIDTH};

slint::include_modules!();

const FS: f32 = protocol::SAMPLE_RATE_HZ as f32;
const SECONDS_ACROSS: f32 = 5.0;
/// Rohwerte, die bei Verstärkung x1 eine Kurvenhöhe füllen.
const FULL_SCALE: f32 = 12_000.0;
const GAINS: [f32; 4] = [1.0, 2.0, 4.0, 0.5];
const TREND_SECONDS: usize = 120;

/// Bereitet Samples auf und verteilt sie auf Bildspalten.
struct Traces {
    filters: [Monitor; 2],
    sweeps: Vec<Sweep>,
    low: [f32; 6],
    high: [f32; 6],
    phase: f32,
}

impl Traces {
    fn new() -> Self {
        Self {
            filters: [Monitor::new(FS), Monitor::new(FS)],
            sweeps: (0..6).map(|_| Sweep::new()).collect(),
            low: [f32::MAX; 6],
            high: [f32::MIN; 6],
            phase: 0.0,
        }
    }

    fn push(&mut self, (i, ii): (i16, i16), gain: f32, draw: bool) {
        let i = self.filters[0].step(f32::from(i));
        let ii = self.filters[1].step(f32::from(ii));
        if !draw {
            return;
        }
        for (lead, value) in protocol::derive(i, ii).into_iter().enumerate() {
            let y = value * gain * sweep::TILE_H as f32 / FULL_SCALE;
            self.low[lead] = self.low[lead].min(y);
            self.high[lead] = self.high[lead].max(y);
        }
        self.phase += WIDTH as f32 / (FS * SECONDS_ACROSS);
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            for (lead, sweep) in self.sweeps.iter_mut().enumerate() {
                sweep.push(self.low[lead], self.high[lead]);
            }
            self.low = [f32::MAX; 6];
            self.high = [f32::MIN; 6];
        }
    }
}

/// Liest den Dienst in einem eigenen Thread und verbindet sich bei Bedarf neu.
fn receive() -> mpsc::Receiver<Message> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || loop {
        if let Ok(stream) = UnixStream::connect(ecg_core::live::SOCKET) {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if let Some(message) = Message::parse(&line) {
                    if tx.send(message).is_err() {
                        return;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    });
    rx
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
    let tiles = Rc::new(VecModel::from(vec![Image::default(); 6 * TILES]));
    ui.set_tiles(ModelRc::from(tiles.clone()));

    let paused = Rc::new(Cell::new(false));
    let gain = Rc::new(Cell::new(0usize));
    let (weak, flag) = (ui.as_weak(), paused.clone());
    ui.on_toggle_pause(move || {
        flag.set(!flag.get());
        if let Some(ui) = weak.upgrade() {
            ui.set_paused(flag.get());
        }
    });
    let (weak, index) = (ui.as_weak(), gain.clone());
    ui.on_next_gain(move || {
        index.set((index.get() + 1) % GAINS.len());
        if let Some(ui) = weak.upgrade() {
            ui.set_gain(format!("x{}", GAINS[index.get()]).into());
        }
    });

    let inbox = receive();
    let mut traces = Traces::new();
    let mut trend: VecDeque<Option<f32>> = VecDeque::new();
    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(40), move || {
        let Some(ui) = weak.upgrade() else { return };
        for message in inbox.try_iter() {
            match message {
                Message::Searching => {
                    ui.set_state("Finger auflegen".into());
                    ui.set_bpm("--".into());
                    ui.set_rmssd("--".into());
                    ui.set_signal("--".into());
                }
                Message::Connected { battery } => {
                    traces.filters = [Monitor::new(FS), Monitor::new(FS)];
                    ui.set_state("Live".into());
                    ui.set_battery(battery.map_or("--".into(), |b| format!("{b} %").into()));
                }
                Message::Samples(pairs) => {
                    let railed = pairs.iter().any(|&(i, ii)| i.unsigned_abs() >= 30_000 || ii.unsigned_abs() >= 30_000);
                    ui.set_signal(if railed { "Kontakt!" } else { "ok" }.into());
                    for pair in pairs {
                        traces.push(pair, GAINS[gain.get()], !paused.get());
                    }
                }
                Message::Rhythm(rhythm) => {
                    ui.set_bpm(rhythm.map_or("--".into(), |r| format!("{:.0}", r.bpm).into()));
                    ui.set_rmssd(rhythm.map_or("--".into(), |r| format!("{:.0}", r.rmssd_ms).into()));
                    trend.push_back(rhythm.map(|r| r.bpm));
                    if trend.len() > TREND_SECONDS {
                        trend.pop_front();
                    }
                    ui.set_trend(trend_image(&trend));
                }
            }
        }
        for (lead, sweep) in traces.sweeps.iter_mut().enumerate() {
            for (tile, image) in sweep.take_dirty() {
                tiles.set_row_data(lead * TILES + tile, image);
            }
        }
        debug_assert_eq!(tiles.row_count(), 6 * TILES);
    });
    ui.run()
}
