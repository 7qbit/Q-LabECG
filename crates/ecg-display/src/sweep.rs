//! Monitor-Sweep auf Millimeterpapier: Nur die Kacheln an der Schreibposition ändern sich.
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub const TILE_W: usize = 60;
pub const TILES: usize = 19;
pub const WIDTH: usize = TILE_W * TILES;
/// Pixel je Millimeter "Papier".
pub const PX_PER_MM: usize = 8;
const GAP: usize = 24;

const fn rgb(r: u8, g: u8, b: u8) -> Rgba8Pixel {
    Rgba8Pixel { r, g, b, a: 255 }
}

/// Farben von Kurve und Papier.
#[derive(Clone, Copy)]
pub struct Palette {
    pub signal: Rgba8Pixel,
    pub no_signal: Rgba8Pixel,
    paper: Rgba8Pixel,
    minor: Rgba8Pixel,
    major: Rgba8Pixel,
}

pub const DARK: Palette = Palette {
    signal: rgb(0x7d, 0xff, 0xa8),
    no_signal: rgb(0x4d, 0x9b, 0xff),
    paper: rgb(0x17, 0x17, 0x1c),
    minor: rgb(0x22, 0x21, 0x29),
    major: rgb(0x38, 0x36, 0x42),
};

pub const LIGHT: Palette = Palette {
    signal: rgb(0x14, 0x14, 0x18),
    no_signal: rgb(0x1f, 0x6f, 0xeb),
    paper: rgb(0xff, 0xfc, 0xfa),
    minor: rgb(0xf7, 0xdd, 0xdd),
    major: rgb(0xe8, 0xa3, 0xa3),
};

/// Hintergrund: 1-mm-Raster, jede fünfte Linie kräftiger, waagrecht ab der Mittellinie.
fn paper(x: usize, y: usize, height: usize, palette: &Palette) -> Rgba8Pixel {
    let dy = y.abs_diff(height / 2);
    if x % (5 * PX_PER_MM) == 0 || dy % (5 * PX_PER_MM) == 0 {
        palette.major
    } else if x % PX_PER_MM == 0 || dy % PX_PER_MM == 0 {
        palette.minor
    } else {
        palette.paper
    }
}

pub struct Sweep {
    height: usize,
    pub palette: Palette,
    tiles: Vec<SharedPixelBuffer<Rgba8Pixel>>,
    dirty: [bool; TILES],
    x: usize,
    last_row: Option<usize>,
}

impl Sweep {
    pub fn new(height: usize, palette: Palette) -> Self {
        let tiles = (0..TILES)
            .map(|t| {
                let mut buffer = SharedPixelBuffer::new(TILE_W as u32, height as u32);
                for (n, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
                    *pixel = paper(t * TILE_W + n % TILE_W, n / TILE_W, height, &palette);
                }
                buffer
            })
            .collect();
        Self { height, palette, tiles, dirty: [true; TILES], x: 0, last_row: None }
    }

    /// Nächste Spalte von `low` bis `high` (Pixel über der Mittellinie).
    pub fn push(&mut self, low: f32, high: f32, color: Rgba8Pixel) {
        let middle = self.height as f32 / 2.0;
        let limit = (self.height - 2) as f32;
        let row = |v: f32| (middle - v).clamp(1.0, limit) as usize;
        let (mut top, mut bottom) = (row(high), row(low));
        // an die vorige Spalte anschließen, sonst reißt die Linie an steilen Flanken
        if let Some(previous) = self.last_row {
            top = top.min(previous);
            bottom = bottom.max(previous);
        }
        self.last_row = Some((row(high) + row(low)) / 2);
        self.restore((self.x + GAP) % WIDTH);
        let column = self.x % TILE_W;
        let pixels = self.tiles[self.x / TILE_W].make_mut_slice();
        for y in top..=bottom + 1 {
            pixels[y * TILE_W + column] = color;
        }
        self.dirty[self.x / TILE_W] = true;
        self.x = (self.x + 1) % WIDTH;
    }

    fn restore(&mut self, x: usize) {
        let (height, palette) = (self.height, self.palette);
        let pixels = self.tiles[x / TILE_W].make_mut_slice();
        for y in 0..height {
            pixels[y * TILE_W + x % TILE_W] = paper(x, y, height, &palette);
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
        let mut sweep = Sweep::new(112, DARK);
        sweep.take_dirty().count();
        sweep.push(-500.0, 500.0, DARK.signal); // außerhalb: wird begrenzt
        assert_eq!(sweep.take_dirty().map(|(t, _)| t).collect::<Vec<_>>(), [0]);
        (0..WIDTH * 2 + 1).for_each(|_| sweep.push(0.0, 0.0, DARK.no_signal));
        assert_eq!(sweep.take_dirty().count(), TILES);
    }
}
