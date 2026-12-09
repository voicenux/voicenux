//! Voicelab: build your own voices from effect blocks.

use rune::{Cx, El, FileDialogOptions, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text};

use super::dialogs::Dialog;
use super::theme::{Pal, motion, ty};
use super::widgets::{self, At, Bouncy, Item, Kind};
use super::{Ui, icons, voices, with_key};
use crate::dsp::blocks::{self, BLOCKS, Group};
use crate::i18n::{fill, t, t_dyn};
use crate::state::St;
use crate::voice::{BlockDef, Voice};

pub struct LabUi {
    /// The search of the effect picker.
    pub search: TextEdit,
    /// The voice in the editor.
    pub open: Option<String>,
    pub name: TextEdit,
    pub about: TextEdit,
}

impl Default for LabUi {
    fn default() -> Self {
        LabUi { search: TextEdit::new(""), open: None, name: TextEdit::new(""), about: TextEdit::new("") }
    }
}

impl LabUi {
    /// Opens a voice of your own in the editor. Opening does not switch to it, so Voicelab never
    /// changes your voice in a call by itself.
    pub fn open(&mut self, st: &St, id: &str) {
        let Some(v) = st.voices.borrow().iter().find(|v| v.id == id && !v.builtin).cloned() else { return };
        self.open = Some(id.to_string());
        self.name = TextEdit::new(v.name);
        self.about = TextEdit::new(v.description);
    }

    /// The voice to show: the open one, else the one in use, else the first of your own.
    pub fn shown(&mut self, st: &St) -> Option<Voice> {
        let mine: Vec<Voice> = st.voices.borrow().iter().filter(|v| !v.builtin).cloned().collect();
        if let Some(v) = self.open.as_ref().and_then(|id| mine.iter().find(|v| &v.id == id)) {
            return Some(v.clone());
        }
        let voice = st.config.borrow().voice.clone();
        let v = mine.iter().find(|v| v.id == voice).or(mine.first())?.clone();
        self.open(st, &v.id);
        Some(v)
    }
}

/// Makes a new voice, uses it and opens it.
pub fn new_voice(s: &mut Ui) {
    let v = s.st.new_custom();
    s.st.set_voice(&v.id);
    s.goto(super::Page::Voicelab);
    s.lab.open(&s.st, &v.id);
}

/// Picks voice files that others made and adds them.
pub fn import_dialog(tx: &mut Tx) {
    let options = FileDialogOptions { title: t("Import a voice").to_string(), ..Default::default() }
        .filter(t("Voicenux voices"), &[crate::voice::FILE_EXT]);
    tx.open_files(options, |s: &mut Ui, result, _tx: &mut Tx| {
        if let Ok(Some(paths)) = result {
            s.st.import_voices(&paths);
        }
    });
}

/// Saves a voice as a file, to give to others.
fn export_dialog(s: &Ui, id: &str, tx: &mut Tx) {
    let Some(v) = s.st.voice(id) else { return };
    // Slashes would make a folder of the name.
    let stem = v.name.replace(['/', '\\'], "-");
    let options = FileDialogOptions {
        title: t("Export").to_string(),
        file_name: Some(format!("{stem}.{}", crate::voice::FILE_EXT)),
        ..Default::default()
    }
    .filter(t("Voicenux voices"), &[crate::voice::FILE_EXT]);
    let id = id.to_string();
    tx.save_file(options, move |s: &mut Ui, result, _tx: &mut Tx| {
        let Ok(Some(mut path)) = result else { return };
        if !crate::voice::is_voice_file(&path) {
            path.as_mut_os_string().push(format!(".{}", crate::voice::FILE_EXT));
        }
        let file = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let text = match s.st.export_voice(&id, &path) {
            Ok(()) => fill(t("Saved {}"), &[&file]),
            Err(e) => {
                log::warn!("could not export {}: {e}", path.display());
                fill(t("Could not save {}"), &[&file])
            }
        };
        s.toast(text);
    });
}

