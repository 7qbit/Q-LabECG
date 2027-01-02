//! Monitorton je Schlag über ALSA (HDMI).
//!
//! Das Gerät bleibt bei eingeschaltetem Ton offen und bekommt Stille: Öffnen je Schlag
//! knackt und verschluckt bei HDMI den Anfang.
use std::{f32::consts::TAU, sync::mpsc};

use alsa::{
    pcm::{Access, Format, HwParams, PCM},
    Direction, ValueOr,
};

const RATE: u32 = 48_000;
const PERIOD: usize = 480; // 10 ms

enum Request {
    Enable(bool),
    Beep,
}

#[derive(Clone)]
pub struct Sound(mpsc::Sender<Request>);

/// 90 ms, 784 Hz mit leiser Oktave, weicher Anschlag und Ausklang (Stereo).
fn tone() -> Vec<i16> {
    let len = RATE as usize * 90 / 1000;
    let ramp = |n: usize, samples: usize| {
        let x = (n as f32 / samples as f32).min(1.0);
        0.5 - 0.5 * (TAU / 2.0 * x).cos()
    };
    (0..len)
        .flat_map(|n| {
            let t = n as f32 / RATE as f32;
            let envelope = ramp(n, RATE as usize / 125) * ramp(len - 1 - n, len / 2);
            let v = (TAU * 784.0 * t).sin() + 0.2 * (TAU * 1568.0 * t).sin();
            [(v * envelope * 6500.0) as i16; 2]
        })
        .collect()
}

fn open() -> alsa::Result<PCM> {
    let pcm = PCM::new("default", Direction::Playback, false)?;
    {
        let params = HwParams::any(&pcm)?;
        params.set_access(Access::RWInterleaved)?;
        params.set_format(Format::s16())?;
        params.set_channels(2)?;
        params.set_rate(RATE, ValueOr::Nearest)?;
        params.set_period_size_near(PERIOD as _, ValueOr::Nearest)?;
        params.set_buffer_size_near((PERIOD * 5) as _)?;
        pcm.hw_params(&params)?;
    }
    Ok(pcm)
}

/// Läuft, bis der Ton ausgeschaltet wird.
fn play(pcm: &PCM, rx: &mpsc::Receiver<Request>) -> alsa::Result<()> {
    let tone = tone();
    let io = pcm.io_i16()?;
    let mut position = tone.len();
    let mut period = [0i16; PERIOD * 2];
    loop {
        for request in rx.try_iter() {
            match request {
                Request::Enable(false) => return Ok(()),
                Request::Enable(true) => {}
                Request::Beep => position = 0,
            }
        }
        for sample in &mut period {
            *sample = tone.get(position).copied().unwrap_or(0);
            position = (position + 1).min(tone.len());
        }
        // blockiert im Takt der Soundkarte
        if let Err(error) = io.writei(&period) {
            pcm.try_recover(error, true)?;
        }
    }
}

impl Sound {
    /// Ohne Audiogerät bleibt alles wirkungslos.
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                if matches!(request, Request::Enable(true)) {
                    if let Err(error) = open().and_then(|pcm| play(&pcm, &rx)) {
                        eprintln!("Ton: {error}");
                    }
                }
            }
        });
        Self(tx)
    }

    pub fn enable(&self, on: bool) {
        let _ = self.0.send(Request::Enable(on));
    }

    pub fn beep(&self) {
        let _ = self.0.send(Request::Beep);
    }
}
