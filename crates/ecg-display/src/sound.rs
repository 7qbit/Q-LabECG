//! Kurzer Monitorton je Schlag über ALSA (HDMI).
use std::{f32::consts::TAU, sync::mpsc};

use alsa::{
    pcm::{Access, Format, HwParams, PCM},
    Direction, ValueOr,
};

const RATE: u32 = 48_000;
const PERIOD: usize = 960; // 20 ms

/// 70 ms, 880 Hz, weich ein- und ausgeblendet gegen Knacken.
fn tone() -> Vec<i16> {
    let len = RATE as usize * 70 / 1000;
    (0..len)
        .flat_map(|n| {
            let fade = (n.min(len - n) as f32 / 240.0).min(1.0);
            let v = (TAU * 880.0 * n as f32 / RATE as f32).sin() * fade * 9000.0;
            [v as i16; 2]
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
        params.set_buffer_size_near((PERIOD * 4) as _)?;
        pcm.hw_params(&params)?;
    }
    Ok(pcm)
}

/// Liefert den Auslöser. Ohne Audiogerät bleibt er wirkungslos.
pub fn start() -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let tone = tone();
        // Nur während eines Tons geöffnet: kein Dauerbetrieb, keine CPU-Last in der Stille
        while rx.recv().is_ok() {
            let played = open().and_then(|pcm| {
                pcm.io_i16()?.writei(&tone)?;
                pcm.drain()
            });
            if let Err(error) = played {
                eprintln!("Ton: {error}");
            }
            while rx.try_recv().is_ok() {}
        }
    });
    tx
}