/// Makes a copy of a voice and opens it.
fn duplicate(s: &mut Ui, id: &str) {
    if let Some(copy) = s.st.duplicate(id) {
        s.st.set_voice(&copy.id);
        s.lab.open(&s.st, &copy.id);
    }
}

/// Changes a voice of your own and saves it.
fn edit(st: &St, id: &str, f: impl FnOnce(&mut Voice)) {
    let Some(mut v) = st.voices.borrow().iter().find(|v| v.id == id).cloned() else { return };
    let before = crate::ai::model_of(&v.block_values());
    f(&mut v);
    st.save_custom(v);
    st.ai_edited(id, before);
}

/// Same, without telling everyone (for typing in the description).
fn edit_quiet(st: &St, id: &str, f: impl FnOnce(&mut Voice)) {
    let mut list = st.voices.borrow_mut();
    let Some(v) = list.iter_mut().find(|v| v.id == id) else { return };
    f(v);
    let v = v.clone();
    drop(list);
    if let Err(e) = crate::voice::save_custom(&crate::voice::custom_dir(), &v) {
        log::error!("could not save voice: {e}");
    }
}

/// Saves the typed name, unless it is empty.
fn save_name(s: &mut Ui) {
    let Some(id) = s.lab.open.clone() else { return };
    let name = s.lab.name.text.trim().to_string();
    if name.is_empty() || s.st.voice(&id).is_some_and(|v| v.name == name) {
        return;
    }
    edit(&s.st, &id, |v| v.name = name);
}

fn voice_menu(s: &mut Ui, id: &str, at: At) {
    let (a, b, c, d) = (id.to_string(), id.to_string(), id.to_string(), id.to_string());
    widgets::open_menu(
        s,
        at,
        vec![
            Item::new("check", t("Use voice"), move |s, _| {
                s.st.set_voice(&a);
            }),
            Item::new("copy", t("Duplicate"), move |s, _| duplicate(s, &b)),
            Item::new("upload", t("Export"), move |s, tx| export_dialog(s, &c, tx)),
            Item::Separator,
            Item::new("trash-2", t("Delete"), move |s, _| s.st.delete_customs(std::slice::from_ref(&d))).danger(),
        ],
    );
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal) -> El {
    let st = &s.st;
    let mine: Vec<Voice> = st.voices.borrow().iter().filter(|v| !v.builtin).cloned().collect();
    let open = s.lab.open.clone().filter(|id| mine.iter().any(|v| &v.id == id)).or_else(|| {
        let voice = st.config.borrow().voice.clone();
        mine.iter().find(|v| v.id == voice).or(mine.first()).map(|v| v.id.clone())
    });
    let current = open.as_ref().and_then(|id| mine.iter().find(|v| &v.id == id)).cloned();
    let c = st.config.borrow();
    let in_use = open.as_ref().is_some_and(|id| c.voice == *id && c.voice_on);
    drop(c);

    let mut title_row = row().key("lab-tools").h(64.0).px(20.0).gap(12.0).center_y().child(
        col()
            .gap(1.0)
            .child(text(t("Voicelab").to_string()).font(ty::TITLE).color(p.text))
            .child(text(t("Build your own voices").to_string()).font(ty::SMALL).color(p.dim)),
    );
    if let (Some(id), false) = (&open, in_use) {
        let id = id.clone();
        title_row = title_row.child(
            widgets::button(p, "lab-use", Some("check"), t("Use voice"), Kind::Primary).on_press(move |s: &mut Ui| {
                s.st.set_voice(&id);
            }),
        );
    }
    title_row = title_row.child(el().grow(1.0).h_full().window_drag());

    let right = match &current {
        Some(v) => editor(s, cx, p, v),
        None => empty(s, p),
    };
    let mut body = row().w_full().grow(1.0).min_h(0.0);
    // Without voices of your own, the empty page gets the whole width.
    if !mine.is_empty() {
        body = body.child(list(s, p, &mine, open.as_deref()));
    }
    body = body.child(right);
    col().key("lab-page").w_full().h_full().child(title_row).child(body)
}

