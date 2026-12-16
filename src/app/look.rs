//! Colours and shapes. Amber marks the one thing to look at, as on the glow.

use iced::border::Radius;
use iced::font::{Font, Weight};
use iced::widget::overlay::menu;
use iced::widget::{button, container, pick_list, scrollable, text_input};
use iced::{Background, Border, Color, Theme, theme};

pub const AMBER: Color = Color::from_rgb8(0xFF, 0xB4, 0x00);
/// The dark text of the glow's bubble.
pub const INK: Color = Color::from_rgb8(0x10, 0x18, 0x20);
pub const FONT: Font = Font::with_name("Segoe UI");
pub const STRONG: Font = Font {
    weight: Weight::Semibold,
    ..FONT
};

const ROUND: f32 = 10.0;

struct Colors {
    back: Color,
    raised: Color,
    line: Color,
    text: Color,
    quiet: Color,
}

const LIGHT: Colors = Colors {
    back: Color::from_rgb8(0xF3, 0xF5, 0xF7),
    raised: Color::WHITE,
    line: Color::from_rgb8(0x82, 0x8E, 0x99),
    text: INK,
    quiet: Color::from_rgb8(0x3E, 0x4A, 0x56),
};

const DARK: Colors = Colors {
    back: INK,
    raised: Color::from_rgb8(0x1C, 0x28, 0x33),
    line: Color::from_rgb8(0x6B, 0x7B, 0x89),
    text: Color::from_rgb8(0xF2, 0xF5, 0xF7),
    quiet: Color::from_rgb8(0xB4, 0xC0, 0xCA),
};

/// No theme is set, so this follows Windows.
fn colors(theme: &Theme) -> &'static Colors {
    if theme.extended_palette().is_dark {
        &DARK
    } else {
        &LIGHT
    }
}

fn border(color: Color, width: f32, radius: f32) -> Border {
    Border {
        color,
        width,
        radius: Radius::new(radius),
    }
}

pub fn window(theme: &Theme) -> theme::Style {
    theme::Style {
        background_color: colors(theme).back,
        text_color: colors(theme).text,
    }
}

pub fn quiet(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(colors(theme).quiet),
    }
}

/// The amber ring around the box to type in.
pub fn glow(_: &Theme) -> container::Style {
    container::Style {
        background: Some(AMBER.into()),
        border: border(AMBER, 0.0, ROUND + 4.0),
        ..Default::default()
    }
}

/// Shows where the keyboard is.
pub fn focus_ring(focused: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let color = if focused {
            colors(theme).text
        } else {
            Color::TRANSPARENT
        };
        container::Style {
            border: border(color, 2.0, ROUND + 4.0),
            ..Default::default()
        }
    }
}

/// The edge of the strip, which has no title bar to set it apart.
pub fn strip(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(colors(theme).back.into()),
        border: border(AMBER, 3.0, 0.0),
        ..Default::default()
    }
}

pub fn note(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(colors(theme).raised.into()),
        border: border(AMBER, 2.0, ROUND),
        ..Default::default()
    }
}

pub fn radio(on: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let c = colors(theme);
        container::Style {
            background: on.then_some(AMBER.into()),
            border: border(if on { c.text } else { c.line }, 2.0, 11.0),
            ..Default::default()
        }
    }
}

pub fn dot(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: border(color, 0.0, 10.0),
        ..Default::default()
    }
}

pub fn main_button(theme: &Theme, status: button::Status) -> button::Style {
    let c = colors(theme);
    let (back, text) = match status {
        button::Status::Active => (AMBER, INK),
        button::Status::Hovered => (Color::from_rgb8(0xFF, 0xC5, 0x3D), INK),
        button::Status::Pressed => (Color::from_rgb8(0xE5, 0xA0, 0x00), INK),
        button::Status::Disabled => (c.raised, c.quiet),
    };
    let line = if status == button::Status::Disabled {
        c.line
    } else {
        back
    };
    button::Style {
        background: Some(back.into()),
        text_color: text,
        border: border(line, 1.0, ROUND),
        ..Default::default()
    }
}

pub fn other_button(theme: &Theme, status: button::Status) -> button::Style {
    let c = colors(theme);
    let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(c.raised.into()),
        text_color: c.text,
        border: border(if lit { c.text } else { c.line }, 1.0, ROUND),
        ..Default::default()
    }
}

/// One of several answers, of which one is chosen.
pub fn option(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let c = colors(theme);
        let lit = on || status == button::Status::Hovered;
        button::Style {
            background: lit.then_some(c.raised.into()),
            text_color: c.text,
            border: border(if on { c.line } else { Color::TRANSPARENT }, 1.0, ROUND),
            ..Default::default()
        }
    }
}

pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let c = colors(theme);
    let active = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: c.raised.into(),
        border: border(
            if active { c.text } else { c.line },
            if active { 2.0 } else { 1.0 },
            ROUND,
        ),
        icon: c.quiet,
        placeholder: c.quiet,
        value: c.text,
        selection: AMBER.scale_alpha(0.45),
    }
}

pub fn picker(theme: &Theme, _: pick_list::Status) -> pick_list::Style {
    let c = colors(theme);
    pick_list::Style {
        text_color: c.text,
        placeholder_color: c.quiet,
        handle_color: c.text,
        background: c.raised.into(),
        border: border(c.line, 1.0, ROUND),
    }
}

pub fn menu(theme: &Theme) -> menu::Style {
    let c = colors(theme);
    menu::Style {
        background: c.raised.into(),
        border: border(c.line, 1.0, ROUND),
        text_color: c.text,
        selected_text_color: INK,
        selected_background: AMBER.into(),
        shadow: Default::default(),
    }
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let c = colors(theme);
    let mut style = scrollable::default(theme, status);
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.scroller.background = Background::Color(c.line);
        rail.scroller.border = border(c.line, 0.0, 5.0);
    }
    style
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

    /// Contrast as defined by the web accessibility guidelines.
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.relative_luminance(), b.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_text_is_easy_to_read() {
        for c in [&LIGHT, &DARK] {
            for back in [c.back, c.raised] {
                assert!(contrast(c.text, back) >= 7.0);
                assert!(contrast(c.quiet, back) >= 7.0);
                assert!(contrast(c.line, back) >= 3.0);
            }
        }
        assert!(contrast(INK, AMBER) >= 7.0);
    }

    #[test]
    fn the_mark_is_clear_at_the_corners_and_solid_in_the_middle() {
        let pixels = mark(32);
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert_eq!(pixels[3], 0);
        assert_eq!(pixels[(16 * 32 + 16) * 4 + 3], 255);
    }
}
