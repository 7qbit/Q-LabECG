//! Kleiner PDF-Schreiber: Seiten aus Linien und Text, Standardschrift Helvetica.
use std::fmt::Write;

pub const MM: f32 = 72.0 / 25.4;

#[derive(Default)]
pub struct Canvas(String);

impl Canvas {
    pub fn stroke(&mut self, width_mm: f32, [r, g, b]: [f32; 3]) {
        let _ = writeln!(self.0, "{:.3} w {r} {g} {b} RG 1 j 1 J", width_mm * MM);
    }

    pub fn polyline(&mut self, points: impl IntoIterator<Item = (f32, f32)>) {
        let mut points = points.into_iter();
        let Some((x, y)) = points.next() else { return };
        let _ = writeln!(self.0, "{:.2} {:.2} m", x * MM, y * MM);
        for (x, y) in points {
            let _ = writeln!(self.0, "{:.2} {:.2} l", x * MM, y * MM);
        }
        self.0.push_str("S\n");
    }

    pub fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.polyline([from, to]);
    }

    /// Koordinaten in mm ab links unten, Größe in Punkt.
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, text: &str) {
        let font = if bold { "F2" } else { "F1" };
        let _ = write!(self.0, "BT /{font} {size} Tf 0 0 0 rg {:.2} {:.2} Td <", x * MM, y * MM);
        for c in text.chars() {
            // WinAnsi deckt Latin-1 ab; Gedankenstrich liegt dort bei 0x96
            let code = match c {
                '–' => 0x96,
                c => u8::try_from(u32::from(c)).unwrap_or(b'?'),
            };
            let _ = write!(self.0, "{code:02X}");
        }
        self.0.push_str("> Tj ET\n");
    }

    /// Eine zuvor angelegte, auf jeder Seite gleiche Zeichnung einsetzen.
    pub fn background(&mut self) {
        self.0.push_str("q /Bg Do Q\n");
    }
}

fn stream(dictionary: &str, content: &[u8]) -> Vec<u8> {
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(content, 6);
    let mut object = format!("<< {dictionary} /Filter /FlateDecode /Length {} >>\nstream\n", packed.len()).into_bytes();
    object.extend(packed);
    object.extend_from_slice(b"\nendstream");
    object
}

/// A4 quer. `background` wird nur einmal gespeichert.
pub fn document(background: &Canvas, pages: &[Canvas]) -> Vec<u8> {
    let (width, height) = (297.0 * MM, 210.0 * MM);
    let font = |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes();
    // 1 Katalog, 2 Seitenbaum, 3 und 4 Schriften, 5 Hintergrund, dann je Seite zwei
    let page_id = |n: usize| 6 + 2 * n;
    let kids: String = (0..pages.len()).map(|n| format!("{} 0 R ", page_id(n))).collect();
    let resources = "/Resources << /Font << /F1 3 0 R /F2 4 0 R >> /XObject << /Bg 5 0 R >> >>";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len()).into_bytes(),
        font("Helvetica"),
        font("Helvetica-Bold"),
        stream(&format!("/Type /XObject /Subtype /Form /BBox [0 0 {width:.2} {height:.2}]"), background.0.as_bytes()),
    ];
    for (n, page) in pages.iter().enumerate() {
        objects.push(
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width:.2} {height:.2}] {resources} /Contents {} 0 R >>", page_id(n) + 1)
                .into_bytes(),
        );
        objects.push(stream("", page.0.as_bytes()));
    }

    let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (n, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", n + 1).into_bytes());
        out.extend(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(table, "{offset:010} 00000 n ");
    }
    let _ = write!(table, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    out.extend(table.into_bytes());
    out
}
