//! Settings. Every option lives here, nobody needs to edit a file.

use std::sync::{Arc, Mutex};

use rune::{Cx, El, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text};

use super::dialogs::{Confirm, Dialog};
use super::theme::{Pal, motion, ty};
use super::widgets::{self, At, Item, Kind};
use super::{Page, Ui, icons};
use crate::audio::Device;
use crate::dsp::blocks::{self, ParamSpec};
use crate::i18n::{fill, t, t_dyn};
use crate::shortcuts::{self, ACTIONS};
use crate::state::Change;

#[derive(Default)]
pub struct SettingsUi {
    /// What the AI engine takes on disk, counted on a thread: thousands of files.
    ai_size: Arc<Mutex<Option<u64>>>,
    ai_counting: std::cell::Cell<bool>,
}

/// How a setting with a slider is shown and typed.
#[derive(Clone, Copy)]
enum Unit {
    Db,
    Percent,
}

impl Unit {
    fn show(self, v: f32) -> String {
        match self {
            Unit::Db => format!("{:+.0} dB", v),
            Unit::Percent => format!("{:.0} %", v * 100.0),
        }
    }

    /// The number to start typing from.
    fn bare(self, v: f32) -> String {
        match self {
            Unit::Db => format!("{v:.1}").trim_end_matches(".0").to_string(),
            Unit::Percent => format!("{:.0}", v * 100.0),
        }
    }

    fn parse(self, text: &str) -> Option<f32> {
        match self {
            Unit::Db => super::typed_number(text, &["db"]).map(|v| v as f32),
            Unit::Percent => super::typed_number(text, &["%"]).map(|v| v as f32 / 100.0),
        }
    }
}

/// The width of a value while you type it, room for "+24 dB". Rows with a slider keep their value
/// this wide, so the slider does not move when the text grows, from "+9 dB" to "+10 dB".
pub const VALUE_W: f32 = 62.0;

fn typing_edit(s: &mut Ui) -> &mut TextEdit {
    &mut s.typing_edit
}

/// A value that looks like a label. A click opens it for typing: Enter or a click anywhere else
/// puts the value in, Escape keeps the old one.
pub fn value_field(
    s: &Ui,
    p: &Pal,
    key: &str,
    shown: String,
    start: String,
    parse: impl Fn(&str) -> Option<f32> + Clone + 'static,
    set: impl Fn(&mut Ui, f32) + Clone + 'static,
) -> El {
    if s.typing_key.as_deref() == Some(key) {
        let (p1, s1) = (parse.clone(), set.clone());
        let commit = move |s: &mut Ui| {
            if s.typing_key.take().is_some()
                && let Some(v) = p1(&s.typing_edit.text)
            {
                s1(s, v);
            }
        };
        let c2 = commit.clone();
        return row()
            .key(format!("{key}-typing"))
            .w(VALUE_W)
            .h(28.0)
            .px(8.0)
            .center_y()
            .radius(8.0)
            .fill(p.well)
            .border(1.0, p.accent)
            .child(
                widgets::input(p, &s.typing_edit, ty::NUMBER)
                    .key(format!("{key}-input"))
                    .single_line()
                    .label(shown.clone())
                    .color(p.text)
                    .w_full()
                    .on_edit(typing_edit)
                    .on_submit(move |s: &mut Ui, _tx: &mut Tx| commit(s))
                    .on_focus_change(move |s: &mut Ui, focused: bool, _tx: &mut Tx| {
                        if !focused {
                            c2(s);
                        }
                    })
                    .on_input_key(|s: &mut Ui, ev: &rune::KeyEvent, _tx: &mut Tx| {
                        if matches!(ev.key, rune::Key::Escape) {
                            s.typing_key = None;
                            return true;
                        }
                        false
                    }),
            );
    }
    let key_owned = key.to_string();
    el().key(format!("{key}-value"))
        .role("button")
        .label(shown.clone())
        .help(t("Click to type a value").to_string())
        .h(28.0)
        .min_w(56.0)
        .px(8.0)
        .center()
        .radius(8.0)
        .hover_fill(p.card_hover)
        .cursor(rune::Cursor::Text)
        .child(text(shown).font(ty::NUMBER).color(p.accent_text))
        .on_press(move |s: &mut Ui| {
            let mut e = TextEdit::new(start.clone());
            e.focused = true;
            e.set_selection(0, e.text.len());
            s.typing_edit = e;
            s.typing_key = Some(key_owned.clone());
        })
}

