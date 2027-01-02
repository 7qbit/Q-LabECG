//! Vorversuch: Reicht der Zero 2 W für 6 laufende Kurven mit Slint auf LinuxKMS?
use std::{cell::Cell, rc::Rc, time::Instant};

use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel};

slint::include_modules!();

const FS: f32 = 300.0;
const SECONDS: f32 = 5.0;
const WIDTH: usize = 1170;
const HEIGHT: usize = 112;

/// Künstliches Signal: kein EKG, nur vergleichbare Flankensteilheit.
fn sample(t: f32, lead: usize) -> f32 {
    let beat = (t % 0.8) - 0.4;
    let spike = (-(beat / 0.012).powi(2)).exp();
    let wave = 0.25 * (-((beat - 0.22) / 0.05).powi(2)).exp();
    (spike + wave) * (1.0 - 0.1 * lead as f32)
}

/// Min/Max je Bildspalte, damit schmale Spitzen beim Ausdünnen erhalten bleiben.
fn trace(now: f32, lead: usize) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(WIDTH as u32, HEIGHT as u32);
    let pixels = buffer.make_mut_slice();
    let per_column = (FS * SECONDS) as usize / WIDTH + 1;
    let color = Rgba8Pixel { r: 0x7d, g: 0xff, b: 0xa8, a: 0xff };
    let mut previous: Option<(usize, usize)> = None;
    for x in 0..WIDTH {
        let t0 = now + x as f32 * SECONDS / WIDTH as f32;
        let (lo, hi) = (0..per_column)
            .map(|n| sample(t0 + n as f32 / FS, lead))
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let row = |v: f32| (90.0 - v * 70.0).clamp(0.0, (HEIGHT - 2) as f32) as usize;
        let (mut top, mut bottom) = (row(hi), row(lo));
        let current = (top, bottom);
        // an die Nachbarspalte anschließen, sonst reißt die Linie an Flanken
        if let Some((prev_top, prev_bottom)) = previous {
            top = top.min(prev_bottom);
            bottom = bottom.max(prev_top);
        }
        previous = Some(current);
        for y in top..=bottom + 1 {
            pixels[y * WIDTH + x] = color;
        }
    }
    Image::from_rgba8_premultiplied(buffer)
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = Main::new()?;
    let traces = Rc::new(VecModel::from(vec![Image::default(); 6]));
    ui.set_traces(ModelRc::from(traces.clone()));

    let frames = Rc::new(Cell::new(0u32));
    let counter = frames.clone();
    ui.window()
        .set_rendering_notifier(move |state, _| {
            if matches!(state, slint::RenderingState::AfterRendering) {
                counter.set(counter.get() + 1);
            }
        })
        .expect("Renderer ohne Notifier");

    let weak = ui.as_weak();
    let start = Instant::now();
    let mut last = Instant::now();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, std::time::Duration::from_millis(33), move || {
        let Some(ui) = weak.upgrade() else { return };
        if !ui.get_paused() {
            let now = start.elapsed().as_secs_f32();
            for lead in 0..traces.row_count() {
                traces.set_row_data(lead, trace(now, lead));
            }
        }
        let elapsed = last.elapsed().as_secs_f32();
        if elapsed >= 2.0 {
            let size = ui.window().size();
            let line = format!("{}x{}  {:.1} Bilder/s", size.width, size.height, frames.take() as f32 / elapsed);
            println!("{line}");
            ui.set_status(line.into());
            last = Instant::now();
        }
    });
    ui.run()
}
