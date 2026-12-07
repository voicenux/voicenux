//! Building blocks in the Voicenux look: glass cards, gradient buttons with glow, switches,
//! sliders, the search field, key caps, menus, dialogs and notes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::rc::Rc;

use rune::{Color, Cx, Drag, El, Key, Phase, Shadow, TextEdit, Transition, Tx, col, el, row, text, text_input};

use super::theme::{Pal, motion, ty};
use super::{Toast, Ui, icons};
use crate::i18n::t;

/// The gradient of buttons that are on: deep blue, blue, cyan.
pub fn grad(p: &Pal) -> [(f32, Color); 3] {
    [(0.0, p.grad[0]), (0.5, p.grad[1]), (1.0, p.grad[2])]
}

/// Left to right, a little up, like the CSS of the GTK version (120°).
pub const GRAD_ANGLE: f32 = PI * 2.0 / 3.0;

/// A glass card: a soft fill, a thin rim and a sheen at the top. Its children go down.
pub fn glass(p: &Pal, radius: f32) -> El {
    glass_on(col(), p, radius)
}

/// A glass card whose children go side by side.
pub fn glass_row(p: &Pal, radius: f32) -> El {
    glass_on(row(), p, radius)
}

fn glass_on(e: El, p: &Pal, radius: f32) -> El {
    e.fill(p.card)
        .radius(radius)
        .border(1.0, p.line)
        .gradient(Color::WHITE.alpha(if p.dark { 0.035 } else { 0.25 }), Color::TRANSPARENT)
}

/// A soft glow around something that is on.
pub fn glow(e: El, p: &Pal, strength: f32) -> El {
    e.box_shadow(Shadow { y: 4.0, blur: 18.0, color: p.glow.alpha(0.45 * strength), ..Shadow::default() }).box_shadow(
        Shadow { y: 0.0, blur: 2.0, spread: 0.0, color: p.grad[2].alpha(0.25 * strength), ..Shadow::default() },
    )
}

/// How much each card has grown under the pointer, by key. Live values on springs: hovering
/// does not build the view again.
#[derive(Default)]
pub struct Lifts(RefCell<HashMap<String, rune::Live<f32>>>, RefCell<HashMap<String, rune::Live<[f32; 4]>>>);

impl Lifts {
    /// Card `key` grows to `k`, as a folder does while a tile is held over it.
    pub fn set(&self, key: &str, k: f32) {
        self.get(key).set(k);
    }

    /// Card `key` shrinks for a moment and bounces back, as a folder that takes something.
    pub fn gulp(&self, key: &str) {
        self.get(key).pulse(0.9, 1.035, std::time::Duration::from_millis(110));
    }

    /// A box that springs to where it is set, starting at `at`.
    pub fn rect(&self, key: &str, at: [f32; 4]) -> rune::Live<[f32; 4]> {
        self.1.borrow_mut().entry(key.to_string()).or_insert_with(|| rune::Live::new(at)).clone()
    }

    fn get(&self, key: &str) -> rune::Live<f32> {
        self.0.borrow_mut().entry(key.to_string()).or_insert_with(|| rune::Live::new(1.0)).clone()
    }

    /// Every other card goes back to its size, also one that went away while it was hovered.
    fn rest_except(&self, key: &str) {
        let pic = format!("{key}/pic");
        for (k, l) in self.0.borrow().iter() {
            if *k != key && *k != pic {
                l.set(1.0);
            }
        }
    }
}

/// A card grows a little under the pointer, and its picture `pic` (a key inside it) a little
/// more, with a soft bounce. Growing keeps the pointer on it, where rising would not.
pub fn lift(lifts: &Lifts, key: &str, card: El) -> El {
    lift_with(lifts, key, card, |_, _| false)
}

/// [`lift`], and `also` runs on hover too. When it says true, the view is built again.
pub fn lift_with(lifts: &Lifts, key: &str, card: El, also: impl Fn(&mut Ui, bool) -> bool + 'static) -> El {
    let me = lifts.get(key);
    let pic = lifts.get(&format!("{key}/pic"));
    let (me2, pic2, key) = (me.clone(), pic.clone(), key.to_string());
    card.live_scale(me.smooth(motion::LIFT)).on_hover_change(move |s: &mut Ui, on: bool, tx: &mut Tx| {
        if on {
            s.lifts.rest_except(&key);
        }
        me2.set(if on { 1.035 } else { 1.0 });
        pic2.set(if on { 1.08 } else { 1.0 });
        if !also(s, on) {
            tx.live_only();
        }
    })
}