/// The value of a voice setting, as text. A click lets you type one.
pub fn value_label(
    s: &Ui,
    p: &Pal,
    key: &str,
    ps: &'static ParamSpec,
    value: f32,
    set: impl Fn(&mut Ui, f32) + Clone + 'static,
) -> El {
    let shown = t_dyn(&blocks::format_value(ps, value));
    let start = blocks::format_value(ps, value);
    value_field(s, p, key, shown, start, move |text| blocks::parse_value(ps, text), set)
}

/// A setting with a slider and its value, which a click lets you type. The slider holds at 0 dB,
/// or at 50 % and 100 %.
#[allow(clippy::too_many_arguments)]
fn scale_row(
    s: &Ui,
    p: &Pal,
    key: &str,
    title: &str,
    sub: &str,
    (min, max): (f32, f32),
    value: f32,
    unit: Unit,
    set: impl Fn(&mut Ui, f32) + Clone + 'static,
) -> El {
    let frac = s.slid(key, (value - min) / (max - min));
    let shown_value = min + frac * (max - min);
    let notches: Vec<f32> = match unit {
        Unit::Db => vec![0.0],
        Unit::Percent => vec![0.5, 1.0],
    }
    .into_iter()
    .filter(|n| *n >= min && *n <= max)
    .map(|n| (n - min) / (max - min))
    .collect();
    let step = match unit {
        Unit::Db => 1.0,
        Unit::Percent => 0.05,
    };
    let snap = move |v: f32| ((v / step).round() * step).clamp(min, max);
    let (set1, set2) = (set.clone(), set.clone());
    let slider = widgets::slider(
        p,
        format!("{key}-slider"),
        title,
        frac,
        &notches,
        move |s: &mut Ui, f: f32, _done: bool, _tx: &mut Tx| set1(s, snap(min + f * (max - min))),
    )
    .w(220.0)
    .on_wheel(move |s: &mut Ui, e: rune::WheelEvent, _tx: &mut Tx| {
        if !s.st.config.borrow().wheel_sliders || e.precise {
            return false;
        }
        let dir = widgets::wheel_dir(&e) * step;
        if dir == 0.0 {
            return false;
        }
        set2(s, snap(value + dir));
        true
    });
    let field = value_field(
        s,
        p,
        key,
        unit.show(shown_value),
        unit.bare(value),
        move |t| unit.parse(t).map(|v| v.clamp(min, max)),
        set,
    )
    .w(VALUE_W);
    widgets::setting(p, key.to_string(), None, title, sub, row().gap(8.0).center_y().child(slider).child(field))
}

fn switch_row(p: &Pal, key: &str, title: &str, sub: &str, on: bool, flip: impl Fn(&mut Ui) + 'static) -> El {
    widgets::setting(
        p,
        key.to_string(),
        None,
        title,
        sub,
        widgets::switch(p, format!("{key}-switch"), on, title).on_press(flip),
    )
}

/// A row that opens something, with an arrow.
fn link_row(
    p: &Pal,
    key: &str,
    title: &str,
    sub: &str,
    extra: Option<El>,
    open: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let mut r = row().gap(8.0).center_y();
    if let Some(e) = extra {
        r = r.child(e);
    }
    r = r.child(icons::line("chevron-right", 16.0, p.faint));
    widgets::setting(p, key.to_string(), None, title, sub, r)
        .role("button")
        .label(title.to_string())
        .focusable(true)
        .radius(12.0)
        .hover_fill(p.card)
        .on_press_tx(open)
}

