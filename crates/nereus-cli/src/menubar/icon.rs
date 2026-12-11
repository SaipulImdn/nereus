//! The menu bar icon, drawn in code so no image asset has to be shipped.
//!
//! The icon is a trident (after Nereus, the old man of the sea) rendered as a
//! macOS *template* image: black pixels with alpha, which macOS recolors for
//! light and dark menu bars automatically.

/// Icon size in pixels. Drawn at scale 2.0, so it is 18 points on screen.
pub(crate) const SIZE: u32 = 36;

/// Returns the icon as RGBA pixels, `SIZE` × `SIZE`.
pub(crate) fn trident_rgba() -> Vec<u8> {
    let size = SIZE as usize;
    let mut pixels = vec![0u8; size * size * 4];
    let mut fill = |x0: usize, y0: usize, x1: usize, y1: usize| {
        for y in y0..y1.min(size) {
            for x in x0..x1.min(size) {
                let i = (y * size + x) * 4;
                pixels[i + 3] = 255;
            }
        }
    };
    // Shaft.
    fill(16, 12, 20, 34);
    // Crossbar joining the prongs.
    fill(6, 16, 30, 20);
    // Outer prongs.
    fill(6, 6, 10, 20);
    fill(26, 6, 30, 20);
    // Centre prong.
    fill(16, 4, 20, 12);
    // Barbed tips: one pixel wider at the top of each prong.
    fill(4, 6, 12, 8);
    fill(24, 6, 32, 8);
    fill(14, 3, 22, 5);
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_expected_size_and_is_a_template() {
        let pixels = trident_rgba();
        assert_eq!(pixels.len(), (SIZE * SIZE * 4) as usize);
        // Template images use only black with alpha.
        assert!(
            pixels
                .chunks(4)
                .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
        );
        let opaque = pixels.chunks(4).filter(|p| p[3] == 255).count();
        assert!(opaque > 150 && opaque < 600, "{opaque}");
    }

    #[test]
    fn tray_icon_accepts_it() {
        tray_icon::Icon::from_rgba_with_scale(trident_rgba(), SIZE, SIZE, 2.0).unwrap();
    }
}
