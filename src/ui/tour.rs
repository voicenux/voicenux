//! Tips on the first visit of a page: bubbles that point at things one after the other, like the
//! right click on an empty spot, which nothing on screen shows. Each page shows them once, when it
//! is on screen and no dialog is open. Settings can show them again. The last one ends in
//! confetti.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::OnceLock;

use rune::{Beat, Color, Cx, Easing, El, Sequence, Transition, col, el, row, text};

use super::theme::{Pal, motion, ty};
use super::widgets::{self, Kind};
use super::{Page, Ui};
use crate::i18n::{fill, t};

/// One bubble: the element it points at, by key, and what it says.
#[derive(Clone)]
pub struct Tip {
    pub at: &'static str,
    pub title: &'static str,
    pub text: &'static str,
}

pub struct Tour {
    pub page: Page,
    pub tips: Vec<Tip>,
    pub i: usize,
}

/// Confetti after the last tip: where it bursts from, and until when it shows on the poll clock.
pub struct Confetti {
    pub until: f64,
    pub from: (f32, f32),
}

/// Points at the first tile of the grid shown.
const FIRST: &str = "first-tile";

fn tips(page: Page) -> Vec<Tip> {
    match page {
        Page::Voices => vec![
            Tip { at: FIRST, title: t("Pick a voice"), text: t("Click a voice to use it.") },
            // The switches in the bottom bar, right after: that is where trying it goes on.
            Tip {
                at: "vn-switches",
                title: t("The switches"),
                text: t(
                    "Voice changer turns your new voice on and off. Hear myself plays it in your headphones. Background adds the sound of a voice, like rain or a campfire.",
                ),
            },
            Tip {
                at: "voice-scroll",
                title: t("Right-click an empty spot"),
                text: t(
                    "There you make folders and sort the voices. Drag voices to move them, Ctrl+click picks several.",
                ),
            },
            Tip {
                at: "detail-params",
                title: t("Make it yours"),
                text: t(
                    "Change the main settings here, or click Customize for all of them. What you change gets a blue frame.",
                ),
            },
        ],
        Page::Soundboard => vec![
            Tip {
                at: "find-sounds",
                title: t("Find sounds"),
                text: t("Search MyInstants for any sound and add it with one click."),
            },
            Tip {
                at: "sound-scroll",
                title: t("Right-click an empty spot"),
                text: t(
                    "There you make folders, add your own audio files, sort the sounds or pick all. Right-click a sound to edit it.",
                ),
            },
            Tip {
                at: FIRST,
                title: t("Drag to sort"),
                text: t("Drag a sound to another place, or onto a folder to put it in. Ctrl+click picks several."),
            },
            Tip {
                at: "sound-deck",
                title: t("Volume and play mode"),
                text: t(
                    "Sounds play into the Voicenux Microphone, so others hear them too. Here you set how loud they are, if you hear them yourself, and what a click does.",
                ),
            },
        ],
        _ => Vec::new(),
    }
}

/// Shows the tips of a page the first time it shows, after the welcome.
pub fn on_visit(s: &mut Ui, page: Page) {
    let c = s.st.config.borrow();
    if !c.onboarded
        || c.tours.iter().any(|p| p == page.id())
        || tips(page).is_empty()
        || !s.dialogs.is_empty()
        || s.app.headless
    {
        return;
    }
    drop(c);
    s.st.update(|c| c.tours.push(page.id().to_string()));
    s.tour = Some(Tour { page, tips: tips(page), i: 0 });
}

/// Shows the tips of `page` from tip `from` on, counted from 0, also when they were seen. For
/// screenshots: `voicenux --dialog tour:voices:2`.
pub fn show_from(s: &mut Ui, page: Page, from: usize) {
    let list = tips(page);
    if !list.is_empty() {
        s.tour = Some(Tour { page, i: from.min(list.len() - 1), tips: list });
    }
}

