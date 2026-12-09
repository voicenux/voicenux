//! The picture picker: all Fluent emoji in a grid, with a search in English, German and the
//! language of the user. Only the rows in sight are built.

use std::rc::Rc;

use rune::{Cx, El, GrowthSpec, ScrollSpec, TextEdit, Tx, col, el, row, text};

use super::dialogs::Dialog;
use super::theme::{Pal, ty};
use super::widgets::{self, Bouncy};
use super::{Ui, emoji, icons};
use crate::i18n::t;

/// Pictures in one row of the grid.
const PER_ROW: usize = 8;

/// What gets the name of the picture picked.
pub type OnPick = Rc<dyn Fn(&mut Ui, &str)>;

pub struct Picker {
    pub search: TextEdit,
    /// The pictures that match, in their order.
    pub found: Vec<&'static str>,
    pub on_pick: OnPick,
}

/// Opens the picker. `on_pick` gets the name of the picture.
pub fn open(s: &mut Ui, on_pick: impl Fn(&mut Ui, &str) + 'static) {
    let mut search = TextEdit::new("");
    search.focused = true;
    let found = emoji::index().iter().map(|e| e.id).collect();
    s.open_dialog(Dialog::Picture(Picker { search, found, on_pick: Rc::new(on_pick) }));
}

fn picker(s: &mut Ui) -> &mut Picker {
    let p = s.dialogs.iter_mut().rev().find_map(|d| match d {
        Dialog::Picture(p) => Some(p),
        _ => None,
    });
    p.expect("the picker is open")
}

fn search_edit(s: &mut Ui) -> &mut TextEdit {
    &mut picker(s).search
}

fn pick(s: &mut Ui, id: &str) {
    let f = picker(s).on_pick.clone();
    s.close_dialog();
    f(s, id);
}

pub fn view(_s: &Ui, _cx: &mut Cx<Ui>, p: &Pal, pk: &Picker, key: &str) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let field = widgets::input(p, &pk.search, ty::BODY)
        .key("emoji-search")
        .single_line()
        .label(t("Search emojis").to_string())
        .placeholder(t("Search emojis").to_string(), p.faint)
        .color(p.text)
        .grow(1.0)
        .on_edit(search_edit)
        .on_input_change(|s: &mut Ui, _tx: &mut Tx| {
            let pk = picker(s);
            pk.found = emoji::search(&pk.search.text);
        })
        // Enter takes the first picture found.
        .on_submit(|s: &mut Ui, _tx: &mut Tx| {
            if let Some(first) = picker(s).found.first().copied() {
                pick(s, first);
            }
        });
    let rows = pk.found.len().div_ceil(PER_ROW);
    let grid = if pk.found.is_empty() {
        col().w_full().h(200.0).center().child(text(t("No pictures found").to_string()).font(ty::BODY).color(p.dim))
    } else {
        col().key("emoji-scroll").w_full().h(380.0).scroll(ScrollSpec::default()).child(
            col()
                .key("emoji-rows")
                .w_full()
                .growth(GrowthSpec::default())
                .virtual_rows_version(pk.search.text.clone())
                .virtual_rows(
                    rows,
                    52.0,
                    |s: &Ui, i| {
                        let first = match s.dialogs.last() {
                            Some(Dialog::Picture(pk)) => pk.found.get(i * PER_ROW).copied().unwrap_or(""),
                            _ => "",
                        };
                        format!("r{i}-{first}").into()
                    },
                    |s: &Ui, i| {
                        let Some(Dialog::Picture(pk)) = s.dialogs.last() else { return el() };
                        let p = s.pal_now();
                        let mut r = row().w_full().py(2.0).gap(4.0);
                        for id in pk.found.iter().skip(i * PER_ROW).take(PER_ROW) {
                            let name = emoji::find(id).map(|e| e.name).unwrap_or(id);
                            let id: &'static str = id;
                            r = r.child(
                                el().key(format!("emoji-{id}"))
                                    .role("button")
                                    .label(name.to_string())
                                    .help(name.to_string())
                                    .size(48.0, 48.0)
                                    .radius(12.0)
                                    .center()
                                    .hover_fill(p.card_hover)
                                    .bouncy(0.9)
                                    .child(s.pics.view(id, 36.0))
                                    .on_press(move |s: &mut Ui| pick(s, id)),
                            );
                        }
                        r
                    },
                ),
        )
    };
    let body = col()
        .w_full()
        .px(18.0)
        .pb(18.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .h(40.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .radius(12.0)
                .fill(p.well)
                .border(1.0, p.accent.alpha(0.6))
                .child(icons::line("search", 16.0, p.faint))
                .child(field),
        )
        .child(grid);
    widgets::dialog_frame(
        p,
        key,
        470.0,
        600.0,
        true,
        col().w_full().child(widgets::dialog_title(p, t("Change picture"), close)).child(body),
        close,
    )
}
