//! Spielt eine Mitschrift (Zeilen "Sekunde I II") durch die Auswertung des Dienstes.
//! `cargo run --release --example replay < roh.txt`
//! Mitschriften sind Gesundheitsdaten: nicht ins Repository legen.
use std::io::BufRead;

use ecg_core::{live::Message, pipeline::Signal};

fn main() {
    let mut signal = Signal::new(false);
    let mut last = 0.0f32;
    let mut noise = false;
    let mut lost = false;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut fields = line.split_whitespace();
        let mut next = || fields.next().and_then(|f| f.parse::<f32>().ok());
        let (Some(t), Some(i), Some(ii)) = (next(), next(), next()) else { continue };
        if t - last > 1.0 {
            println!("{t:7.1} neue Verbindung");
            signal = Signal::new(false);
            lost = false;
        }
        last = t;
        let output = signal.push(&[(i as i16, ii as i16)]);
        if output.lost && !lost {
            println!("{t:7.1} Signal verloren");
        }
        lost |= output.lost;
        for message in output.messages {
            match message {
                Message::Rhythm(Some(r)) => println!("{t:7.1} Puls {:.0}  RMSSD {:.0}", r.bpm, r.rmssd_ms),
                Message::Noise(_) if !noise => println!("{t:7.1} Störung"),
                Message::Samples(_) if noise => println!("{t:7.1} sauber"),
                _ => {}
            }
            match message {
                Message::Noise(_) => noise = true,
                Message::Samples(_) => noise = false,
                _ => {}
            }
        }
    }
}