fn next(s: &mut Ui, from: (f32, f32)) {
    let Some(tour) = &mut s.tour else { return };
    if tour.i + 1 < tour.tips.len() {
        tour.i += 1;
    } else {
        s.tour = None;
        s.confetti = Some(Confetti { until: s.now + LIFE + 0.1, from });
    }
}

/// The wave around what a tip points at.
const WAVE: &[rune::Beat] = &[
    rune::Beat::new(0.0).scale(1.0).opacity(0.0),
    rune::Beat::new(0.25).scale(1.0).opacity(1.0).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(1.3).scale(1.04).opacity(0.0).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(1.8).scale(1.04).opacity(0.0),
];

/// The ring around what a tip points at and its bubble, each on top of the window, so each plays
/// its own exit when the tips end.
pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, tour: &Tour, size: (f32, f32)) -> Vec<El> {
    if tour.page != s.page {
        return Vec::new();
    }
    let Some(tip) = tour.tips.get(tour.i) else { return Vec::new() };
    let at = if tip.at == FIRST {
        match s.page {
            Page::Voices => s.st.voices_shown().first().map(|id| format!("voice-{id}")),
            _ => s.st.sounds_shown().first().map(|x| format!("sound-{}", x.id)),
        }
        .unwrap_or_default()
    } else {
        tip.at.to_string()
    };
    let Some([x, y, w, h]) = cx.window_layout(at.as_str()) else { return Vec::new() };
    // Only what shows: a long grid ends at the bar under the page.
    let h = h.min((size.1 - 76.0 - y).max(40.0));
    let last = tour.i + 1 >= tour.tips.len();
    let bw = 320.0;
    // Under what it points at, or over it when there is no room.
    let below = y + h + 190.0 < size.1;
    let bx = (x + w / 2.0 - bw / 2.0).clamp(10.0, size.0 - bw - 10.0);
    let by = if below { (y + h + 12.0).min(size.1 - 200.0) } else { (y - 180.0).max(10.0) };
    let ring = el()
        .key("tour-ring")
        .absolute(x - 6.0, y - 6.0)
        .size(w + 12.0, h + 12.0)
        .radius(22.0)
        .border(4.0, p.accent.alpha(0.25))
        .inert()
        .motion(motion::POP)
        .transition(Transition::scale(0.96))
        .transition_motion(motion::POP, motion::SNAP_EXIT)
        .child(el().key("line").absolute(2.0, 2.0).size(w + 8.0, h + 8.0).radius(20.0).border(2.0, p.accent))
        // A soft wave that keeps going out from what the tip is about.
        .child(
            el().key("wave")
                .absolute(0.0, 0.0)
                .size(w + 12.0, h + 12.0)
                .radius(22.0)
                .border(3.0, p.accent.alpha(0.5))
                .sequence(rune::Sequence::new(WAVE).repeating()),
        );
    let bubble = col()
        .key("tour-bubble")
        .role("dialog")
        .label(tip.title.to_string())
        .absolute(bx, by)
        .w(bw)
        .padding(16.0)
        .gap(8.0)
        .radius(18.0)
        .fill(p.popover)
        .border(1.0, p.accent.alpha(0.5))
        .shadow(10.0, 34.0, p.shadow)
        .motion(motion::POP)
        .child(
            col()
                .key(format!("tour-text-{}", tour.i))
                .w_full()
                .gap(8.0)
                .child(text(tip.title.to_string()).font(ty::HEADING).color(p.text))
                .child(text(tip.text.to_string()).font(ty::BODY).color(p.dim).wrap())
                .transition(Transition::blur_replace())
                .transition_motion(motion::SETTLE, motion::SNAP_EXIT),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .mt(4.0)
                .center_y()
                .child(
                    text(fill(t("{} of {}"), &[&(tour.i + 1).to_string(), &tour.tips.len().to_string()]))
                        .font(ty::SMALL)
                        .color(p.faint)
                        .grow(1.0),
                )
                .children((!last).then(|| {
                    widgets::button(p, "tour-skip", None, t("Skip"), Kind::Flat)
                        .h(32.0)
                        .on_press(|s: &mut Ui| s.tour = None)
                }))
                .child(
                    widgets::button(p, "tour-next", None, if last { t("Got it") } else { t("Next") }, Kind::Primary)
                        .h(32.0)
                        // The confetti bursts from the bubble.
                        .on_press(move |s: &mut Ui| next(s, (bx + bw / 2.0, by + 80.0))),
                ),
        )
        .transition(Transition::scale(0.9).combined(Transition::opacity()))
        .transition_motion(motion::POP, motion::SNAP_EXIT);
    vec![ring, bubble]
}