/// Your voices on the left.
fn list(s: &Ui, p: &Pal, mine: &[Voice], open: Option<&str>) -> El {
    let new = row()
        .gap(2.0)
        .w_full()
        .child(
            widgets::button(p, "lab-new", Some("plus"), t("New voice"), Kind::Primary)
                .grow(1.0)
                .help(with_key(t("New voice"), "N"))
                .on_press(|s: &mut Ui| new_voice(s)),
        )
        .child(
            widgets::button(p, "lab-more", Some("chevron-down"), "", Kind::Normal)
                .label(t("More").to_string())
                .help(t("More").to_string())
                .on_press(|s: &mut Ui| {
                    widgets::open_menu(
                        s,
                        At::Below("lab-more".into()),
                        vec![Item::new("file-up", t("Import a voice"), |_s, tx| import_dialog(tx))],
                    );
                }),
        );
    let mut rows = col().key("lab-list").role("listbox").focus_group().w_full().gap(4.0);
    for v in mine {
        let on = open == Some(v.id.as_str());
        let (id, id2) = (v.id.clone(), v.id.clone());
        let mut r = row()
            .key(format!("lab-voice-{}", v.id))
            .role("option")
            .label(v.name.clone())
            .checked(on)
            .focusable(true)
            .w_full()
            .h(48.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(12.0)
            .motion(motion::POP)
            .bouncy(0.95);
        r = if on {
            r.paint_order(-1).child(
                el().key("pill")
                    .matched("lab-pill")
                    .matched_in_place()
                    .matched_motion(motion::MORPH)
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(12.0)
                    .fill(p.accent.alpha(0.16))
                    .border(1.0, p.accent.alpha(0.35))
                    .a11y_hidden(),
            )
        } else {
            r.hover_fill(p.card)
        };
        r = r
            .child(s.pics.view(&v.icon, 32.0).key("pic"))
            .child(
                text(v.name.clone())
                    .key("name")
                    .font(if on { ty::LABEL } else { ty::BODY })
                    .color(p.text)
                    .truncate()
                    .grow(1.0),
            )
            .on_press(move |s: &mut Ui| {
                s.st.set_voice(&id);
                s.lab.open(&s.st, &id);
            })
            .on_secondary_press(move |s: &mut Ui, press: rune::PointerPress, _tx: &mut Tx| {
                voice_menu(s, &id2, At::Point(press.x, press.y))
            });
        rows = rows.child(r.transition(Transition::offset(-12.0, 0.0).combined(Transition::opacity())));
    }
    col()
        .key("lab-left")
        .w(240.0)
        .h_full()
        .ml(12.0)
        .mb(12.0)
        .padding(12.0)
        .gap(10.0)
        .radius(22.0)
        .fill(p.panel)
        .border(1.0, p.line)
        .child(new)
        .child(text(t("My voices").to_string()).font(ty::HEADING).color(p.text).mt(6.0).ml(4.0))
        .child(col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(rows))
}

fn empty(s: &Ui, p: &Pal) -> El {
    col()
        .key("lab-empty")
        .grow(1.0)
        .h_full()
        .gap(12.0)
        .center()
        .child(s.pics.view("alembic", 110.0))
        .child(text(t("Make a voice of your own").to_string()).font(ty::BIG).color(p.text))
        .child(
            text(t("Stack effects like pitch, echo or robot and tune every setting. Start from scratch, or press Customize on any voice.").to_string())
                .font(ty::BODY)
                .color(p.dim)
                .wrap()
                .align(rune::Align::Center)
                .max_w(460.0),
        )
        .child(
            row()
                .gap(10.0)
                .mt(8.0)
                .child(widgets::button(p, "lab-start", Some("plus"), t("New voice"), Kind::Primary).on_press(|s: &mut Ui| new_voice(s)))
                .child(widgets::button(p, "lab-import", Some("file-up"), t("Import a voice"), Kind::Normal).on_press_tx(|_s: &mut Ui, tx: &mut Tx| import_dialog(tx))),
        )
        .transition(Transition::opacity())
}

fn name_edit(s: &mut Ui) -> &mut TextEdit {
    &mut s.lab.name
}

fn about_edit(s: &mut Ui) -> &mut TextEdit {
    &mut s.lab.about
}

/// The editor of one voice: its name, picture and the chain of effects.
fn editor(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, v: &Voice) -> El {
    let id = v.id.clone();
    let (id_pic, id_dup, id_exp, id_del) = (id.clone(), id.clone(), id.clone(), id.clone());
    let picture = el()
        .key("lab-picture")
        .role("button")
        .label(t("Change picture").to_string())
        .help(t("Change picture").to_string())
        .size(84.0, 84.0)
        .radius(22.0)
        .center()
        .fill(p.well)
        .hover_fill(p.card_hover)
        .bouncy(0.95)
        .child(s.pics.view(&v.icon, 64.0))
        .on_press(move |s: &mut Ui| {
            let id = id_pic.clone();
            super::emoji_picker::open(s, move |s: &mut Ui, name: &str| edit(&s.st, &id, |v| v.icon = name.to_string()));
        });
    let name = widgets::input(p, &s.lab.name, ty::TITLE)
        .key("lab-name")
        .single_line()
        .label(t("Name of the voice").to_string())
        .placeholder(t("Name of the voice").to_string(), p.faint)
        .color(p.text)
        .w_full()
        .on_edit(name_edit)
        .on_submit(|s: &mut Ui, _tx: &mut Tx| save_name(s))
        .on_focus_change(|s: &mut Ui, focused: bool, _tx: &mut Tx| {
            if !focused {
                save_name(s);
            }
        });
    let about = widgets::input(p, &s.lab.about, ty::BODY)
        .key("lab-about")
        .single_line()
        .label(t("Short description (optional)").to_string())
        .placeholder(t("Short description (optional)").to_string(), p.faint)
        .color(p.dim)
        .w_full()
        .on_edit(about_edit)
        .on_input_change(|s: &mut Ui, _tx: &mut Tx| {
            let (Some(id), text) = (s.lab.open.clone(), s.lab.about.text.clone()) else { return };
            edit_quiet(&s.st, &id, |v| v.description = text);
        });
    let top = widgets::glass_row(p, 20.0)
        .key("lab-top")
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .center_y()
        .child(picture)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .h(44.0)
                        .px(12.0)
                        .center_y()
                        .radius(12.0)
                        .fill(p.well)
                        .border(1.0, p.line)
                        .child(name),
                )
                .child(
                    row()
                        .w_full()
                        .h(38.0)
                        .px(12.0)
                        .center_y()
                        .radius(12.0)
                        .fill(p.well)
                        .border(1.0, p.line)
                        .child(about),
                ),
        )
        .child(
            col()
                .gap(6.0)
                .child(
                    widgets::button(p, "lab-duplicate", Some("copy"), t("Duplicate"), Kind::Normal)
                        .w_full()
                        .h(34.0)
                        .on_press(move |s: &mut Ui| duplicate(s, &id_dup)),
                )
                .child(
                    widgets::button(p, "lab-export", Some("upload"), t("Export"), Kind::Normal)
                        .w_full()
                        .h(34.0)
                        .help(t("Save the voice as a file to give to friends").to_string())
                        .on_press_tx(move |s: &mut Ui, tx: &mut Tx| export_dialog(s, &id_exp, tx)),
                )
                .child(
                    widgets::button(p, "lab-delete", Some("trash-2"), t("Delete"), Kind::Danger)
                        .w_full()
                        .h(34.0)
                        .on_press(move |s: &mut Ui| s.st.delete_customs(std::slice::from_ref(&id_del))),
                ),
        );
    let mut chain = col().key("lab-chain").w_full().max_w(860.0).gap(10.0).child(top).child(
        text(t("Effects run from top to bottom. Turn on Hear myself to hear every change right away.").to_string())
            .font(ty::BODY)
            .color(p.dim)
            .wrap(),
    );
    let count = v.blocks.len();
    for (i, b) in v.blocks.iter().enumerate() {
        if i > 0 {
            chain = chain.child(row().w_full().justify_center().child(icons::line("arrow-down", 18.0, p.faint)));
        }
        chain = chain.child(block_card(s, cx, p, v, i, count, b));
    }
    let id_add = id.clone();
    chain = chain.child(row().w_full().justify_center().mt(8.0).child(
        widgets::button(p, "lab-add", Some("plus"), t("Add effect"), Kind::Primary).on_press(move |s: &mut Ui| {
            let mut search = TextEdit::new("");
            search.focused = true;
            s.lab.search = search;
            s.open_dialog(Dialog::Effects(id_add.clone()));
        }),
    ));
    col()
        .key("lab-editor")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(16.0)
        .px(24.0)
        .pb(28.0)
        .items_center()
        .child(chain)
}

