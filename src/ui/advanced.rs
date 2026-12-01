//! Advanced settings, like the flags of a browser: a list of switches to search, for people who
//! want to set everything, and for experiments. Settings opens it from its last row. A new flag is
//! one more line in `FLAGS` and a field in `Config`.

use rune::{Cx, El, ScrollSpec, TextEdit, Tx, col, el, row, text};

use super::theme::{Pal, ty};
use super::widgets::{self, Kind};
use super::{Page, Ui, fold, icons};
use crate::config::Config;
use crate::i18n::{t, t_dyn};

/// One switch: what it is called and does, and the setting behind it.
pub struct Flag {
    pub title: &'static str,
    pub about: &'static str,
    get: fn(&Config) -> bool,
    set: fn(&mut Config, bool),
}

pub const FLAGS: &[Flag] = &[
    Flag {
        title: "Hear changes while you drag",
        about: "The voice follows its sliders right away. When off, it changes when you let go.",
        get: |c| c.live_sliders,
        set: |c, on| c.live_sliders = on,
    },
    Flag {
        title: "Mouse wheel moves sliders",
        about: "Turn the wheel over a slider to change it. While the page scrolls, it keeps scrolling.",
        get: |c| c.wheel_sliders,
        set: |c, on| c.wheel_sliders = on,
    },
    Flag {
        title: "Random voice button",
        about: "Random voice at the top of the voice page. Its arrow picks out of your favorites. Ctrl+R works without it.",
        get: |c| c.random_voice_button,
        set: |c, on| c.random_voice_button = on,
    },
    Flag {
        title: "Use EasyEffects",
        about: "Your EasyEffects microphone effects, like noise reduction, run before the voice, when EasyEffects works on the same microphone.",
        get: |c| c.easyeffects,
        set: |c, on| c.easyeffects = on,
    },
];

pub struct AdvancedUi {
    pub search: TextEdit,
}

impl Default for AdvancedUi {
    fn default() -> Self {
        AdvancedUi { search: TextEdit::new("") }
    }
}

pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal) -> El {
    let c = s.st.config.borrow().clone();
    let defaults = Config::default();
    let any_changed = FLAGS.iter().any(|f| (f.get)(&c) != (f.get)(&defaults));
    let words: Vec<String> = fold(&s.advanced.search.text).split_whitespace().map(String::from).collect();

    let back = widgets::button(p, "adv-back", Some("chevron-left"), t("Settings"), Kind::Normal)
        .on_press(|s: &mut Ui| s.goto(Page::Settings));
    let search = widgets::search_field(
        p,
        "adv-search",
        &s.advanced.search,
        t("Search advanced settings"),
        |s: &mut Ui| &mut s.advanced.search,
        |_s: &mut Ui, _tx: &mut Tx| {},
        |_s: &mut Ui, _tx: &mut Tx| {},
    );
    let mut reset = widgets::button(p, "adv-reset", Some("rotate-ccw"), t("Reset all"), Kind::Normal)
        .help(t("Puts every switch here back to how it came").to_string());
    if any_changed {
        reset = reset.on_press(|s: &mut Ui| {
            let defaults = Config::default();
            s.st.update(|c| {
                for flag in FLAGS {
                    (flag.set)(c, (flag.get)(&defaults));
                }
            });
        });
    } else {
        reset = reset.opacity(0.45).disabled(true);
    }
    let tools = row()
        .key("adv-tools")
        .h(64.0)
        .px(20.0)
        .gap(10.0)
        .center_y()
        .child(back)
        .child(search)
        .child(reset)
        .child(el().grow(1.0).h_full().window_drag());

    let mut rows = Vec::new();
    for (i, flag) in FLAGS.iter().enumerate() {
        // The search finds English and translated words alike.
        let hay = fold(&format!("{} {} {} {}", flag.title, flag.about, t_dyn(flag.title), t_dyn(flag.about)));
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        let on = (flag.get)(&c);
        let mut control = row().gap(10.0).center_y();
        // Changed ones stand out, like in the flags of a browser.
        if on != (flag.get)(&defaults) {
            control = control.child(
                el().h(22.0)
                    .px(8.0)
                    .radius(11.0)
                    .center()
                    .fill(p.accent.alpha(0.18))
                    .child(text(t("Changed").to_string()).font(ty::KEY).color(p.accent_text)),
            );
        }
        control = control.child(widgets::switch(p, format!("flag-{i}"), on, &t_dyn(flag.title)).on_press(
            move |s: &mut Ui| {
                let on = !(FLAGS[i].get)(&s.st.config.borrow());
                s.st.update(|c| (FLAGS[i].set)(c, on));
            },
        ));
        rows.push(widgets::setting(p, format!("flag-row-{i}"), None, &t_dyn(flag.title), &t_dyn(flag.about), control));
    }
    let list = if rows.is_empty() {
        col()
            .w_full()
            .py(50.0)
            .gap(8.0)
            .items_center()
            .child(icons::line("search", 40.0, p.faint))
            .child(text(t("No settings found").to_string()).font(ty::TITLE).color(p.text))
            .child(text(t("Try another word.").to_string()).font(ty::BODY).color(p.dim))
    } else {
        widgets::group(p, "adv-list", rows)
    };
    let body = col()
        .w_full()
        .max_w(760.0)
        .gap(14.0)
        .child(text(t("Advanced settings").to_string()).font(ty::BIG).color(p.text))
        .child(
            text(t("For tinkerers who want to set everything. Some are experiments and may change.").to_string())
                .font(ty::BODY)
                .color(p.dim)
                .wrap(),
        )
        .child(list);
    col().key("advanced-page").w_full().h_full().child(tools).child(
        col().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).px(24.0).pt(10.0).pb(36.0).items_center().child(body),
    )
}
