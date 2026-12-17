//! Colours and shapes, from the command bar design. Amber marks the one thing
//! to look at, as on the glow.

use gpui_kit::{Hsla, WindowAppearance, rgb};

pub const AMBER: u32 = 0xFFB400;

/// The colours of one appearance.
#[derive(Clone, Copy)]
pub struct Colors {
    pub face: u32,
    pub text: u32,
    pub soft: u32,
    pub line: u32,
    pub pick: u32,
    pub key: u32,
}

pub const LIGHT: Colors = Colors {
    face: 0xFFFFFF,
    text: 0x191A1A,
    soft: 0x595D5F,
    line: 0xE3E5E5,
    pick: 0xF0F1F1,
    key: 0xFFFFFF,
};

pub const DARK: Colors = Colors {
    face: 0x1C1D1E,
    text: 0xF3F4F4,
    soft: 0xADB1B3,
    line: 0x313435,
    pick: 0x2A2C2D,
    key: 0x242627,
};

/// Follows Windows.
pub fn colors(appearance: WindowAppearance) -> Colors {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => DARK,
        _ => LIGHT,
    }
}

pub fn hsla(color: u32) -> Hsla {
    rgb(color).into()
}

/// The app's mark, a ring around a dot, as RGBA pixels.
pub fn mark(side: u32) -> Vec<u8> {
    let size = side as f32;
    let middle = (size - 1.0) / 2.0;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for i in 0..side * side {
        let (x, y) = ((i % side) as f32 - middle, (i / side) as f32 - middle);
        let from_middle = x.hypot(y);
        // How far inside a shape this pixel is, so edges come out smooth.
        let inside = |edge: f32| (edge - from_middle + 0.5).clamp(0.0, 1.0);
        let ring = inside(size * 0.48) - inside(size * 0.33);
        let alpha = ring.max(inside(size * 0.16));
        pixels.extend([0xFF, 0xB4, 0x00, (alpha * 255.0) as u8]);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: u32) -> f32 {
        let channel = |shift: u32| {
            let c = ((color >> shift) & 0xFF) as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    /// Contrast as defined by the web accessibility guidelines.
    fn contrast(a: u32, b: u32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_text_is_easy_to_read() {
        for c in [LIGHT, DARK] {
            for back in [c.face, c.pick] {
                assert!(contrast(c.text, back) >= 7.0);
                assert!(contrast(c.soft, back) >= 4.5);
            }
        }
    }

    #[test]
    fn the_mark_is_clear_at_the_corners_and_solid_in_the_middle() {
        let pixels = mark(32);
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert_eq!(pixels[3], 0);
        assert_eq!(pixels[(16 * 32 + 16) * 4 + 3], 255);
    }
}