/// One effect of the chain: its picture, name, switch, moves and all its settings.
#[allow(clippy::too_many_arguments)]
fn block_card(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, v: &Voice, index: usize, count: usize, b: &BlockDef) -> El {
    let Some(spec) = blocks::find(&b.kind) else { return el() };
    let id = v.id.clone();
    let enabled = b.enabled;
    // Keys that stay when the effect moves up or down, so it glides to its new place.
    let nth = v.blocks[..index].iter().filter(|x| x.kind == b.kind).count();
    let bk = format!("{}-{}-{nth}", v.id, b.kind);
    let small = |key: &str, icon: &str, tip: &str, on: bool| {
        let mut e = el()
            .key(format!("block-{bk}-{key}"))
            .role("button")
            .label(tip.to_string())
            .help(tip.to_string())
            .size(32.0, 32.0)
            .radius(16.0)
            .center()
            .child(icons::line(icon, 16.0, if on { p.dim } else { p.faint.alpha(0.5) }));
        if on {
            e = e.hover_fill(p.card_hover);
        } else {
            e = e.disabled(true);
        }
        e
    };
    let (i1, i2, i3, i4) = (id.clone(), id.clone(), id.clone(), id.clone());
    let head = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(s.pics.view(spec.icon, 38.0))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(t_dyn(spec.name)).font(ty::HEADING).color(p.text))
                .child(text(t_dyn(spec.about)).font(ty::SMALL).color(p.dim).wrap()),
        )
        .child(
            widgets::switch(p, format!("block-{bk}-on"), enabled, t("Effect on or off"))
                .help(t("Effect on or off").to_string())
                .on_press(move |s: &mut Ui| {
                    edit(&s.st, &i1, |v| v.blocks[index].enabled = !enabled);
                }),
        )
        .child({
            let e = small("up", "arrow-up", t("Move up"), index > 0);
            if index > 0 {
                e.on_press(move |s: &mut Ui| edit(&s.st, &i2, |v| v.blocks.swap(index, index - 1)))
            } else {
                e
            }
        })
        .child({
            let e = small("down", "arrow-down", t("Move down"), index + 1 < count);
            if index + 1 < count {
                e.on_press(move |s: &mut Ui| edit(&s.st, &i3, |v| v.blocks.swap(index, index + 1)))
            } else {
                e
            }
        })
        .child(small("remove", "trash-2", t("Remove effect"), true).on_press(move |s: &mut Ui| {
            edit(&s.st, &i4, |v| {
                v.blocks.remove(index);
            })
        }));
    let values = b.values();
    // How a built-in voice comes, so its sliders hold there.
    let first = s.st.original(&v.id).and_then(|o| o.blocks.get(index).filter(|o| o.kind == b.kind).map(|o| o.values()));
    let mut grid = el().w_full().auto_fill_columns(260.0).gap(10.0);
    for (pi, ps) in spec.params.iter().enumerate() {
        let was = first.as_ref().and_then(|f| f.get(pi).copied());
        let (id, key) = (v.id.clone(), ps.key);
        grid = grid.child(voices::param_row(
            s,
            cx,
            p,
            &format!("lab-{bk}-{key}"),
            ps,
            values[pi],
            was,
            move |s: &mut Ui, value: f32| s.st.set_param(&id, index, key, value),
        ));
    }
    widgets::glass(p, 20.0)
        .key(format!("block-{bk}"))
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .opacity(if enabled { 1.0 } else { 0.6 })
        .motion(motion::POP)
        .child(head)
        .child(grid)
        .transition(motion::card())
        .transition_motion(motion::POP, motion::SNAP_EXIT)
        .enter_delay((index as f32 * 0.04).min(0.16))
}