/// How long a bit of confetti flies, in seconds.
const LIFE: f64 = 2.6;

/// One bit of confetti: its size, its color and its way from where it bursts.
struct Bit {
    size: (f32, f32),
    color: usize,
    path: &'static [Beat],
}

/// The bits, the same each time: thrown up and out in a wide fan, then they fall, turn and fade.
/// Worked out once, as keyframes that Rune plays on its own.
fn bits() -> &'static [Bit] {
    static BITS: OnceLock<Vec<Bit>> = OnceLock::new();
    BITS.get_or_init(|| {
        let mut seed = 0x2545_f491_u32;
        let mut r = |lo: f32, hi: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            lo + (hi - lo) * (seed as f32 / u32::MAX as f32)
        };
        // A keyframe every 30th of a second, worked out in 4 steps each.
        const STEP: f32 = 1.0 / 30.0;
        const SUB: f32 = STEP / 4.0;
        (0..160)
            .map(|i| {
                let angle = -FRAC_PI_2 + r(-1.2, 1.2);
                let speed = r(380.0, 980.0);
                let (mut x, mut y) = (r(-30.0, 30.0), r(-10.0, 10.0));
                let (mut vx, mut vy) = (angle.cos() * speed, angle.sin() * speed);
                let mut turn = r(0.0, TAU);
                let spin = r(-9.0, 9.0);
                let size = (r(6.0, 11.0), r(3.0, 6.0));
                let n = (LIFE as f32 / STEP).round() as usize;
                let path: Vec<Beat> = (0..=n)
                    .map(|k| {
                        let at = k as f32 * STEP;
                        // Fades out in the last half second; a bit that turns over looks smaller.
                        let beat = Beat::new(at as f64)
                            .translate(x, y)
                            .rotate(turn)
                            .scale(0.55 + 0.45 * (turn * 0.9).cos().abs())
                            .opacity(((LIFE as f32 - at) / 0.5).clamp(0.0, 1.0))
                            .easing(Easing::LINEAR);
                        for _ in 0..4 {
                            vy += 1500.0 * SUB;
                            vx *= 1.0 - 1.2 * SUB;
                            x += vx * SUB;
                            y += vy * SUB;
                            turn += spin * SUB;
                        }
                        beat
                    })
                    .collect();
                Bit { size, color: i % 5, path: Box::leak(path.into_boxed_slice()) }
            })
            .collect()
    })
}

/// A burst of confetti after the last tip. It falls out of the window and goes.
pub fn confetti(p: &Pal, c: &Confetti) -> El {
    let colors: [Color; 5] =
        [p.grad[0], p.grad[2], super::theme::rgb(0xffc83d), super::theme::rgb(0xf45cc4), super::theme::rgb(0x3ccf8e)];
    let mut layer = el().key("vn-confetti").absolute(0.0, 0.0).w_full().h_full().inert().a11y_hidden();
    for (i, b) in bits().iter().enumerate() {
        layer = layer.child(
            el().key(format!("bit-{i}"))
                .absolute(c.from.0 - b.size.0 / 2.0, c.from.1 - b.size.1 / 2.0)
                .size(b.size.0, b.size.1)
                .radius(1.5)
                .fill(colors[b.color])
                .sequence(Sequence::new(b.path)),
        );
    }
    layer
}
