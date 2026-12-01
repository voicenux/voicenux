//! First start: short pages that get the microphone and apps set up.

use rune::{Cx, El, col, el, row, text};

use super::dialogs::Dialog;
use super::theme::{Pal, motion, ty};
use super::widgets::{self, At, Item, Kind};
use super::{Ui, bottombar, pics};
use crate::i18n::t;

/// The pages of the welcome.
const PAGES: u32 = 5;

pub struct Welcome {
    /// The page shown, from 0.
    pub step: u32,
    /// Use the Voicenux Microphone as the default, set on the last page.
    pub default_mic: Option<bool>,
    /// The last step went back: the pages slide the other way.
    pub back: bool,
}

impl Welcome {
    pub fn new(step: u32) -> Welcome {
        Welcome { step: step.min(PAGES - 1), default_mic: None, back: false }
    }
}

/// The welcome went away: it does not come again.
pub fn closed(s: &mut Ui, w: Welcome) {
    let default = w.default_mic;
    s.st.update(|c| {
        c.onboarded = true;
        if let Some(d) = default {
            c.default_mic = d;
        }
    });
    // Now the tips of the page have their turn.
    let page = s.page;
    super::tour::on_visit(s, page);
}

fn welcome(s: &mut Ui) -> Option<&mut Welcome> {
    match s.dialogs.last_mut() {
        Some(Dialog::Welcome(w)) => Some(w),
        _ => None,
    }
}

fn page(p: &Pal, pic: El, title: &str, about: &str) -> El {
    col()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(pic)
        .child(text(title.to_string()).font(ty::BIG).color(p.text).wrap().align(rune::Align::Center))
        .child(text(about.to_string()).font(ty::BODY).color(p.dim).wrap().align(rune::Align::Center).max_w(420.0))
}

pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal, w: &Welcome, key: &str) -> El {
    let st = &s.st;
    let c = st.config.borrow().clone();
    let default_on = w.default_mic.unwrap_or(!c.onboarded || c.default_mic);
    let body = match w.step {
        0 => page(
            p,
            pics::logo(&s.pics, 112.0),
            t("Welcome to Voicenux"),
            t("Change your voice in real time: in Discord, games, streams and calls. Here is how to get going, it takes a minute."),
        ),
        1 => {
            let list = st.inputs.borrow().clone();
            let chosen = c.input.clone();
            let mut options: Vec<(Option<String>, String)> = vec![(None, t("System default").to_string())];
            for d in &list {
                options.push((Some(d.name.clone()), d.description.clone()));
            }
            let current = options.iter().find(|(n, _)| *n == chosen).map(|(_, l)| l.clone()).unwrap_or_default();
            page(p, s.pics.view("studio-microphone", 96.0), t("Your microphone"), t("Say something. The bar should move. If not, pick another microphone."))
                .child(widgets::dropdown(p, "welcome-mic", &current).mt(10.0).on_press(move |s: &mut Ui| {
                    let items = options
                        .iter()
                        .map(|(name, label)| {
                            let on = *name == chosen;
                            let name = name.clone();
                            Item::new("check", label.clone(), move |s, _| {
                                let pick = name.clone();
                                s.st.update(|c| c.input = pick);
                            })
                            .checked(on)
                        })
                        .collect();
                    let mut m = widgets::Menu::new(At::Below("welcome-mic".into()), items);
                    m.width = 360.0;
                    s.menu = Some(m);
                }))
                .child(el().mt(8.0).child(bottombar::level_meter(p, &s.meters.lit)))
        }
        2 => page(
            p,
            s.pics.view("headphone", 96.0),
            t("Use it in your apps"),
            t("Apps hear your new voice through the “Voicenux Microphone”. Make it the default, or pick it in each app."),
        )
        .child(
            row()
                .gap(12.0)
                .mt(10.0)
                .center_y()
                .child(text(t("Use as default microphone").to_string()).font(ty::HEADING).color(p.text))
                .child(widgets::switch(p, "welcome-default", default_on, t("Use as default microphone")).on_press(move |s: &mut Ui| {
                    if let Some(w) = welcome(s) {
                        w.default_mic = Some(!default_on);
                    }
                })),
        ),
        3 => page(
            p,
            s.pics.view("rocket", 96.0),
            t("Always ready"),
            t("Voicenux can start in the background when you log in. Then your voice works in every app right away."),
        )
        .child(
            row()
                .gap(12.0)
                .mt(10.0)
                .center_y()
                .child(text(t("Start with the computer").to_string()).font(ty::HEADING).color(p.text))
                .child(widgets::switch(p, "welcome-autostart", c.autostart, t("Start with the computer")).on_press(|s: &mut Ui| {
                    let on = !s.st.config.borrow().autostart;
                    crate::app::set_autostart(&s.st, on);
                })),
        ),
        _ => page(
            p,
            s.pics.view("sparkles", 96.0),
            t("Try a voice"),
            t("Click any voice and turn on Hear myself to hear it. Wear headphones, or your speakers feed back into the microphone."),
        ),
    };
    let step = w.step;
    let mut dots = row().gap(8.0).center_y();
    for i in 0..PAGES {
        dots = dots.child(
            el().h(8.0)
                .w(if i == step { 22.0 } else { 8.0 })
                .radius(4.0)
                .fill(if i == step { p.accent } else { p.line })
                .motion(motion::POP),
        );
    }
    let last = step + 1 >= PAGES;
    let back =
        widgets::button(p, "welcome-back", None, t("Back"), Kind::Normal).opacity(if step == 0 { 0.0 } else { 1.0 });
    let back = if step > 0 {
        back.on_press(|s: &mut Ui| {
            if let Some(w) = welcome(s) {
                w.step = w.step.saturating_sub(1);
                w.back = true;
            }
        })
    } else {
        back.disabled(true)
    };
    let next = widgets::button(p, "welcome-next", None, if last { t("Let’s go") } else { t("Next") }, Kind::Primary)
        .default_button()
        .on_press(|s: &mut Ui| {
            let Some(w) = welcome(s) else { return };
            if w.step + 1 >= PAGES {
                s.close_dialog();
            } else {
                w.step += 1;
                w.back = false;
            }
        });
    // The next page comes in from the side you go to, the old one leaves to the other side.
    let dir = if w.back { -1.0 } else { 1.0 };
    let content = col()
        .w_full()
        .child(
            el().w_full().h(400.0).clip_soft(0.0).child_exit(motion::step(dir)).child(
                el().key(format!("welcome-page-{step}"))
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h(400.0)
                    .px(36.0)
                    .center()
                    .child(body)
                    .transition(motion::step(dir))
                    .transition_motion(motion::GLIDE, motion::SNAP_EXIT),
            ),
        )
        .child(
            row()
                .w_full()
                .px(24.0)
                .pb(22.0)
                .center_y()
                .child(el().grow(1.0).child(back))
                .child(dots)
                .child(row().grow(1.0).justify_end().child(next)),
        );
    // A click next to it does not close it.
    widgets::dialog_frame(p, key, 560.0, 600.0, false, content, |s: &mut Ui| s.close_dialog())
}