fn search_edit(s: &mut Ui) -> &mut TextEdit {
    &mut s.lab.search
}

/// The effects to add, by group, with a search. Enter adds the first one found.
pub fn effects_view(s: &Ui, p: &Pal, id: &str, key: &str, max_h: f32) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let words: Vec<String> = super::fold(&s.lab.search.text).split_whitespace().map(String::from).collect();
    let matches = |spec: &blocks::BlockSpec| {
        let text = super::fold(&format!("{} {} {} {}", t_dyn(spec.name), spec.name, t_dyn(spec.about), spec.about));
        words.iter().all(|w| text.contains(w.as_str()))
    };
    let id_owned = id.to_string();
    let field = widgets::input(p, &s.lab.search, ty::BODY)
        .key("effect-search")
        .single_line()
        .label(t("Search effects").to_string())
        .placeholder(t("Search effects").to_string(), p.faint)
        .color(p.text)
        .grow(1.0)
        .on_edit(search_edit)
        .on_submit(move |s: &mut Ui, _tx: &mut Tx| {
            let words: Vec<String> = super::fold(&s.lab.search.text).split_whitespace().map(String::from).collect();
            let first = BLOCKS.iter().find(|spec| {
                let text =
                    super::fold(&format!("{} {} {} {}", t_dyn(spec.name), spec.name, t_dyn(spec.about), spec.about));
                words.iter().all(|w| text.contains(w.as_str()))
            });
            if let Some(spec) = first {
                s.close_dialog();
                edit(&s.st, &id_owned, |v| v.blocks.push(BlockDef::new(spec.kind)));
            }
        });
    let mut list = col().w_full().gap(6.0);
    let mut found = false;
    for g in Group::ALL {
        let specs: Vec<&blocks::BlockSpec> = BLOCKS.iter().filter(|b| b.group == g && matches(b)).collect();
        if specs.is_empty() {
            continue;
        }
        found = true;
        let mut grid = el().w_full().equal_columns(3).gap(4.0);
        for spec in specs {
            let (id, kind) = (id.to_string(), spec.kind);
            grid = grid.child(
                row()
                    .key(format!("effect-{kind}"))
                    .role("button")
                    .label(t_dyn(spec.name))
                    .help(t_dyn(spec.about))
                    .focusable(true)
                    .h(46.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(12.0)
                    .hover_fill(p.card_hover)
                    .bouncy(0.96)
                    .child(s.pics.view(spec.icon, 28.0))
                    .child(text(t_dyn(spec.name)).font(ty::LABEL).color(p.text).truncate())
                    .on_press(move |s: &mut Ui| {
                        s.close_dialog();
                        edit(&s.st, &id, |v| v.blocks.push(BlockDef::new(kind)));
                    }),
            );
        }
        list = list.child(text(t_dyn(g.label())).font(ty::HEADING).color(p.text).mt(6.0)).child(grid);
    }
    if !found {
        list = list.child(text(t("No effects found").to_string()).font(ty::BODY).color(p.dim).mt(24.0).self_center());
    }
    let body = col()
        .w_full()
        .px(18.0)
        .pb(18.0)
        .gap(8.0)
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
        .child(col().w_full().h(420.0).scroll(ScrollSpec::default()).child(list));
    widgets::dialog_frame(
        p,
        key,
        560.0,
        max_h,
        true,
        col().w_full().child(widgets::dialog_title(p, t("Add effect"), close)).child(body),
        close,
    )
}
