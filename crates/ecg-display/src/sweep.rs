//! Monitor-Sweep: Eine Schreibposition läuft über die Kacheln, dahinter eine Lücke.
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub const TILE_W: usize = 118;
pub const TILE_H: usize = 112;
pub const TILES: usize = 10;
pub const WIDTH: usize = TILE_W * TILES;
const GAP: usize = 20;
const TRACE: Rgba8Pixel = Rgba8Pixel { r: 0x7d, g: 0xff, b: 0xa8, a: 0xff };

pub struct Sweep {
    tiles: Vec<SharedPixelBuffer<Rgba8Pixel>>,
    dirty: [bool; TILES],
    x: usize,
    last_row: Option<usize>,
}

impl Sweep {
    pub fn new() -> Self {
        let tile = || SharedPixelBuffer::new(TILE_W as u32, TILE_H as u32);
        Self { tiles: (0..TILES).map(|_| tile()).collect(), dirty: [true; TILES], x: 0, last_row: None }
    }

    /// Zeichnet die nächste Spalte von `low` bis `high` (Pixel über der Mittellinie).
    pub fn push(&mut self, low: f32, high: f32) {
        let row = |v: f32| (TILE_H as f32 / 2.0 - v).clamp(1.0, (TILE_H - 2) as f32) as usize;
        let (mut top, mut bottom) = (row(high), row(low));
        // an die vorige Spalte anschließen, sonst reißt die Linie an steilen Flanken
        if let Some(previous) = self.last_row {
            top = top.min(previous);
            bottom = bottom.max(previous);
        }
        self.last_row = Some((row(high) + row(low)) / 2);
        self.clear((self.x + GAP) % WIDTH);
        let column = self.x % TILE_W;
        let pixels = self.tiles[self.x / TILE_W].make_mut_slice();
        for y in top..=bottom + 1 {
            pixels[y * TILE_W + column] = TRACE;
        }
        self.dirty[self.x / TILE_W] = true;
        self.x = (self.x + 1) % WIDTH;
    }

    fn clear(&mut self, x: usize) {
        let pixels = self.tiles[x / TILE_W].make_mut_slice();
        for y in 0..TILE_H {
            pixels[y * TILE_W + x % TILE_W] = Rgba8Pixel::default();
        }
        self.dirty[x / TILE_W] = true;
    }

    /// Geänderte Kacheln seit dem letzten Aufruf.
    pub fn take_dirty(&mut self) -> impl Iterator<Item = (usize, Image)> + '_ {
        let dirty = std::mem::replace(&mut self.dirty, [false; TILES]);
        let tiles = &self.tiles;
        (0..TILES)
            .filter(move |&t| dirty[t])
            .map(move |t| (t, Image::from_rgba8_premultiplied(tiles[t].clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_around_and_marks_only_touched_tiles() {
        let mut sweep = Sweep::new();
        sweep.take_dirty().count();
        sweep.push(-500.0, 500.0); // außerhalb: wird begrenzt
        assert_eq!(sweep.take_dirty().map(|(t, _)| t).collect::<Vec<_>>(), [0]);
        (0..WIDTH * 2).for_each(|_| sweep.push(0.0, 0.0));
        assert_eq!(sweep.take_dirty().count(), TILES);
    }
}