/// A section: a Lucide icon, a title, a line about it and its rows in a card.
fn group(p: &Pal, key: &str, icon: &str, title: &str, about: &str, suffix: Option<El>, rows: Vec<El>) -> El {
    let mut texts = col().grow(1.0).min_w(0.0).gap(2.0).child(text(title.to_string()).font(ty::TITLE).color(p.text));
    if !about.is_empty() {
        texts = texts.child(text(about.to_string()).font(ty::BODY).color(p.dim).wrap());
    }
    let mut head =
        row().w_full().gap(12.0).items_start().child(icons::line(icon, 22.0, p.accent_text).mt(2.0)).child(texts);
    if let Some(s) = suffix {
        head = head.child(s);
    }
    col().key(format!("set-{key}")).w_full().gap(12.0).child(head).child(widgets::group(
        p,
        format!("set-{key}-rows"),
        rows,
    ))
}

/// A dropdown of devices, with "System default" on top.
fn device_row(s: &Ui, p: &Pal, inputs: bool) -> El {
    let st = &s.st;
    let list: Vec<Device> = if inputs { st.inputs.borrow().clone() } else { st.outputs.borrow().clone() };
    let active = if inputs { st.active_input.borrow().clone() } else { st.active_output.borrow().clone() };
    let chosen = if inputs { st.config.borrow().input.clone() } else { st.config.borrow().output.clone() };
    let default_label = match &active {
        Some(d) if chosen.is_none() => fill(t("System default ({})"), &[&d.description]),
        _ => t("System default").to_string(),
    };
    let mut options: Vec<(Option<String>, String)> = vec![(None, default_label)];
    for d in &list {
        options.push((Some(d.name.clone()), d.description.clone()));
    }
    // A chosen device that is unplugged right now stays in the list.
    if let Some(c) = &chosen
        && !list.iter().any(|d| &d.name == c)
    {
        options.push((Some(c.clone()), fill(t("{} (not connected)"), &[c])));
    }
    let current = options.iter().find(|(n, _)| *n == chosen).map(|(_, l)| l.clone()).unwrap_or_default();
    let key = if inputs { "set-mic-device" } else { "set-out-device" };
    let title = if inputs { t("Microphone") } else { t("Headphones") };
    let dd = widgets::dropdown(p, key, &current).on_press(move |s: &mut Ui| {
        let items = options
            .iter()
            .map(|(name, label)| {
                let on = *name == chosen;
                let name = name.clone();
                Item::choice(label.clone(), on, move |s, _| {
                    let pick = name.clone();
                    s.st.update(|c| if inputs { c.input = pick } else { c.output = pick });
                })
            })
            .collect();
        widgets::open_menu(s, At::Below(key.to_string()), items);
    });
    widgets::setting(p, format!("{key}-row"), None, title, "", dd)
}

/// "5.8 GB", with a comma where the language writes one.
fn gigabytes(bytes: u64) -> String {
    crate::i18n::decimals(format!("{:.1} GB", bytes as f64 / 1e9))
}

pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal) -> El {
    let st = &s.st;
    let c = st.config.borrow().clone();

    let mic = group(p, "mic", "mic", t("Microphone"), t("The real microphone you talk into."), None, {
        let mut rows = vec![
            device_row(s, p, true),
            scale_row(
                s,
                p,
                "set-gain",
                t("Microphone volume"),
                t("Raise it if your voice is too quiet."),
                (-12.0, 24.0),
                c.input_gain_db,
                Unit::Db,
                |s: &mut Ui, v: f32| s.st.update(|c| c.input_gain_db = v),
            ),
            switch_row(
                p,
                "set-denoise",
                t("Noise suppression"),
                t("Removes fans, keyboards and other noise around you."),
                c.noise_suppression,
                |s: &mut Ui| {
                    let on = !s.st.config.borrow().noise_suppression;
                    s.st.update(|c| c.noise_suppression = on);
                },
            ),
            switch_row(
                p,
                "set-gate",
                t("Noise gate"),
                t("Mutes the microphone while you are quiet."),
                c.gate,
                |s: &mut Ui| {
                    let on = !s.st.config.borrow().gate;
                    s.st.update(|c| c.gate = on);
                },
            ),
        ];
        if c.gate {
            rows.push(scale_row(
                s,
                p,
                "set-gate-db",
                t("Gate level"),
                t("Sounds below this level are muted."),
                (-80.0, -20.0),
                c.gate_db,
                Unit::Db,
                |s: &mut Ui, v: f32| s.st.update(|c| c.gate_db = v),
            ));
        }
        rows
    });

    let users = st.users.borrow().clone();
    let virt = group(
        p,
        "virt",
        "mic-vocal",
        t("Voicenux Microphone"),
        t("Apps hear your new voice through this microphone. Pick it in Discord, OBS or your game."),
        None,
        vec![
            switch_row(
                p,
                "set-default-mic",
                t("Use as default microphone"),
                t("The easiest way: every app that uses the default microphone gets your new voice."),
                c.default_mic,
                |s: &mut Ui| {
                    let on = !s.st.config.borrow().default_mic;
                    s.st.update(|c| c.default_mic = on);
                },
            ),
            scale_row(
                s,
                p,
                "set-mic-volume",
                t("Volume"),
                t("How loud apps hear you."),
                (-24.0, 12.0),
                c.mic_volume_db,
                Unit::Db,
                |s: &mut Ui, v: f32| s.st.update(|c| c.mic_volume_db = v),
            ),
            switch_row(
                p,
                "set-mute-sounds",
                t("Mute my microphone while a sound plays"),
                t("Others hear only the sound then, not your voice or the noise around you. Pause it to talk."),
                c.mute_for_sounds,
                |s: &mut Ui| {
                    let on = !s.st.config.borrow().mute_for_sounds;
                    s.st.update(|c| c.mute_for_sounds = on);
                },
            ),
            widgets::setting(
                p,
                "set-users",
                None,
                t("Used by"),
                "",
                text(if users.is_empty() { t("No app right now").to_string() } else { users.join(", ") })
                    .font(ty::BODY)
                    .color(p.dim)
                    .max_w(300.0)
                    .truncate(),
            ),
            link_row(
                p,
                "set-discord",
                t("Sounds in Discord"),
                t("If your friends do not hear the soundboard"),
                None,
                |s: &mut Ui, _| s.open_dialog(Dialog::Discord),
            ),
        ],
    );

    let hear = group(
        p,
        "hear",
        "headphones",
        t("Hear myself"),
        t("Where you hear your own changed voice and the soundboard."),
        None,
        {
            let mut rows = vec![
                device_row(s, p, false),
                scale_row(
                    s,
                    p,
                    "set-monitor",
                    t("Volume"),
                    t("Only for you, apps do not hear this."),
                    (0.0, 1.5),
                    c.monitor_volume,
                    Unit::Percent,
                    |s: &mut Ui, v: f32| s.st.update(|c| c.monitor_volume = v),
                ),
                switch_row(
                    p,
                    "set-cues",
                    t("Switch sounds"),
                    t(
                        "A short sound when you turn something on or off, or a shortcut changes your voice. Only you hear it.",
                    ),
                    c.switch_sounds,
                    |s: &mut Ui| {
                        let on = !s.st.config.borrow().switch_sounds;
                        s.st.update(|c| c.switch_sounds = on);
                    },
                ),
            ];
            if c.switch_sounds {
                let mut cue = scale_row(
                    s,
                    p,
                    "set-cue-volume",
                    t("Volume of the switch sounds"),
                    t("Only for you, apps do not hear this."),
                    (0.0, 1.0),
                    c.switch_volume,
                    Unit::Percent,
                    |s: &mut Ui, v: f32| s.st.update(|c| c.switch_volume = v),
                );
                cue = cue.child(
                    widgets::button(p, "set-cue-test", None, t("Test"), Kind::Normal)
                        .h(32.0)
                        .help(t("Plays a switch sound at this volume").to_string())
                        .on_press(|s: &mut Ui| s.st.play_cue(true)),
                );
                rows.push(cue);
            }
            rows
        },
    );

    let k = st.keys.borrow();
    let mut key_rows = Vec::new();
    if k.unavailable {
        key_rows.push(widgets::setting(
            p,
            "set-no-portal",
            None,
            t("Your desktop has no global shortcuts"),
            t("Add a shortcut in your desktop's keyboard settings that runs a command like “voicenux toggle” or “voicenux voice robot”."),
            el(),
        ));
    } else {
        for (id, desc, _) in ACTIONS {
            let bound = k.bound.get(*id).cloned().filter(|s| !s.is_empty());
            key_rows.push(widgets::setting(
                p,
                format!("set-key-{id}"),
                None,
                &t_dyn(desc),
                "",
                match bound {
                    Some(b) => widgets::keycaps(p, &b),
                    None => text(t("Not set").to_string()).font(ty::SMALL).color(p.faint),
                },
            ));
        }
    }
    key_rows.push(link_row(
        p,
        "set-in-app",
        t("Keys in the app"),
        t("Ctrl+F searches, Ctrl+T turns the voice changer on or off, and more."),
        Some(widgets::keycap(p, "F1")),
        |s: &mut Ui, _| s.open_dialog(Dialog::Help),
    ));
    let setup = (!k.unavailable).then(|| {
        widgets::button(
            p,
            "set-shortcuts",
            Some("keyboard"),
            if k.bound.is_empty() { t("Set up shortcuts") } else { t("Change shortcuts") },
            Kind::Primary,
        )
        .on_press(|s: &mut Ui| shortcuts::configure(&s.st, &s.st.keys))
    });
    drop(k);
    let keys = group(
        p,
        "keys",
        "keyboard",
        t("Shortcuts"),
        t("Work everywhere, even in games. Your desktop asks once to confirm the keys."),
        setup,
        key_rows,
    );

    let apis = api_group(s, p, &c);

    let perf = group(
        p,
        "perf",
        "zap",
        t("Performance"),
        "",
        None,
        vec![switch_row(
            p,
            "set-low-latency",
            t("Low latency"),
            t("Less delay between talking and hearing yourself. Pitch effects sound a little rougher."),
            c.low_latency,
            |s: &mut Ui| {
                let on = !s.st.config.borrow().low_latency;
                s.st.update(|c| c.low_latency = on);
            },
        )],
    );

    let ai = ai_group(s, p, &c);
    let speech = speech_group(p);

    let tray = st.tray.get();
    let mut tray_row = switch_row(
        p,
        "set-tray",
        t("Keep running when closed"),
        if tray {
            t("Voicenux stays in the tray, so your voice keeps working after you close the window.")
        } else {
            t("Needs a tray icon area. On GNOME, install the AppIndicator extension.")
        },
        c.close_to_tray,
        |s: &mut Ui| {
            if s.st.tray.get() {
                let on = !s.st.config.borrow().close_to_tray;
                s.st.update(|c| c.close_to_tray = on);
            }
        },
    );
    let mut mono_row = switch_row(
        p,
        "set-mono",
        t("Simple tray icon"),
        t("A plain icon in the color of your panel, instead of the blue logo."),
        c.tray_plain,
        |s: &mut Ui| {
            if s.st.tray.get() {
                let on = !s.st.config.borrow().tray_plain;
                s.st.update(|c| c.tray_plain = on);
            }
        },
    );
    if !tray {
        tray_row = tray_row.opacity(0.55);
        mono_row = mono_row.opacity(0.55);
    }
    // Appearance as buttons side by side, all choices in sight.
    let mut looks =
        row().key("set-looks").role("radiogroup").focus_group().padding(3.0).gap(2.0).radius(12.0).fill(p.well);
    for (name, icon, label) in
        [("system", "monitor", t("System")), ("light", "sun", t("Light")), ("dark", "moon", t("Dark"))]
    {
        let on = c.appearance == name;
        let mut b = row()
            .key(format!("look-{name}"))
            .role("radio")
            .label(label.to_string())
            .checked(on)
            .focusable(true)
            .h(34.0)
            .px(12.0)
            .gap(6.0)
            .center_y()
            .radius(9.0)
            .child(icons::line(icon, 15.0, if on { rune::Color::WHITE } else { p.dim }))
            .child(text(label.to_string()).font(ty::LABEL).color(if on { rune::Color::WHITE } else { p.text }));
        b = if on {
            b.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p))
        } else {
            b.hover_fill(p.card_hover)
        };
        looks = looks.child(b.on_press(move |s: &mut Ui| s.st.update(|c| c.appearance = name.to_string())));
    }
    let app = group(
        p,
        "app",
        "settings",
        t("App"),
        "",
        None,
        vec![
            switch_row(
                p,
                "set-autostart",
                t("Start with the computer"),
                t("Starts in the background, without a window."),
                c.autostart,
                |s: &mut Ui| {
                    let on = !s.st.config.borrow().autostart;
                    crate::app::set_autostart(&s.st, on);
                },
            ),
            tray_row,
            mono_row,
            widgets::setting(p, "set-appearance", None, t("Appearance"), "", looks),
            switch_row(
                p,
                "set-coffee",
                t("Show the coffee button"),
                t("At the bottom of the sidebar, to support Voicenux on Ko-fi."),
                c.coffee,
                |s: &mut Ui| {
                    let on = !s.st.config.borrow().coffee;
                    s.st.update(|c| c.coffee = on);
                },
            ),
            link_row(p, "set-welcome", t("Show the welcome again"), "", None, |s: &mut Ui, _| {
                s.open_dialog(Dialog::Welcome(super::onboarding::Welcome::new(0)))
            }),
            link_row(
                p,
                "set-tips",
                t("Show the tips again"),
                t("They show when you open a page"),
                None,
                |s: &mut Ui, _| {
                    s.st.update(|c| c.tours.clear());
                    s.toast(t("The tips show again on each page"));
                },
            ),
            link_row(p, "set-about", t("About Voicenux"), "", None, |s: &mut Ui, _| s.open_dialog(Dialog::About)),
        ],
    );
    let backup = group(
        p,
        "backup",
        "archive",
        t("Backup"),
        t("Your voices, sounds and settings in one file. For a backup, or for another computer."),
        None,
        vec![
            link_row(
                p,
                "set-backup-save",
                t("Save a backup"),
                t("You pick what goes in it."),
                None,
                |s: &mut Ui, _| super::backup::open_save(s),
            ),
            link_row(
                p,
                "set-backup-load",
                t("Load a backup"),
                t("You pick what of it to take."),
                None,
                |_s: &mut Ui, tx: &mut Tx| super::backup::pick(tx),
            ),
        ],
    );
    let more = group(
        p,
        "more",
        "sliders-horizontal",
        t("Advanced"),
        "",
        None,
        vec![link_row(
            p,
            "set-advanced",
            t("Advanced settings"),
            t("For tinkerers: everything else you can set, and experiments."),
            None,
            |s: &mut Ui, _| s.goto(Page::Advanced),
        )],
    );

    let mut body = col().w_full().max_w(780.0).gap(30.0);
    // The groups come in one after the other when the page opens.
    for (i, g) in [mic, virt, hear, keys, apis, perf, ai, speech, app, backup, more].into_iter().enumerate() {
        body = body.child(
            g.transition(Transition::offset(0.0, 18.0).combined(Transition::opacity()))
                .transition_motion(motion::GLIDE, motion::SNAP_EXIT)
                .enter_delay((i as f32 * 0.04).min(0.2)),
        );
    }
    col()
        .key("settings-page")
        .w_full()
        .h_full()
        .child(
            row()
                .key("set-tools")
                .h(64.0)
                .px(24.0)
                .center_y()
                .child(text(t("Settings").to_string()).font(ty::TITLE).color(p.text))
                .child(el().grow(1.0).h_full().window_drag()),
        )
        .child(
            col()
                .key("settings-scroll")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(16.0)
                .px(24.0)
                .pt(6.0)
                .pb(36.0)
                .items_center()
                .child(body),
        )
}

