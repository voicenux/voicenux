//! The bar at the bottom: mute, the level of the microphone, the three big switches and who is
//! listening.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rune::{Color, Cx, El, Live, col, el, row, text};

use super::theme::{Pal, ty};
use super::widgets::{self, At, Bouncy, Item};
use super::{Ui, icons, with_key};
use crate::i18n::{fill, t};

/// Segments of the level meter, and their width and gap.
const SEGMENTS: usize = 18;
const SEG_W: f32 = 5.0;
const SEG_GAP: f32 = 3.0;
const METER_H: f32 = 12.0;

/// The width of the lit part of the meter, for each level.
#[derive(Clone)]
pub struct Lit(pub Live<[f32; 4]>);

impl Default for Lit {
    fn default() -> Self {
        Lit(Live::new([0.0, 0.0, 0.0, METER_H]))
    }
}

/// Moves the meters, about 60 times a second while the window shows. Peaks fall off slowly,
/// like in the GTK version.
pub fn start_meters(src: Arc<crate::audio::Meters>, out: super::Meters, visible: Arc<AtomicBool>) {
    let lit = out.lit.clone();
    let _ = std::thread::Builder::new().name("meters".into()).spawn(move || {
        let mut levels = [0.0f32; 3];
        let mut last = std::time::Instant::now();
        loop {
            if !visible.load(Ordering::Relaxed) {
                // Still empties the peaks, so the first frame does not jump.
                src.input.take();
                src.output.take();
                src.sounds.take();
                std::thread::sleep(Duration::from_millis(200));
                last = std::time::Instant::now();
                continue;
            }
            std::thread::sleep(Duration::from_millis(16));
            let now = std::time::Instant::now();
            let dt = now.duration_since(last).as_secs_f32().min(0.1);
            last = now;
            let fall = (-dt / 0.22).exp();
            for (v, peak) in levels.iter_mut().zip([src.input.take(), src.output.take(), src.sounds.take()]) {
                let target = super::meter(peak);
                *v = if target > *v { target } else { target + (*v - target) * fall };
            }
            out.input.set(levels[0]);
            out.output.set(levels[1]);
            out.sounds.set(levels[2]);
            out.orb.set(1.0 + (levels[1].max(levels[0] * 0.6) * 0.09 * 100.0).round() / 100.0);
            let n = (levels[0] * SEGMENTS as f32).round();
            lit.0.set([0.0, 0.0, (n * (SEG_W + SEG_GAP) - SEG_GAP).max(0.0), METER_H]);
        }
    });
}

/// The meter: dim segments, and the lit ones in a box as wide as the level.
pub fn level_meter(p: &Pal, lit: &Lit) -> El {
    let width = SEGMENTS as f32 * (SEG_W + SEG_GAP) - SEG_GAP;
    let seg =
        |i: usize, c: Color| el().absolute(i as f32 * (SEG_W + SEG_GAP), 0.0).size(SEG_W, METER_H).radius(2.0).fill(c);
    let mut dim = el().size(width, METER_H);
    let mut on = el().absolute(0.0, 0.0).size(width, METER_H).clip_soft(0.0).live_rect(&lit.0);
    for i in 0..SEGMENTS {
        let pos = i as f32 / (SEGMENTS - 1) as f32;
        let c = if pos < 0.6 {
            super::theme::rgb(0x2ec27e)
        } else if pos < 0.85 {
            super::theme::rgb(0xf5c52f)
        } else {
            super::theme::rgb(0xe62a38)
        };
        dim = dim.child(seg(i, p.text.alpha(0.12)));
        on = on.child(seg(i, c));
    }
    el().key("vn-meter").size(width, METER_H).child(dim).child(on).a11y_hidden()
}

pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal, width: f32) -> El {
    let st = &s.st;
    let c = st.config.borrow();
    // In a narrow window the bar drops its texts, so the switches still fit in the middle.
    let narrow = width < 1060.0;
    let muted = st.muted.get();
    // Nobody hears you while a sound plays, when Settings say so: the icon shows it.
    let silent = muted || c.mute_for_sounds && s.playing.iter().any(|(.., paused)| !paused);

    let mute = el()
        .key("vn-mute")
        .role("switch")
        .label(t("Mute microphone").to_string())
        .checked(muted)
        .help(with_key(t("Mute microphone"), "M"))
        .focusable(true)
        .size(38.0, 38.0)
        .radius(19.0)
        .center()
        .fill(if muted { p.danger.alpha(0.16) } else { p.card })
        .border(1.0, if muted { p.danger.alpha(0.4) } else { p.line })
        .hover_fill(p.card_hover)
        .bouncy(0.92)
        .child(
            icons::line(if silent { "mic-off" } else { "mic" }, 17.0, if silent { p.danger } else { p.dim })
                .a11y_hidden(),
        )
        .on_press(|s: &mut Ui| s.st.set_muted(!s.st.muted.get()));
    let device = match st.active_input.borrow().clone() {
        Some(d) => d.description,
        None if st.error.borrow().is_some() => t("Audio engine stopped").to_string(),
        None => t("No microphone found").to_string(),
    };
    let mut meter_box = col().gap(5.0).child(level_meter(p, &s.meters.lit));
    if !narrow {
        meter_box = meter_box.child(text(device.clone()).font(ty::SMALL).color(p.dim).truncate().max_w(170.0));
    }
    let left = row().key("vn-bar-left").gap(10.0).center_y().help(device).child(mute).child(meter_box);

    let mid = row()
        .key("vn-switches")
        .gap(8.0)
        .center_y()
        .child(
            widgets::pill(
                p,
                "vn-voice-on",
                "mic",
                t("Voice changer"),
                c.voice_on,
                &with_key(t("Turn your voice changer on or off"), "T"),
            )
            .on_press(|s: &mut Ui| {
                let on = !s.st.config.borrow().voice_on;
                s.st.set_voice_on(on);
            }),
        )
        .child(
            widgets::pill(
                p,
                "vn-hear",
                "headphones",
                t("Hear myself"),
                c.hear_myself,
                &with_key(t("Hear your changed voice in your headphones"), "H"),
            )
            .on_press(|s: &mut Ui| {
                let on = !s.st.config.borrow().hear_myself;
                s.st.set_hear_myself(on);
            }),
        )
        .child(
            widgets::pill(
                p,
                "vn-background",
                "waves",
                t("Background"),
                c.background,
                &with_key(t("Play the background sounds of a voice"), "B"),
            )
            .on_press(|s: &mut Ui| {
                let on = !s.st.config.borrow().background;
                s.st.set_background(on);
            }),
        );

    let users = st.users.borrow().clone();
    let live_text = if users.is_empty() {
        t("Not used by any app").to_string()
    } else {
        fill(t("Live in {}"), &[&users.join(", ")])
    };
    let on = !users.is_empty();
    let mut live = row()
        .key("vn-live")
        .role("button")
        .label(live_text.clone())
        .help(live_text.clone())
        .focusable(true)
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(17.0)
        .hover_fill(p.card)
        .child(
            el().size(8.0, 8.0)
                .radius(4.0)
                .fill(if on { p.good } else { p.faint })
                .box_shadow(rune::Shadow {
                    blur: 8.0,
                    color: if on { p.good.alpha(0.7) } else { Color::TRANSPARENT },
                    ..Default::default()
                })
                .a11y_hidden(),
        );
    if on {
        live = live.fill(p.good.alpha(0.1));
    }
    if !narrow {
        live = live.child(
            text(live_text)
                .font(ty::LABEL)
                .color(if on { p.good } else { p.dim })
                .truncate()
                .max_w(220.0)
                .a11y_hidden(),
        );
    }
    let live = live.on_press(|s: &mut Ui| {
        let tips = vec![
            Item::new(
                "mic",
                t("In Discord, OBS, games or your browser, pick “Voicenux Microphone” as the microphone."),
                |_, _| {},
            ),
            Item::new(
                "settings",
                t("Or turn on “Use as default microphone” in Settings. Then every app gets your changed voice."),
                |s, _| s.goto(super::Page::Settings),
            ),
            Item::new(
                "headphones",
                t("Wear headphones when you use Hear myself, or your speakers feed back into the mic."),
                |_, _| {},
            ),
        ];
        let mut m = widgets::Menu::new(At::Below("vn-live".into()), tips);
        m.width = 380.0;
        s.menu = Some(m);
    });
    let right = row().key("vn-bar-right").gap(8.0).center_y().children(super::ai::download_pill(s, p)).child(live);

    row()
        .key("vn-bottombar")
        .w_full()
        .h(68.0)
        .px(18.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.line)
        .fill(if p.dark { Color::BLACK.alpha(0.18) } else { Color::WHITE.alpha(0.5) })
        .child(el().grow(1.0).child(left))
        .child(mid)
        .child(el().grow(1.0).justify_end().child(right))
}
