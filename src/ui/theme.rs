//! Colors and sizes. Colorful and Voicemod-like: deep blue, a blue to cyan gradient, glow and the
//! colors of the voice categories.

use rune::{Color, TextStyle};

/// `0xRRGGBB` in sRGB.
pub fn rgb(hex: u32) -> Color {
    rgba(hex, 1.0)
}

/// `0xRRGGBB` in sRGB, with alpha.
pub fn rgba(hex: u32, a: f32) -> Color {
    let ch = |s: u32| rune::color::srgb_decode(((hex >> s) & 0xff) as f32 / 255.0);
    Color { r: ch(16), g: ch(8), b: ch(0), a }
}

/// A color from CSS hex, like the colors of the categories.
pub fn css(hex: &str) -> Color {
    rune::color::hex(hex).unwrap_or(Color::WHITE)
}

#[derive(Clone, Copy, Debug)]
pub struct Pal {
    pub dark: bool,
    /// The window.
    pub bg: Color,
    /// Panels on the side, like the selected voice.
    pub panel: Color,
    /// Cards, chips, buttons at rest.
    pub card: Color,
    pub card_hover: Color,
    /// Lines between things and the rims of cards.
    pub line: Color,
    /// Wells: fields and tracks.
    pub well: Color,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub accent: Color,
    /// Text in the accent color, readable on the background.
    pub accent_text: Color,
    /// The gradient: deep blue, blue, cyan.
    pub grad: [Color; 3],
    pub glow: Color,
    pub danger: Color,
    pub good: Color,
    pub warn: Color,
    pub shadow: Color,
    /// Dialogs and popovers.
    pub popover: Color,
    /// The dim layer behind a dialog.
    pub scrim: Color,
    /// The soft light at the top of the window.
    pub ambient: [Color; 3],
}

impl Pal {
    pub fn new(dark: bool) -> Pal {
        let grad = [rgb(0x2563eb), rgb(0x3b82f6), rgb(0x22d3ee)];
        if dark {
            Pal {
                dark,
                bg: rgb(0x080a0f),
                panel: rgba(0xffffff, 0.028),
                card: rgba(0xffffff, 0.05),
                card_hover: rgba(0xffffff, 0.085),
                line: rgba(0xffffff, 0.07),
                well: rgba(0x000000, 0.3),
                text: rgb(0xeef2f8),
                dim: rgb(0x9aa5b8),
                faint: rgb(0x6c778a),
                accent: rgb(0x3b82f6),
                accent_text: rgb(0x7fb0ff),
                grad,
                glow: rgb(0x3b82f6),
                danger: rgb(0xff6b7a),
                good: rgb(0x57e3a0),
                warn: rgb(0xffbf3c),
                shadow: rgba(0x000000, 0.55),
                popover: rgb(0x161a23),
                scrim: rgba(0x000000, 0.5),
                ambient: [rgba(0x3b82f6, 0.26), rgba(0x22d3ee, 0.11), rgba(0x7c5cff, 0.14)],
            }
        } else {
            Pal {
                dark,
                bg: rgb(0xf1f4fa),
                panel: rgba(0xffffff, 0.55),
                card: rgba(0xffffff, 0.85),
                card_hover: rgb(0xffffff),
                line: rgba(0x000000, 0.08),
                well: rgba(0x000000, 0.05),
                text: rgb(0x161c28),
                dim: rgb(0x566175),
                faint: rgb(0x8a94a6),
                accent: rgb(0x3b82f6),
                accent_text: rgb(0x1d63d8),
                grad,
                glow: rgb(0x3b82f6),
                danger: rgb(0xd92d42),
                good: rgb(0x14975a),
                warn: rgb(0xb7791f),
                shadow: rgba(0x0a1e46, 0.18),
                popover: rgb(0xffffff),
                scrim: rgba(0x0a1020, 0.28),
                ambient: [rgba(0x3b82f6, 0.16), rgba(0x22d3ee, 0.1), rgba(0x7c5cff, 0.08)],
            }
        }
    }
}

/// The color of a voice category, or of a chip like Favorites.
pub fn cat_color(id: &str) -> Color {
    match id {
        "favorites" => css("#ffc83d"),
        "all" => css("#3b82f6"),
        id => css(crate::voice::category(id).color),
    }
}