/// Other apps on this computer, like a Stream Deck plugin, may control Voicenux. See `src/api.rs`.
fn api_group(s: &Ui, p: &Pal, c: &crate::config::Config) -> El {
    let status = s.st.api.borrow().clone();
    let mut rows = vec![switch_row(
        p,
        "set-api",
        t("Let other apps control Voicenux"),
        t("Only apps on this computer. Web pages can not use it."),
        c.api,
        |s: &mut Ui| {
            let on = !s.st.config.borrow().api;
            s.st.update(|c| c.api = on);
        },
    )];
    if c.api {
        rows.push(switch_row(
            p,
            "set-api-ask",
            t("Only apps you allow"),
            t("Voicenux asks the first time an app wants to control it."),
            c.api_ask,
            |s: &mut Ui| {
                let on = !s.st.config.borrow().api_ask;
                s.st.update(|c| c.api_ask = on);
            },
        ));
        if c.api_ask {
            let sub = match c.api_apps.len() {
                0 => t("None yet").to_string(),
                n => fill(t("Apps: {}"), &[&n.to_string()]),
            };
            rows.push(widgets::setting(p, "set-api-apps", None, t("Allowed apps"), &sub, el()));
            for (i, app) in c.api_apps.iter().enumerate() {
                let key = app.key.clone();
                rows.push(
                    widgets::setting(
                        p,
                        format!("set-api-app-{i}"),
                        Some("plug"),
                        &app.name,
                        &app.key,
                        widgets::icon_button(p, format!("set-api-take-{i}"), "trash-2", t("Take back")).on_press(
                            move |s: &mut Ui| {
                                let key = key.clone();
                                s.st.update(|c| c.api_apps.retain(|a| a.key != key));
                            },
                        ),
                    )
                    .pl(28.0),
                );
            }
        }
    }
    if status.running || status.error.is_some() {
        let address = format!("ws://127.0.0.1:{0}   http://127.0.0.1:{0}/api", crate::api::PORT);
        rows.push(match &status.error {
            Some(e) => widgets::setting(
                p,
                "set-api-status",
                None,
                t("Could not start"),
                &fill(t("Port {} is taken, maybe by another Voicenux. {}"), &[&crate::api::PORT.to_string(), e]),
                el(),
            ),
            None => widgets::setting(
                p,
                "set-api-status",
                None,
                t("Address"),
                &address,
                row()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(match status.clients {
                            0 => t("No app connected").to_string(),
                            n => fill(t("Apps connected: {}"), &[&n.to_string()]),
                        })
                        .font(ty::SMALL)
                        .color(p.dim),
                    )
                    .child(widgets::icon_button(p, "set-api-copy", "copy", t("Copy")).on_press_tx(
                        |s: &mut Ui, tx: &mut Tx| {
                            tx.copy(format!("ws://127.0.0.1:{}", crate::api::PORT));
                            s.toast(t("Copied"));
                        },
                    )),
            ),
        });
    }
    rows.push(link_row(
        p,
        "set-api-docs",
        t("For plugin makers"),
        t("All actions and events, on GitHub."),
        None,
        |_s: &mut Ui, tx: &mut Tx| {
            let _ = tx.open_url("https://github.com/voicenux/voicenux/blob/main/API.md");
        },
    ));
    group(
        p,
        "api",
        "plug",
        t("Other apps"),
        t("Stream Deck plugins, for example for OpenDeck, and scripts can use your voices and sounds."),
        None,
        rows,
    )
}

