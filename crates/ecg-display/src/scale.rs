//! Die Oberfläche ist für 1280x800 gezeichnet. Andere Bildschirme werden proportional
//! skaliert, der Rest bleibt als Rand.
const WIDTH: f32 = 1280.0;
const HEIGHT: f32 = 800.0;

pub fn factor(width: u32, height: u32) -> f32 {
    if width == 0 || height == 0 {
        return 1.0;
    }
    (width as f32 / WIDTH).min(height as f32 / HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::factor;

    #[test]
    fn fits_the_design_into_the_screen() {
        assert_eq!(factor(1280, 800), 1.0);
        assert_eq!(factor(1920, 1200), 1.5);
        assert_eq!(factor(1920, 1080), 1.35);
        assert_eq!(factor(1024, 600), 0.75);
        assert_eq!(factor(0, 0), 1.0);
    }
}