/// Tooltips in the look of the menus: the dark card, a soft shadow, keys as keycaps. They fade
/// in and grow a little.
pub fn help_look(p: &Pal) -> rune::HelpLook {
    rune::HelpLook::system(p.dark)
        .fill(p.popover)
        .ink(p.text)
        .ring(1.0, p.line)
        .radius(9.0)
        .padding(10.0, 6.0)
        .font(TextStyle::new(12.5, 500.0))
        .gap(8.0)
        .fade(0.14, 0.08, 0.94)
        .shadows([rune::Shadow { y: 6.0, blur: 22.0, color: p.shadow, ..Default::default() }])
        .keycaps(p.accent.alpha(0.18), p.accent_text, ty::KEY, false)
}

pub mod ty {
    use super::TextStyle;
    pub const BODY: TextStyle = TextStyle::new(14.0, 400.0);
    pub const SMALL: TextStyle = TextStyle::new(12.5, 400.0);
    pub const CAPTION: TextStyle = TextStyle::new(11.5, 500.0);
    pub const LABEL: TextStyle = TextStyle::new(14.0, 600.0);
    pub const BUTTON: TextStyle = TextStyle::new(14.0, 700.0);
    pub const HEADING: TextStyle = TextStyle::new(15.0, 700.0);
    pub const TITLE: TextStyle = TextStyle::new(20.0, 800.0);
    pub const BIG: TextStyle = TextStyle::new(26.0, 800.0);
    pub const BRAND: TextStyle = TextStyle::new(19.0, 800.0);
    pub const KEY: TextStyle = TextStyle::new(10.5, 700.0);
    pub const NUMBER: TextStyle = TextStyle::new(13.0, 700.0).features("'tnum' 1");
}

/// Springs: pop for things that come in, snappy for small moves.
pub mod motion {
    pub use rune::tok::motion::*;
    use rune::{Curve, Easing, Effect, Spring, Transition, Vec2};

    /// Hover lights up fast and fades out slower, so the pointer leaves a soft trail.
    pub const HOVER_IN: Curve = Curve::Tween { duration: 0.12, easing: Easing::EASE_OUT };
    pub const HOVER_OUT: Curve = Curve::Tween { duration: 0.3, easing: Easing::EASE_OUT };
    /// A card rising under the pointer, with a little bounce.
    pub const LIFT: Spring = Spring::new(0.32, 0.25);
    /// The pictures in a folder jumping up, and its front tipping open: more bounce.
    pub const PEEK: Spring = Spring::new(0.36, 0.42);
    /// A press: in fast, and out with one pop past the resting size, about three quarters as
    /// far as it went in. One pop, not a wobble.
    pub const PRESS_IN: Curve = Curve::Tween { duration: 0.08, easing: Easing::EASE_OUT };
    pub const PRESS_OUT: Curve = Curve::Tween { duration: 0.4, easing: Easing::cubic(0.25, 3.2, 0.45, 1.0) };
    /// The wait between two cards of a grid coming in, and the longest wait.
    pub const STAGGER: f32 = 0.022;
    pub const STAGGER_MAX: f32 = 0.26;

    /// How long card `i` of a grid with `cols` columns waits: a wave from the top left.
    pub fn stagger(i: usize, cols: usize) -> f32 {
        let cols = cols.max(1);
        ((i / cols + i % cols) as f32 * STAGGER).min(STAGGER_MAX)
    }

    /// A page: the new one rises from `dir` (1 below, -1 above) while the old one fades out
    /// fast, so the two never show mixed.
    pub fn page(dir: f32) -> Transition {
        Transition {
            insertion: Effect { offset: Vec2::new(0.0, 22.0 * dir), opacity: 0.0, ..Effect::IDENTITY },
            removal: Effect {
                offset: Vec2::new(0.0, -10.0 * dir),
                opacity: 0.0,
                opacity_window: (0.55, 1.0),
                ..Effect::IDENTITY
            },
            ..Transition::opacity()
        }
    }

    /// A step of a dialog: in from the side `dir` points to, out to the other side, the old one
    /// gone before the new one shows much, so their texts never mix.
    pub fn step(dir: f32) -> Transition {
        Transition {
            insertion: Effect {
                offset: Vec2::new(60.0 * dir, 0.0),
                opacity: 0.0,
                opacity_window: (0.3, 1.0),
                ..Effect::IDENTITY
            },
            removal: Effect {
                offset: Vec2::new(-60.0 * dir, 0.0),
                opacity: 0.0,
                opacity_window: (0.5, 1.0),
                ..Effect::IDENTITY
            },
            ..Transition::opacity()
        }
    }

    /// A card of a grid: it rises a little and grows in.
    pub fn card() -> Transition {
        Transition::scale(0.9).combined(Transition::offset(0.0, 14.0))
    }

    /// A dialog or popover: it grows in and rises a little.
    pub fn pop_in(rise: f32) -> Transition {
        Transition::scale(0.94).combined(Transition::offset(0.0, rise))
    }
}
