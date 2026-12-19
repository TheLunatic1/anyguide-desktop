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
    pub good: u32,
    pub bad: u32,
}

pub const LIGHT: Colors = Colors {
    face: 0xFFFFFF,
    text: 0x191A1A,
    soft: 0x595D5F,
    line: 0xE3E5E5,
    pick: 0xF0F1F1,
    key: 0xFFFFFF,
    good: 0x1B6E3C,
    bad: 0xB3261E,
};

pub const DARK: Colors = Colors {
    face: 0x1C1D1E,
    text: 0xF3F4F4,
    soft: 0xADB1B3,
    line: 0x313435,
    pick: 0x2A2C2D,
    key: 0x242627,
    good: 0x7FD69B,
    bad: 0xFF9A8F,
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
                for text in [c.soft, c.good, c.bad] {
                    assert!(contrast(text, back) >= 4.5);
                }
            }
        }
    }
}