/// AI voices: on the processor or not, what the engine takes on disk, and a button to remove it.
fn ai_group(s: &Ui, p: &Pal, c: &crate::config::Config) -> El {
    let cpu = switch_row(
        p,
        "set-ai-cpu",
        t("Run on the processor"),
        t(
            "For computers without a graphics card from NVIDIA, or from AMD since the RX 6000. Takes much of the processor and adds about half a second of delay.",
        ),
        c.ai_cpu,
        |s: &mut Ui| {
            let on = !s.st.config.borrow().ai_cpu;
            crate::ai::set_cpu(on);
            s.st.update(|c| c.ai_cpu = on);
            // The voices turn usable or gray, and the engine may need another build.
            s.st.notify(Change::Voices);
        },
    );
    // Anything there counts for removing, also a build for the other setting.
    let there = crate::ai::dir().join("ready").exists();
    let sub = if !crate::ai::usable() {
        t("This computer has no graphics card the AI voices can use. Turn on Run on the processor above.").to_string()
    } else if !there {
        t("Not installed. It comes with the first AI voice you pick.").to_string()
    } else {
        let size = *s.settings.ai_size.lock().unwrap_or_else(|e| e.into_inner());
        match size {
            Some(n) => fill(t("Installed, it takes {} on disk."), &[&gigabytes(n)]),
            None => {
                if !s.settings.ai_counting.replace(true) {
                    let out = s.settings.ai_size.clone();
                    std::thread::spawn(move || {
                        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(crate::ai::install::size());
                        crate::exec::wake();
                    });
                }
                t("Installed").to_string()
            }
        }
    };
    let remove = there.then(|| {
        widgets::button(p, "set-ai-remove", None, t("Remove"), Kind::Danger).h(32.0).on_press(|s: &mut Ui| {
            s.open_dialog(Dialog::Confirm(Confirm {
                title: t("Remove the AI engine?").to_string(),
                text: t("All AI voices go with it. They download again when you pick one.").to_string(),
                yes: t("Remove").to_string(),
                run: std::rc::Rc::new(|s: &mut Ui| {
                    // The voice in use goes back to a normal one, so nothing falls silent.
                    let current = s.st.current();
                    if crate::ai::model_of(&current.block_values()).is_some() {
                        s.st.set_voice("baby");
                    }
                    if let Err(e) = crate::ai::install::remove() {
                        log::warn!("remove AI: {e}");
                    }
                    *s.settings.ai_size.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    s.settings.ai_counting.set(false);
                    s.st.notify(Change::Voices);
                }),
            }))
        })
    });
    let engine = widgets::setting(p, "set-ai-engine", None, t("AI engine"), &sub, remove.unwrap_or_else(el));
    group(
        p,
        "ai",
        "sparkles",
        t("AI voices"),
        t("Character voices made by AI, like SpongeBob or Darth Vader."),
        None,
        vec![cpu, engine],
    )
}

