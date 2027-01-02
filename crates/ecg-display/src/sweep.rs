//! Monitor-Sweep auf Millimeterpapier: Nur die Kacheln an der Schreibposition ändern sich.
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

pub const TILE_W: usize = 60;
pub const TILES: usize = 19;
pub const WIDTH: usize = TILE_W * TILES;
/// Pixel je Millimeter "Papier".
pub const PX_PER_MM: usize = 8;
pub const GAP: usize = 24;
const HALF_WIDTH: f32 = 1.1;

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

fn blend(under: Rgba8Pixel, over: Rgba8Pixel, amount: f32) -> Rgba8Pixel {
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) as u8;
    rgb(mix(under.r, over.r), mix(under.g, over.g), mix(under.b, over.b))
}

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
    last_y: Option<f32>,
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
        Self { height, palette, tiles, dirty: [true; TILES], x: 0, last_y: None }
    }

    /// Nächste Spalte von `low` bis `high` (Pixel über der Mittellinie), kantengeglättet.
    pub fn push(&mut self, low: f32, high: f32, color: Rgba8Pixel) {
        let middle = self.height as f32 / 2.0;
        let limit = self.height as f32 - 1.0;
        let y = |v: f32| (middle - v).clamp(1.0, limit - 1.0);
        let (mut top, mut bottom) = (y(high), y(low));
        // an die vorige Spalte anschließen, sonst reißt die Linie an steilen Flanken
        let centre = (top + bottom) / 2.0;
        if let Some(previous) = self.last_y {
            top = top.min(previous);
            bottom = bottom.max(previous);
        }
        self.last_y = Some(centre);
        let (top, bottom) = (top - HALF_WIDTH, bottom + HALF_WIDTH);
        self.restore((self.x + GAP) % WIDTH);
        let (x, height, palette) = (self.x, self.height, self.palette);
        let pixels = self.tiles[x / TILE_W].make_mut_slice();
        for row in top.max(0.0) as usize..(bottom.ceil() as usize).min(height) {
            let coverage = (bottom.min(row as f32 + 1.0) - top.max(row as f32)).clamp(0.0, 1.0);
            pixels[row * TILE_W + x % TILE_W] = blend(paper(x, row, height, &palette), color, coverage);
        }
        self.dirty[x / TILE_W] = true;
        self.x = (x + 1) % WIDTH;
    }

    /// Schreibposition: Spalte und Zeile der zuletzt gezeichneten Stelle.
    pub fn head(&self) -> (f32, f32) {
        let x = (self.x + WIDTH - 1) % WIDTH;
        (x as f32, self.last_y.unwrap_or(self.height as f32 / 2.0))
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
