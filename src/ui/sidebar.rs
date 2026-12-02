//! The sidebar: the logo, the pages, and the voice you use at the bottom.

use rune::{Color, Cx, El, Side, Transition, col, el, row, text};

use super::theme::{Pal, motion, ty};
use super::widgets::Bouncy;
use super::{PAGES, Page, Ui, icons, pics, widgets};
use crate::i18n::{t, t_dyn};

pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal) -> El {
    let brand = row()
        .key("vn-brand")
        .h(64.0)
        .px(22.0)
        .gap(10.0)
        .center_y()
        .window_drag()
        .child(pics::logo(&s.pics, 28.0))
        .child(text("Voicenux").font(ty::BRAND).color(p.text));

    let mut nav = col().key("vn-nav").role("tablist").px(12.0).pt(6.0).gap(4.0);
    for (i, (id, icon, title)) in PAGES.iter().enumerate() {
        let page = Page::from_id(id).unwrap_or(Page::Voices);
        let on = s.page.top() == page;
        let title = t_dyn(title);
        let fg = if on { p.text } else { p.dim };
        let mut item = row()
            .key(format!("nav-{id}"))
            .role("tab")
            .label(title.clone())
            .checked(on)
            .help(title.clone())
            .help_keys([t("Ctrl").to_string(), (i + 1).to_string()])
            .help_side(Side::Right)
            .focusable(true)
            .h(54.0)
            .px(14.0)
            .gap(12.0)
            .center_y()
            .radius(14.0)
            .motion(motion::POP)
            .bouncy(0.95);
        if on {
            // The highlight glides from the page you left to this one, under the other tabs.
            item = item.paint_order(-1).child(
                el().key("nav-pill")
                    .matched("nav-pill")
                    .matched_in_place()
                    .matched_motion(motion::MORPH)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(14.0)
                    .fill(p.accent.alpha(0.16))
                    .linear_gradient(widgets::GRAD_ANGLE, [(0.0, p.accent.alpha(0.22)), (1.0, p.grad[2].alpha(0.06))])
                    .border(1.0, p.accent.alpha(0.35))
                    .box_shadow(rune::Shadow { y: 4.0, blur: 18.0, color: p.glow.alpha(0.18), ..Default::default() })
                    .a11y_hidden(),
            );
        } else {
            // A soft blue under the pointer, a lighter cousin of the highlight.
            item = item
                .hover_group()
                .border(1.0, Color::TRANSPARENT)
                .hover_fill(p.accent.alpha(0.07))
                .hover_border(p.accent.alpha(0.14));
        }
        item = item
            .child(
                el().key("icon")
                    .scale(if on { 1.12 } else { 1.0 })
                    .scale_motion(motion::POP)
                    .child(icons::line(icon, 20.0, if on { p.accent_text } else { p.dim }).group_color(p.accent_text))
                    .a11y_hidden(),
            )
            .child(
                text(title)
                    .key("title")
                    .font(if on { ty::LABEL } else { ty::BODY })
                    .color(fg)
                    .group_color(p.text)
                    .a11y_hidden(),
            )
            .on_press(move |s: &mut Ui| s.goto(page));
        nav = nav.child(item);
    }

    let mut side = col()
        .key("vn-sidebar")
        .w(232.0)
        .h_full()
        .border_sides([0.0, 1.0, 0.0, 0.0], p.line)
        .child(brand)
        .child(nav)
        .child(el().grow(1.0));
    if s.st.config.borrow().voice_on {
        side = side.child(now_card(s, p));
    }
    side
}

/// The voice you use, small. A click shows it on the voice page. Gone while the voice changer
/// is off.
fn now_card(s: &Ui, p: &Pal) -> El {
    let v = s.st.current();
    let color = super::theme::cat_color(&v.category);
    row()
        .key("vn-now")
        .role("button")
        .label(format!("{}: {}", t("Your voice"), t_dyn(&v.name)))
        .help(t("Show the voice").to_string())
        .focusable(true)
        .mx(12.0)
        .my(12.0)
        .h(72.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(16.0)
        .fill(p.card)
        .border(1.0, p.line)
        .hover_fill(p.card_hover)
        .bouncy(0.95)
        .child(
            el().size(48.0, 48.0)
                .radius(14.0)
                .center()
                .radial_gradient([0.5, 0.5], 30.0, [(0.0, color.alpha(0.35)), (1.0, Color::TRANSPARENT)])
                .child(
                    s.pics
                        .view(&v.icon, 40.0)
                        .key(format!("now-pic-{}", v.id))
                        .transition(Transition::scale(0.6).allow_small_scale())
                        .transition_motion(motion::MORPH, motion::SNAP_EXIT),
                ),
        )
        .child(
            col()
                .gap(2.0)
                .min_w(0.0)
                .grow(1.0)
                .child(text(t("Your voice").to_string()).font(ty::SMALL).color(p.dim))
                .child(
                    text(t_dyn(&v.name))
                        .key(format!("now-name-{}", v.id))
                        .font(ty::LABEL)
                        .color(p.text)
                        .truncate()
                        .transition(Transition::blur_replace())
                        .transition_motion(motion::SETTLE, motion::SNAP_EXIT),
                ),
        )
        .on_press(|s: &mut Ui| {
            s.goto(Page::Voices);
            super::voices::show_current(s);
        })
        .transition(Transition::offset(0.0, 30.0).combined(Transition::opacity()))
        .transition_motion(motion::POP, motion::SNAP_EXIT)
}