/// The speech recognition: whether it is there, how far its download is, and buttons to download or
/// remove it.
fn speech_group(p: &Pal) -> El {
    let size = format!("{} MB", crate::speech::size() / 1_000_000);
    let progress = crate::speech::progress();
    let ready = progress.is_none() && crate::speech::ready();
    let sub = match progress {
        Some(f) => fill(t("Downloading, {} done"), &[&format!("{} %", (f * 100.0).round())]),
        None if ready => fill(t("Downloaded, it takes {} on disk."), &[&size]),
        None => fill(t("Not downloaded yet. It comes the first time you use it, {}."), &[&size]),
    };
    let control = match progress {
        Some(f) => el()
            .w(120.0)
            .h(6.0)
            .radius(3.0)
            .fill(p.well)
            .child(el().w_frac(f as f32).h_full().radius(3.0).fill(p.accent)),
        None if ready => {
            widgets::button(p, "set-speech-remove", None, t("Remove"), Kind::Danger).h(32.0).on_press(|s: &mut Ui| {
                s.open_dialog(Dialog::Confirm(Confirm {
                    title: t("Remove the speech recognition?").to_string(),
                    text: t("It downloads again the first time you use it.").to_string(),
                    yes: t("Remove").to_string(),
                    run: std::rc::Rc::new(|_s: &mut Ui| {
                        if let Err(e) = crate::speech::remove() {
                            log::warn!("remove speech recognition: {e}");
                        }
                    }),
                }))
            })
        }
        None => widgets::button(p, "set-speech-get", Some("download"), t("Download"), Kind::Primary)
            .h(32.0)
            .on_press(|_s: &mut Ui| crate::speech::prepare()),
    };
    group(
        p,
        "speech",
        "mic-vocal",
        t("Speech recognition"),
        t(
            "Hears what you say, to find sounds in Find sounds and for apps like the Stream Deck plugin. It runs on your computer, nothing you say goes online.",
        ),
        None,
        vec![widgets::setting(p, "set-speech", None, t("Whisper by OpenAI"), &sub, control)],
    )
}