/// The picture of a card that [`lift`] grows.
pub fn lift_pic(lifts: &Lifts, key: &str, pic: El) -> El {
    pic.live_scale(lifts.get(&format!("{key}/pic")).smooth(motion::LIFT))
}

/// A press that bounces: the element shrinks to `scale` while held and springs back past its
/// size when let go. Put it where `.on_press` is.
pub trait Bouncy {
    fn bouncy(self, scale: f32) -> Self;
}

impl Bouncy for El {
    fn bouncy(self, scale: f32) -> El {
        self.press_scale(scale)
            .press_motion(motion::PRESS_IN, motion::PRESS_OUT)
            .motion_intent(rune::MotionIntent::OVERSHOOT)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A raised button.
    Normal,
    /// The gradient with glow.
    Primary,
    /// Red, for removing things.
    Danger,
    /// No frame until hovered.
    Flat,
}

/// A button with an optional Lucide icon. Add `.on_press(..)` to it.
pub fn button(p: &Pal, key: impl Into<String>, icon: Option<&str>, label: &str, kind: Kind) -> El {
    let fg = match kind {
        Kind::Primary => Color::WHITE,
        Kind::Danger => p.danger,
        _ => p.text,
    };
    let mut b = row()
        .key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(38.0)
        .px(if label.is_empty() { 10.0 } else { 15.0 })
        .gap(8.0)
        .center()
        .radius(12.0)
        .bouncy(0.95)
        .motion(motion::SNAP);
    b = match kind {
        Kind::Primary => {
            glow(b.fill(p.accent).linear_gradient(GRAD_ANGLE, grad(p)), p, 0.8).hover(Color::WHITE.alpha(0.1))
        }
        Kind::Danger => b.fill(p.danger.alpha(0.12)).border(1.0, p.danger.alpha(0.25)).hover(p.danger.alpha(0.1)),
        Kind::Normal => b.fill(p.card).border(1.0, p.line).hover_fill(p.card_hover),
        Kind::Flat => b.hover_fill(p.card),
    };
    if let Some(i) = icon {
        b = b.child(icons::line(i, 16.0, fg).a11y_hidden());
    }
    if !label.is_empty() {
        b = b.child(text(label.to_string()).font(ty::BUTTON).color(fg).a11y_hidden());
    }
    b
}

/// A round button with only an icon, and its tip.
pub fn icon_button(p: &Pal, key: impl Into<String>, icon: &str, tip: &str) -> El {
    el().key(key.into())
        .role("button")
        .label(tip.to_string())
        .help(tip.to_string())
        .focusable(true)
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .hover_fill(p.card_hover)
        .bouncy(0.9)
        .child(icons::line(icon, 17.0, p.dim).a11y_hidden())
}

/// A big switch like Voice changer: the gradient with glow when on.
pub fn pill(p: &Pal, key: impl Into<String>, icon: &str, label: &str, on: bool, tip: &str) -> El {
    let fg = if on { Color::WHITE } else { p.text };
    let b = row()
        .key(key.into())
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .help(tip.to_string())
        .focusable(true)
        .h(40.0)
        .px(16.0)
        .gap(8.0)
        .center()
        .radius(20.0)
        .bouncy(0.93)
        .motion(motion::POP)
        .child(icons::line(icon, 16.0, fg).a11y_hidden())
        .child(text(label.to_string()).font(ty::BUTTON).color(fg).a11y_hidden());
    if on {
        glow(b.fill(p.accent).linear_gradient(GRAD_ANGLE, grad(p)), p, 1.0).hover(Color::WHITE.alpha(0.08))
    } else {
        b.fill(p.card).border(1.0, p.line).hover_fill(p.card_hover)
    }
}

/// A chip of the category filter, with a dot in its color. The color of the chip that is on
/// glides over to the next one.
pub fn chip(p: &Pal, key: impl Into<String>, label: &str, color: Color, on: bool, lead: Option<&str>) -> El {
    let fg = if on { Color::WHITE } else { p.text };
    let mut c = row()
        .key(key.into())
        .role("radio")
        .checked(on)
        .label(label.to_string())
        .focusable(true)
        .h(34.0)
        .px(14.0)
        .gap(7.0)
        .center()
        .radius(17.0)
        .bouncy(0.93)
        .motion(motion::POP);
    if on {
        // Painted first, so the labels it passes stay on top while it glides.
        c = c.paint_order(-1).child(
            el().key("pill")
                .matched("chip-pill")
                .matched_in_place()
                .matched_motion(motion::MORPH)
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(17.0)
                .fill(color)
                .linear_gradient(GRAD_ANGLE, [(0.0, color), (1.0, color.mix(Color::WHITE, 0.25))])
                .box_shadow(Shadow { y: 3.0, blur: 14.0, color: color.alpha(0.45), ..Shadow::default() })
                .a11y_hidden(),
        );
    } else {
        c = c.fill(p.card).border(1.0, p.line).hover_fill(p.card_hover);
    }
    c = match lead {
        Some(i) => c.child(icons::line(i, 13.0, if on { Color::WHITE } else { color }).key("dot").a11y_hidden()),
        None => c.child(
            el().key("dot").size(8.0, 8.0).radius(4.0).fill(if on { Color::WHITE } else { color }).a11y_hidden(),
        ),
    };
    c.child(text(label.to_string()).key("label").font(ty::LABEL).color(fg).a11y_hidden())
}

/// An on and off switch. Add `.on_press(..)`.
pub fn switch(p: &Pal, key: impl Into<String>, on: bool, label: &str) -> El {
    let knob = el()
        .key("knob")
        .size(20.0, 20.0)
        .radius(10.0)
        .fill(Color::WHITE)
        .shadow(1.0, 3.0, Color::BLACK.alpha(0.3))
        .absolute(if on { 22.0 } else { 3.0 }, 3.0)
        .a11y_hidden();
    let track = el()
        .key(key.into())
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .size(45.0, 26.0)
        .radius(13.0)
        .bouncy(0.9)
        .motion(motion::POP)
        .child(knob);
    if on { track.fill(p.accent).linear_gradient(GRAD_ANGLE, grad(p)) } else { track.fill(p.well).border(1.0, p.line) }
}

/// A slider from 0 to 1 in the look of the app: the gradient fills it up to the knob. `notches`
/// mark places it holds at. `on_change` gets the new place and whether the drag ended.
pub fn slider(
    p: &Pal,
    key: impl Into<String>,
    label: &str,
    frac: f32,
    notches: &[f32],
    on_change: impl Fn(&mut Ui, f32, bool, &mut Tx) + 'static,
) -> El {
    let frac = frac.clamp(0.0, 1.0);
    let key: String = key.into();
    let on_change = Rc::new(on_change);
    let knob = el()
        .key("knob")
        .size(20.0, 20.0)
        .radius(10.0)
        .fill(Color::WHITE)
        .shadow(1.0, 4.0, Color::BLACK.alpha(0.35))
        .pin(None, Some(-7.0), Some(-10.0), None)
        .a11y_hidden();
    let halo = el()
        .key("halo")
        .size(34.0, 34.0)
        .radius(17.0)
        .fill(p.accent.alpha(0.22))
        .pin(None, Some(-14.0), Some(-17.0), None)
        .group_opacity(0.0, 1.0)
        .inert()
        .a11y_hidden();
    let fill = el()
        .key("fill")
        .w_frac(frac)
        .h_full()
        .radius(3.0)
        .fill(p.accent)
        .linear_gradient(PI / 2.0, [(0.0, p.grad[0]), (1.0, p.grad[1].mix(p.grad[2], 0.4))])
        .child(halo)
        .child(knob);
    // Notches go first and end where the knob does, so the knob hides the one it sits on.
    let mut track = el().key("track").w_full().h(6.0).radius(3.0).fill(p.well);
    for n in notches {
        track = track.child(
            el().absolute(0.0, 9.0)
                .w_frac(n.clamp(0.0, 1.0))
                .h(4.0)
                .child(el().pin(None, Some(0.0), Some(-0.5), None).size(1.0, 4.0).fill(p.faint).a11y_hidden())
                .a11y_hidden(),
        );
    }
    let track = track.child(fill);
    let (drag_f, step_f) = (on_change.clone(), on_change);
    let start = Rc::new(Cell::new(frac));
    let live = Rc::new(Cell::new(frac));
    let k = key.clone();
    el().key(key)
        .role("slider")
        .label(label.to_string())
        .range_value(frac as f64, 0.0, 1.0)
        .range_step(0.05)
        .focusable(true)
        .w_full()
        .h(24.0)
        .center_y()
        .px(10.0)
        .motion(motion::SNAP)
        .hover_group()
        .child(track)
        .on_drag(move |s: &mut Ui, d: &mut Drag, tx: &mut Tx| {
            let w = (d.w - 20.0).max(1.0);
            let f = ((d.x - 10.0) / w).clamp(0.0, 1.0);
            match d.phase {
                Phase::Down => {
                    start.set(live.get());
                    tx.instant();
                    live.set(f);
                    s.sliding = Some((k.clone(), f));
                    drag_f(s, f, false, tx);
                }
                Phase::Move => {
                    tx.instant();
                    live.set(f);
                    s.sliding = Some((k.clone(), f));
                    drag_f(s, f, false, tx);
                }
                Phase::Up => {
                    let f = if d.cancelled() { start.get() } else { f };
                    live.set(f);
                    s.sliding = None;
                    drag_f(s, f, true, tx);
                }
            }
        })
        .on_step(move |s: &mut Ui, delta: i32, tx: &mut Tx| {
            step_f(s, (frac + delta as f32 * 0.05).clamp(0.0, 1.0), true, tx);
        })
}

/// Which way the wheel moves a slider: 1 up or right, -1 down or left, 0 neither. Rune's
/// deltas follow the content, so turning the wheel down gives a negative `dy`.
pub fn wheel_dir(e: &rune::WheelEvent) -> f32 {
    let d = if e.dy != 0.0 { e.dy } else { -e.dx };
    if d > 0.0 {
        1.0
    } else if d < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// A small key cap, like "Ctrl".
pub fn keycap(p: &Pal, label: &str) -> El {
    el().h(20.0)
        .px(6.0)
        .center()
        .radius(5.0)
        .fill(p.well)
        .border(1.0, p.line)
        .child(text(label.to_string()).font(ty::KEY).color(p.dim))
}

/// Keys like "Ctrl+Alt+1" as caps.
pub fn keycaps(p: &Pal, keys: &str) -> El {
    let mut r = row().gap(3.0).center_y();
    for k in keys.split('+').filter(|k| !k.is_empty()) {
        r = r.child(keycap(p, k));
    }
    r
}

/// A search field: the icon, the field, a "Ctrl F" cap while it is empty and not focused, and a
/// button that empties it. Escape empties it, a second Escape leaves it.
pub fn search_field(
    p: &Pal,
    key: &str,
    edit: &TextEdit,
    placeholder: &str,
    access: impl for<'a> Fn(&'a mut Ui) -> &'a mut TextEdit + Copy + 'static,
    on_change: impl Fn(&mut Ui, &mut Tx) + 'static,
    on_submit: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let empty = edit.text.is_empty();
    let field = input(p, edit, ty::BODY)
        .key(format!("{key}-field"))
        .single_line()
        .label(placeholder.to_string())
        .placeholder(placeholder.to_string(), p.faint)
        .color(p.text)
        .grow(1.0)
        .min_w(0.0)
        .on_edit(access)
        .on_input_change(on_change)
        .on_submit(on_submit)
        .on_input_key(move |s: &mut Ui, ev: &rune::KeyEvent, tx: &mut Tx| {
            if !matches!(ev.key, Key::Escape) {
                return false;
            }
            let e = access(s);
            if e.text.is_empty() {
                tx.blur();
            } else {
                e.replace_text("");
            }
            true
        });
    let mut r = row()
        .key(key.to_string())
        .h(40.0)
        .w(300.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(14.0)
        .fill(p.well)
        .border(1.0, if edit.focused { p.accent.alpha(0.7) } else { p.line })
        .box_shadow(Shadow {
            y: 0.0,
            blur: 14.0,
            color: p.glow.alpha(if edit.focused { 0.3 } else { 0.0 }),
            ..Shadow::default()
        })
        .motion(motion::SNAP)
        .child(icons::line("search", 16.0, p.faint).a11y_hidden())
        .child(field);
    if empty && !edit.focused {
        r = r.child(row().gap(3.0).child(keycap(p, t("Ctrl"))).child(keycap(p, "F")).a11y_hidden());
    }
    if !empty {
        r = r.child(
            el().key(format!("{key}-clear"))
                .role("button")
                .label(t("Clear").to_string())
                .size(24.0, 24.0)
                .radius(12.0)
                .center()
                .hover_fill(p.card_hover)
                .child(icons::line("x", 14.0, p.dim).a11y_hidden())
                .on_press(move |s: &mut Ui| access(s).replace_text("")),
        );
    }
    r
}

/// A heading over a group of rows.
pub fn heading(p: &Pal, title: &str) -> El {
    text(title.to_string()).font(ty::HEADING).color(p.text)
}

/// Rows in a card, with lines between them.
pub fn group(p: &Pal, key: impl Into<String>, rows: Vec<El>) -> El {
    let n = rows.len();
    let mut c = glass(p, 16.0).key(key.into()).w_full().padding(4.0);
    for (i, r) in rows.into_iter().enumerate() {
        c = c.child(r);
        if i + 1 < n {
            c = c.child(el().h(1.0).mx(14.0).fill(p.line).a11y_hidden());
        }
    }
    col().w_full().child(c)
}

/// One row of settings: a title, a line under it, and the control on the right.
pub fn setting(p: &Pal, key: impl Into<String>, icon: Option<&str>, title: &str, sub: &str, control: El) -> El {
    let mut texts = col().grow(1.0).min_w(0.0).gap(2.0).child(text(title.to_string()).font(ty::LABEL).color(p.text));
    if !sub.is_empty() {
        texts = texts.child(text(sub.to_string()).font(ty::SMALL).color(p.dim).wrap());
    }
    let mut r = row().key(key.into()).w_full().min_h(56.0).px(14.0).py(10.0).gap(14.0).center_y();
    if let Some(i) = icon {
        r = r.child(icons::line(i, 18.0, p.dim).a11y_hidden());
    }
    r.child(texts).child(control)
}

/// A row of a choice: like a dropdown, it opens a menu of the options.
pub fn dropdown(p: &Pal, key: &str, current: &str) -> El {
    row()
        .key(key.to_string())
        .role("combobox")
        .label(current.to_string())
        .focusable(true)
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .fill(p.card)
        .border(1.0, p.line)
        .hover_fill(p.card_hover)
        .child(text(current.to_string()).font(ty::LABEL).color(p.text).truncate().max_w(260.0))
        .child(icons::line("chevron-down", 15.0, p.dim).a11y_hidden())
}

/// A red line at the top, when something is broken.
pub fn banner(p: &Pal, msg: &str) -> El {
    row()
        .key("vn-banner")
        .w_full()
        .px(20.0)
        .py(10.0)
        .gap(10.0)
        .center_y()
        .fill(p.danger.alpha(0.14))
        .child(icons::line("info", 16.0, p.danger))
        .child(text(msg.to_string()).font(ty::LABEL).color(p.danger).wrap().grow(1.0))
        .transition(Transition::slide())
}

/// The frame shown while files are dragged over the window.
pub fn drop_mark(p: &Pal) -> El {
    el().key("vn-drop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(10.0)
        .inert()
        .child(
            el().w_full().h_full().radius(22.0).border(3.0, p.accent).fill(p.accent.alpha(0.08)).center().child(
                col().gap(10.0).center().child(icons::line("download", 40.0, p.accent_text)).child(
                    text(t("Add audio files, or drop them here. MP3, OGG, FLAC and WAV work.").to_string())
                        .font(ty::HEADING)
                        .color(p.text),
                ),
            ),
        )
        .transition(Transition::opacity())
}

/// The notes, at the bottom over the bar.
pub fn toasts(p: &Pal, list: &[Toast]) -> El {
    // As wide as the window, so a new note comes straight up from below and does not ride
    // along while the column grows from nothing.
    let mut c = col().key("vn-toasts").w_full().gap(8.0).items_center();
    for toast in list {
        let id = toast.id;
        let mut r = row()
            .key(format!("toast-{id}"))
            .role("status")
            .live_region(rune::LiveRegion::Polite)
            .min_h(44.0)
            .pl(16.0)
            .pr(6.0)
            .gap(10.0)
            .center_y()
            .radius(14.0)
            .fill(p.popover)
            .border(1.0, p.line)
            .shadow(8.0, 28.0, p.shadow)
            .max_w(560.0)
            .child(text(toast.text.clone()).font(ty::LABEL).color(p.text).wrap().shrink())
            .transition(Transition::scale(0.9).combined(Transition::offset(0.0, 24.0)))
            .transition_motion(motion::MORPH, motion::SNAP_EXIT);
        if toast.undo.is_some() {
            r = r.child(
                button(p, format!("toast-undo-{id}"), Some("undo-2"), t("Undo"), Kind::Flat)
                    .h(32.0)
                    .on_press(move |s: &mut Ui| s.undo_toast(id)),
            );
        }
        r = r.child(
            el().key(format!("toast-close-{id}"))
                .role("button")
                .label(t("Close").to_string())
                .size(30.0, 30.0)
                .radius(15.0)
                .center()
                .hover_fill(p.card_hover)
                .child(icons::line("x", 14.0, p.dim).a11y_hidden())
                .on_press(move |s: &mut Ui| s.dismiss_toast(id)),
        );
        c = c.child(r);
    }
    el().pin(Some(0.0), None, Some(0.0), Some(100.0)).hover_passes_below().child(c)
}

/// Where a menu opens.
#[derive(Clone, Debug)]
pub enum At {
    /// A point in the window, like a right click.
    Point(f32, f32),
    /// Under an element with this key.
    Below(String),
}

/// What a line of a menu does.
pub type Run = Rc<dyn Fn(&mut Ui, &mut Tx)>;

/// One line of a menu.
#[derive(Clone)]
pub enum Item {
    Action { icon: &'static str, label: String, danger: bool, checked: Option<bool>, run: Run },
    Separator,
}

impl Item {
    pub fn new(icon: &'static str, label: impl Into<String>, run: impl Fn(&mut Ui, &mut Tx) + 'static) -> Item {
        Item::Action { icon, label: label.into(), danger: false, checked: None, run: Rc::new(run) }
    }

    pub fn danger(self) -> Item {
        match self {
            Item::Action { icon, label, checked, run, .. } => Item::Action { icon, label, danger: true, checked, run },
            s => s,
        }
    }

    /// A choice of a list, like the options of a [`dropdown`]: a check marks the one that is on.
    pub fn choice(label: impl Into<String>, on: bool, run: impl Fn(&mut Ui, &mut Tx) + 'static) -> Item {
        Item::new("", label, run).checked(on)
    }

    pub fn checked(self, on: bool) -> Item {
        match self {
            Item::Action { icon, label, danger, run, .. } => {
                Item::Action { icon, label, danger, checked: Some(on), run }
            }
            s => s,
        }
    }
}

/// A menu in the window. A click next to it closes it and still does what it hits.
pub struct Menu {
    pub at: At,
    pub items: Vec<Item>,
    pub width: f32,
    /// Where it was drawn last, for clicks next to it.
    pub rect: Cell<[f32; 4]>,
}

impl Menu {
    pub fn new(at: At, items: Vec<Item>) -> Menu {
        let width = fit_width(&items);
        Menu { at, items, width, rect: Cell::new([0.0; 4]) }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let [rx, ry, rw, rh] = self.rect.get();
        x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
    }

    fn height(&self) -> f32 {
        12.0 + self.items.iter().map(|i| if matches!(i, Item::Separator) { 9.0 } else { 38.0 }).sum::<f32>()
    }
}

/// As wide as the longest line needs, within limits. Longer lines get cut.
fn fit_width(items: &[Item]) -> f32 {
    let widest = items
        .iter()
        .map(|i| match i {
            Item::Action { icon, label, checked, .. } => {
                let icon = if icon.is_empty() { 0.0 } else { 26.0 };
                let check = if checked.is_some() { 25.0 } else { 0.0 };
                icon + rune::text::advance(label, ty::LABEL).ceil() + check
            }
            Item::Separator => 0.0,
        })
        .fold(0.0, f32::max);
    // The padding of the menu and of its lines, and a little room.
    (widest + 12.0 + 20.0 + 4.0).clamp(180.0, 400.0)
}

/// Opens a menu under an element, or at a point.
pub fn open_menu(s: &mut Ui, at: At, items: Vec<Item>) {
    s.menu = Some(Menu::new(at, items));
}

pub fn menu_view(p: &Pal, cx: &mut Cx<Ui>, m: &Menu, size: (f32, f32)) -> El {
    let h = m.height();
    // Under a button, at least as wide as it, like the list of a dropdown.
    let (mut x, mut y, w) = match &m.at {
        At::Point(x, y) => (*x, *y, m.width),
        At::Below(key) => match cx.window_layout(key.as_str()) {
            Some([x, y, w, h]) => (x, y + h + 6.0, m.width.max(w)),
            None => (size.0 / 2.0, size.1 / 2.0, m.width),
        },
    };
    x = x.min(size.0 - w - 8.0).max(8.0);
    if y + h > size.1 - 8.0 {
        y = (y - h - if matches!(m.at, At::Below(_)) { 50.0 } else { 0.0 }).max(8.0);
    }
    m.rect.set([x, y, w, h]);
    let mut c = col()
        .key("vn-menu")
        .role("menu")
        .focus_group()
        .absolute(x, y)
        .w(w)
        .padding(6.0)
        .radius(14.0)
        .fill(p.popover)
        .border(1.0, p.line)
        .shadow(10.0, 34.0, p.shadow)
        .transition(
            Transition::scale_anchor(0.92, rune::Vec2::new(0.1, 0.0))
                .combined(Transition::offset(0.0, -8.0))
                .combined(Transition::opacity()),
        )
        .transition_motion(motion::MORPH, motion::SNAP_EXIT);
    for (i, item) in m.items.iter().enumerate() {
        c = c.child(match item {
            Item::Separator => el().h(1.0).my(4.0).mx(8.0).fill(p.line).a11y_hidden(),
            Item::Action { icon, label, danger, checked, run } => {
                let fg = if *danger { p.danger } else { p.text };
                let run = run.clone();
                let mut r = row()
                    .key(format!("menu-{i}"))
                    .role(if checked.is_some() { "menuitemcheckbox" } else { "menuitem" })
                    .label(label.clone())
                    .focusable(true)
                    .h(38.0)
                    .px(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(9.0)
                    .focus_highlight(p.card_hover)
                    .hover_fill(p.card_hover);
                if !icon.is_empty() {
                    r = r.child(icons::line(icon, 16.0, if *danger { p.danger } else { p.dim }).a11y_hidden());
                }
                r = r
                    .child(text(label.clone()).font(ty::LABEL).color(fg).grow(1.0).truncate().a11y_hidden())
                    .on_press_tx(move |s: &mut Ui, tx: &mut Tx| {
                        s.menu = None;
                        run(s, tx);
                    });
                if let Some(on) = checked {
                    r = r.checked(*on);
                    if *on {
                        r = r.child(icons::line("check", 15.0, p.accent_text).a11y_hidden());
                    }
                }
                r
            }
        });
    }
    c
}

/// The frame of a dialog: the dim layer and the card in the middle. `close` runs on Escape and,
/// when `click_outside` is true, on a click next to it.
pub fn dialog_frame(
    p: &Pal,
    key: &str,
    width: f32,
    max_h: f32,
    click_outside: bool,
    body: El,
    close: impl Fn(&mut Ui) + 'static,
) -> El {
    // The dialog sits in the middle of a clear layer as big as the window. That layer, not the
    // dialog, is what comes and goes: Rune plays the exit of what is removed, not of what is in
    // it. The dark scrim behind is a layer of its own, see [`scrim`].
    el().key(format!("{key}-layer"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        // On the way out it shrinks and sinks first, then fades, so the move shows.
        .transition(motion::pop_in(18.0).fade_last(0.6))
        .transition_motion(motion::MORPH, motion::SETTLE_EXIT)
        .child(
            col()
                .key(key.to_string())
                .role("dialog")
                .modal(click_outside, close)
                .w(width)
                .max_h(max_h)
                .radius(22.0)
                .fill(p.popover)
                .border(1.0, p.line)
                .shadow(16.0, 60.0, p.shadow)
                .clip_rounded(22.0)
                .child(body),
        )
}

/// The dark layer behind dialog `i`. It fades while the dialog grows in and out.
pub fn scrim(p: &Pal, i: usize) -> El {
    el().key(format!("dialog-{i}-scrim"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(p.scrim)
        .transition(Transition::opacity())
}

/// A text field. Its caret is ours, see [`caret`]: Rune's own does not blink.
pub fn input(p: &Pal, edit: &TextEdit, font: rune::TextStyle) -> El {
    text_input(edit, font).caret(Color::TRANSPARENT, p.text.alpha(0.2))
}

/// The caret of the focused text field, in window points: it fades out and in. Each move makes
/// it new, so it starts solid and stays on while you type.
pub fn caret(p: &Pal, [x, y, w, h]: [f32; 4]) -> El {
    el().key(format!("vn-caret-{}-{}-{}", x.round(), y.round(), h.round()))
        .absolute(x, y)
        .size(w.max(1.5), h)
        .radius(1.0)
        .fill(p.text)
        .inert()
        .a11y_hidden()
        .sequence(rune::Sequence::new(BLINK).repeating())
}

/// How the caret blinks: on, a soft fade out, off, a soft fade in.
const BLINK: &[rune::Beat] = &[
    rune::Beat::new(0.0).opacity(1.0),
    rune::Beat::new(0.5).opacity(1.0),
    rune::Beat::new(0.7).opacity(0.0).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(0.95).opacity(0.0),
    rune::Beat::new(1.15).opacity(1.0).easing(rune::Easing::EASE_IN_OUT),
];

/// The title row of a dialog, with a close button.
pub fn dialog_title(p: &Pal, title: &str, close: impl Fn(&mut Ui) + 'static) -> El {
    row()
        .w_full()
        .px(22.0)
        .pt(18.0)
        .pb(8.0)
        .gap(10.0)
        .center_y()
        .child(text(title.to_string()).font(ty::TITLE).color(p.text).grow(1.0).wrap())
        .child(
            el().key("dialog-close")
                .role("button")
                .label(t("Close").to_string())
                .size(32.0, 32.0)
                .radius(16.0)
                .center()
                .hover_fill(p.card_hover)
                .child(icons::line("x", 16.0, p.dim).a11y_hidden())
                .on_press(close),
        )
}

/// How far a playing sound is: a line on the frame of its pad (corners of `radius`) that runs
/// around from the top middle, clockwise. Rune moves it on its own, see
/// [`super::soundboard::Ring`]. Keep `color` opaque: a see-through line shows dots at its joints.
pub fn play_frame(color: Color, radius: f32, width: f32, trim: &rune::Tween<[f32; 2]>) -> El {
    rune::canvas_with(move |[w, h], _| {
        // On the middle of the 2 pt border.
        let (o, r) = (1.0, radius - 1.0);
        let path = format!(
            "M{m} {o} L{a} {o} A{r} {r} 0 0 1 {b} {c} L{b} {d} A{r} {r} 0 0 1 {a} {e} L{f} {e} \
             A{r} {r} 0 0 1 {o} {d} L{o} {c} A{r} {r} 0 0 1 {f} {o} Z",
            m = w / 2.0,
            a = w - o - r,
            b = w - o,
            c = o + r,
            d = h - o - r,
            e = h - o,
            f = o + r,
        );
        rune::Shape::new().stroke_svg(&path, width, rune::shape::LineCap::Round, color)
    })
    .absolute(0.0, 0.0)
    .w_full()
    .h_full()
    .inert()
    .a11y_hidden()
    .live_trim(trim)
    .transition_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
}

/// A gentle spinner while something loads.
pub fn spinner(p: &Pal, size: f32) -> El {
    let r = size / 2.0 - 2.0;
    let arc = format!("M{} {} A{r} {r} 0 0 1 {} {}", size / 2.0, 2.0, size - 2.0, size / 2.0);
    rune::canvas(rune::Shape::new().stroke_svg(&arc, 2.5, rune::shape::LineCap::Round, p.accent_text))
        .size(size, size)
        .looping(rune::LoopSpec::rotation(0.9))
        .a11y_hidden()
}
