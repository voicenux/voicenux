//! The voice page: a grid of voice cards with folders, and the selected voice on the right.

use rune::{Color, Cx, El, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text};

use super::board::{self, Shelf, Tile};
use super::theme::{Pal, cat_color, motion, ty};
use super::widgets::{self, At, Bouncy, Item, Kind};
use super::{Page, Ui, icons, keys, with_key};
use crate::dsp::blocks::{self, Kind as PKind, ParamSpec};
use crate::i18n::{fill, t, t_dyn};
use crate::state::St;
use crate::voice::{CATEGORIES, Voice, category};

pub struct VoicesUi {
    pub search: TextEdit,
    /// The category chip: "all", "favorites" or a category.
    pub cat: String,
    pub board: board::Board,
    /// How many voices were picked in this run, and when the last one was (poll clock): a
    /// ring spreads from the big picture then.
    pub ripple: (u64, f64),
}

impl VoicesUi {
    pub fn new(_st: &St) -> VoicesUi {
        VoicesUi {
            search: TextEdit::new(""),
            cat: "all".into(),
            board: board::Board::default(),
            ripple: (0, f64::NEG_INFINITY),
        }
    }
}

/// A ring that spreads out once and fades, from the picture of a voice you just picked.
const RIPPLE: &[rune::Beat] = &[
    rune::Beat::new(0.0).scale(0.62).opacity(0.0),
    rune::Beat::new(0.08).scale(0.68).opacity(0.9).easing(rune::Easing::EASE_OUT),
    rune::Beat::new(0.85).scale(1.12).opacity(0.0).easing(rune::Easing::EASE_OUT),
];

/// The voices the grid shows, in its order, and whether the folders show (only at the top of
/// All with no search).
fn shown(s: &Ui) -> (Vec<Voice>, bool) {
    let st = &s.st;
    let ui = &s.voices;
    let query = super::fold(ui.search.text.trim());
    let folder = ui.board.folder.clone();
    let cat = ui.cat.as_str();
    let top = cat == "all" && query.is_empty() && folder.is_none();
    let list: Vec<Voice> = st
        .voices_shown()
        .iter()
        .filter_map(|id| st.voice(id))
        .filter(|v| match cat {
            "all" => true,
            "favorites" => st.is_favorite(&v.id),
            c => v.category == c,
        })
        .filter(|v| {
            // Like a file manager: the top shows the voices in no folder, a folder its voices. A
            // category or a search on the top looks at all voices.
            if cat != "all" {
                true
            } else if query.is_empty() {
                st.voice_folder(&v.id) == folder
            } else {
                folder.is_none() || st.voice_folder(&v.id) == folder
            }
        })
        .filter(|v| {
            query.is_empty()
                || super::fold(&t_dyn(&v.name)).contains(&query)
                || super::fold(&v.name).contains(&query)
                || super::fold(&t_dyn(&v.description)).contains(&query)
                || super::fold(&t_dyn(category(&v.category).label)).contains(&query)
        })
        .collect();
    (list, top)
}

/// A click on a voice: it goes on. A click on the voice that is on turns it off, your normal
/// voice. Unless it is an AI voice that is not downloaded: then the click offers the download.
pub fn use_voice(st: &St, id: &str) {
    let on = st.config.borrow().voice == id && st.config.borrow().voice_on;
    let missing =
        st.voice(id).and_then(|v| crate::ai::model_of(&v.block_values())).is_some_and(|m| !crate::ai::ready(m));
    if on && !missing {
        st.set_voice_on(false);
    } else {
        st.set_voice(id);
    }
}

/// Opens a voice in Voicelab. A built-in voice gets a copy of your own first.
pub fn open_lab(s: &mut Ui, id: &str) {
    let builtin = s.st.voices.borrow().iter().find(|v| v.id == id).map(|v| v.builtin).unwrap_or(true);
    let target = if builtin { s.st.duplicate(id).map(|v| v.id) } else { Some(id.to_string()) };
    if let Some(target) = target {
        s.st.set_voice(&target);
        s.goto(Page::Voicelab);
        if builtin {
            s.toast(t("Saved a copy in Voicelab. Change it as you like."));
        }
        s.lab.open(&s.st, &target);
    }
}

/// Shows the voice in use: its folder opens, and its card takes the focus.
pub fn show_current(s: &mut Ui) {
    let id = s.st.config.borrow().voice.clone();
    let folder = s.st.voice_folder(&id);
    if s.voices.cat == "all" && s.voices.board.folder != folder {
        s.voices.board.open(folder);
    }
    s.app.focus = Some(format!("voice-{id}"));
}

pub fn pick_all(s: &mut Ui) {
    let ids: Vec<String> = shown(s).0.into_iter().map(|v| v.id).collect();
    if s.voices.board.all_of(&ids) {
        s.voices.board.picks.clear();
    } else {
        for id in ids {
            if !s.voices.board.picked(&id) {
                s.voices.board.picks.push(id);
            }
        }
    }
}

/// Deletes the picked voices of your own. False when none were picked.
pub fn delete_picks(s: &mut Ui) -> bool {
    if s.voices.board.picks.is_empty() {
        return false;
    }
    let own: Vec<String> = s
        .voices
        .board
        .in_order(&s.st, Shelf::Voices)
        .into_iter()
        .filter(|id| s.st.voice(id).is_some_and(|v| !v.builtin))
        .collect();
    s.st.delete_customs(&own);
    s.voices.board.picks.clear();
    true
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal) -> El {
    let st = &s.st;
    let tools = header(s, p);
    let chips = chips(s, p);
    let (list, top) = shown(s);
    let ids: Vec<String> = list.iter().map(|v| v.id.clone()).collect();
    let first_match = (!s.voices.search.text.trim().is_empty()).then(|| ids.first().cloned()).flatten();

    let mut grid = el().key("voice-grid").role("grid").focus_group().w_full().auto_fill_columns(124.0).gap(16.0);
    let cols = cx.layout_size("voice-grid").map_or(4, |[w, _]| ((w + 16.0) / 140.0) as usize);
    let mut count = 0;
    if top {
        for name in st.config.borrow().voice_folders.iter() {
            let (inside, icons_of) = folder_contents(st, name);
            grid = grid.child(
                board::folder_tile(s, p, Shelf::Voices, name, &inside, (0.0, 156.0), &icons_of)
                    .w_full()
                    .enter_delay(motion::stagger(count, cols)),
            );
            count += 1;
        }
    }
    for v in &list {
        grid = grid.child(
            card(s, p, v, &ids, first_match.as_deref() == Some(&v.id)).enter_delay(motion::stagger(count, cols)),
        );
        count += 1;
    }
    let body = if count == 0 {
        if s.voices.board.folder.is_some() && s.voices.search.text.is_empty() {
            board::empty(
                p,
                s,
                "open-file-folder",
                t("Nothing in this folder yet"),
                t("Drag voices onto the folder, or pick some with Ctrl+click and move them here."),
            )
        } else {
            board::empty(p, s, "magnifying-glass-tilted-left", t("No voices found"), t("Try another word or category."))
        }
    } else {
        grid
    };
    let scroll = col()
        .key("voice-scroll")
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(16.0)
        .px(20.0)
        .pt(6.0)
        .pb(24.0)
        .child(body)
        .on_secondary_press(|s: &mut Ui, press: rune::PointerPress, _tx: &mut Tx| free_menu(s, press));

    let mut left = col().key("voices-left").grow(1.0).min_w(0.0).h_full().child(chips);
    if let Some(path) = board::path_bar(s, p, Shelf::Voices, t("All voices"), t("Back to all voices (Backspace)")) {
        left = left.child(path);
    }
    left = left.child(scroll);
    if !s.voices.board.picks.is_empty() {
        left = left.child(picks_bar(s, p));
    }
    col()
        .key("voices-page")
        .w_full()
        .h_full()
        .child(tools)
        .child(row().w_full().grow(1.0).min_h(0.0).child(left).child(detail(s, cx, p)))
}

/// The tools at the top: search, random voice and Find AI voices.
fn header(s: &Ui, p: &Pal) -> El {
    let st = &s.st;
    let search = widgets::search_field(
        p,
        "voice-search",
        &s.voices.search,
        t("Search voices"),
        |s: &mut Ui| &mut s.voices.search,
        |_s: &mut Ui, _tx: &mut Tx| {},
        // Enter uses the first match and leaves the search as it is.
        |s: &mut Ui, _tx: &mut Tx| {
            if let Some(v) = shown(s).0.first() {
                use_voice(&s.st, &v.id);
            }
        },
    );
    let mut r = row().key("voice-tools").h(64.0).px(20.0).gap(10.0).center_y().child(search);
    if st.config.borrow().random_voice_button {
        let fav = st.config.borrow().random_favorites;
        let (icon, label, key) =
            if fav { ("star", t("Random favorite"), "Shift+R") } else { ("shuffle", t("Random voice"), "R") };
        let main = widgets::button(p, "random-voice", Some(icon), label, Kind::Normal)
            .help(with_key(label, key))
            .radius(12.0)
            .on_press(move |s: &mut Ui| {
                if !s.st.random_voice(fav) && fav {
                    s.toast(t("Star two voices or more first"));
                }
            });
        let arrow = widgets::button(p, "random-mode", Some("chevron-down"), "", Kind::Normal)
            .label(t("Random voice").to_string())
            .on_press(|s: &mut Ui| {
                let fav = s.st.config.borrow().random_favorites;
                let set = |on: bool| {
                    move |s: &mut Ui, _: &mut Tx| {
                        s.st.config.borrow_mut().random_favorites = on;
                        s.st.save_later();
                        if !s.st.random_voice(on) && on {
                            s.toast(t("Star two voices or more first"));
                        }
                    }
                };
                widgets::open_menu(
                    s,
                    At::Below("random-mode".into()),
                    vec![
                        Item::new("shuffle", with_key(t("Random voice"), "R"), set(false)).checked(!fav),
                        Item::new("star", with_key(t("Random favorite"), "Shift+R"), set(true)).checked(fav),
                    ],
                );
            });
        r = r.child(row().gap(2.0).child(main).child(arrow));
    }
    r.child(
        widgets::button(p, "find-voices", Some("search"), t("Find AI voices"), Kind::Normal)
            .help(t("Find AI voices on Hugging Face").to_string())
            .on_press(|s: &mut Ui| super::find_voices::open(s, "")),
    )
    .child(el().grow(1.0).h_full().window_drag())
}

/// The category chips. A click on the one you are in goes back to All.
fn chips(s: &Ui, p: &Pal) -> El {
    let st = &s.st;
    let has_custom = st.voices.borrow().iter().any(|v| !v.builtin);
    let mut list: Vec<(&str, String)> = vec![("all", t("All").into()), ("favorites", t("Favorites").into())];
    if has_custom {
        list.push(("custom", t("My voices").into()));
    }
    for c in CATEGORIES.iter().filter(|c| c.id != "custom") {
        list.push((c.id, t_dyn(c.label)));
    }
    let current = if !has_custom && s.voices.cat == "custom" { "all" } else { s.voices.cat.as_str() };
    let mut r = row().key("voice-chips").role("radiogroup").focus_group().flex_wrap().px(20.0).pb(12.0).gap(8.0);
    for (id, name) in list {
        let on = id == current;
        let id_s = id.to_string();
        r = r.child(
            widgets::chip(p, format!("chip-{id}"), &name, cat_color(id), on, (id == "favorites").then_some("star"))
                .on_press(move |s: &mut Ui| {
                    let next = if s.voices.cat == id_s && id_s != "all" { "all".to_string() } else { id_s.clone() };
                    s.voices.cat = next;
                    // A category leaves the folder: it looks at all voices.
                    s.voices.board.open(None);
                }),
        );
    }
    r
}

/// A voice card in the grid, which you can drag. While dragged, it fades in its place.
fn card(s: &Ui, p: &Pal, v: &Voice, shown: &[String], first: bool) -> El {
    let mut c = face(s, p, v, shown, first);
    if s.voices.board.drag.as_ref().is_some_and(|d| d.ids.contains(&v.id)) {
        c = c.opacity(board::DRAGGED);
    }
    board::draggable(c, Shelf::Voices, Tile::Item(v.id.clone()))
}

/// The cards under the pointer while dragging, on top of the window.
pub fn ghost(s: &Ui, p: &Pal) -> Option<El> {
    let dr = s.voices.board.drag.as_ref()?;
    let face_of = |id: &String| s.st.voice(id).map(|v| face(s, p, &v, &[], false));
    let front = match &dr.folder {
        Some(name) => {
            let (inside, icons_of) = folder_contents(&s.st, name);
            board::folder_face(s, p, Shelf::Voices, name, &inside, (0.0, dr.size[1]), &icons_of).w_full()
        }
        None => face_of(dr.front_first().next()?)?,
    };
    let behind = dr.front_first().skip(1).take(2).filter_map(face_of).collect();
    Some(board::drag_ghost(p, dr, front, behind))
}

/// The voices in a folder, and the pictures of the first three.
fn folder_contents(st: &St, name: &str) -> (Vec<String>, Vec<String>) {
    let inside: Vec<String> =
        st.voices_shown().into_iter().filter(|id| st.voice_folder(id).as_deref() == Some(name)).collect();
    let icons_of = inside.iter().take(3).filter_map(|id| st.voice(id).map(|v| v.icon)).collect();
    (inside, icons_of)
}

/// A voice card without its drag, also for what hangs under the pointer.
fn face(s: &Ui, p: &Pal, v: &Voice, shown: &[String], first: bool) -> El {
    let st = &s.st;
    let c = st.config.borrow();
    let active = c.voice == v.id;
    let on = c.voice_on;
    drop(c);
    let color = cat_color(&v.category);
    let fav = st.is_favorite(&v.id);
    let picked = s.voices.board.picked(&v.id);
    let target = s.voices.board.drag.as_ref().and_then(|d| d.target.as_ref());
    let tile = Tile::Item(v.id.clone());
    let model = crate::ai::model_of(&v.block_values());
    let ai_off = model.is_some() && !crate::ai::usable();
    let ai_get = model.is_some_and(|m| crate::ai::usable() && !crate::ai::ready(m));
    let mut tip = t_dyn(&v.description);
    if ai_off {
        tip = format!(
            "{tip}\n{}",
            t("AI voices need an NVIDIA or AMD graphics card, or Run on the processor in Settings.")
        );
    } else if ai_get {
        tip = format!("{tip}\n{}", t("Not downloaded yet. Pick the voice to get it."));
    }
    let id = v.id.clone();
    let shown_ids = shown.to_vec();

    let key = format!("voice-{}", v.id);
    let mut card = el()
        .key(key.clone())
        .role("button")
        .label(t_dyn(&v.name))
        .checked(active && on)
        .focusable(true)
        .w_full()
        .h(156.0)
        .radius(20.0)
        .fill(p.card)
        .gradient(color.alpha(if p.dark { 0.10 } else { 0.08 }), Color::TRANSPARENT)
        .border(1.0, p.line)
        .hover_fill(p.card_hover)
        .bouncy(0.96)
        .motion(motion::POP)
        .opacity(if ai_off { 0.5 } else { 1.0 });
    if !tip.trim().is_empty() {
        card = card.help(tip.trim().to_string());
    }
    if active {
        card = card.border(if on { 2.0 } else { 1.5 }, if on { color } else { color.alpha(0.45) });
        if on {
            card = card
                .box_shadow(rune::Shadow { y: 6.0, blur: 26.0, color: color.alpha(0.35), ..Default::default() })
                .radial_gradient([0.5, 0.35], 110.0, [(0.0, color.alpha(0.22)), (1.0, Color::TRANSPARENT)]);
        }
    } else if picked {
        card = card.border(2.0, p.accent);
    } else if first {
        card = card.border(1.5, p.accent.alpha(0.7));
    }
    let content = col()
        .w_full()
        .h_full()
        .pt(18.0)
        .gap(10.0)
        .items_center()
        .child(widgets::lift_pic(
            &s.lifts,
            &key,
            s.pics.view(&v.icon, 74.0).scale(if active && on { 1.06 } else { 1.0 }).scale_motion(motion::POP),
        ))
        .child(text(t_dyn(&v.name)).font(ty::LABEL).color(p.text).truncate().max_w(128.0).a11y_hidden());
    card = card.child(content);

    // The star, top right: always for favorites, else on hover.
    let star_id = v.id.clone();
    card = card.child(
        el().key("star")
            .role("button")
            .label(if fav { t("Remove from favorites") } else { t("Add to favorites") }.to_string())
            .absolute(0.0, 0.0)
            .pin(None, Some(6.0), Some(6.0), None)
            .size(30.0, 30.0)
            .radius(15.0)
            .center()
            .hover_fill(p.card_hover)
            .group_opacity(if fav { 1.0 } else { 0.0 }, 1.0)
            .child(icons::line("star", 16.0, if fav { super::theme::rgb(0xffc83d) } else { p.dim }).a11y_hidden())
            .on_press(move |s: &mut Ui| s.st.toggle_favorite(&star_id)),
    );
    card = card.hover_group();
    // Marks in the corner: your own, AI, changed by you. Then the shortcut.
    let mut marks = row().gap(4.0).center_y();
    if !v.builtin {
        marks = marks.child(icons::line("user", 12.0, p.dim).help(t("Your own voice").to_string()));
    }
    if model.is_some() {
        marks = marks.child(
            el().h(18.0)
                .px(5.0)
                .radius(5.0)
                .center()
                .fill(p.accent.alpha(0.2))
                .child(text(t("AI").to_string()).font(ty::KEY).color(p.accent_text)),
        );
    }
    if st.is_tweaked(&v.id) {
        marks = marks.child(
            icons::line("sliders-horizontal", 12.0, p.accent_text).help(t("You changed this voice").to_string()),
        );
    }
    let mut corner = col().absolute(10.0, 10.0).gap(4.0).items_start();
    if !picked {
        corner = corner.child(marks);
        if let Some(k) = keys::shown(st, &format!("voice:{}", v.id)) {
            corner = corner.child(widgets::keycaps(p, &k));
        }
    }
    card = card.child(corner);
    if ai_get {
        card = card.child(
            el().absolute(0.0, 0.0)
                .pin(None, Some(42.0), Some(10.0), None)
                .child(icons::line("download", 16.0, p.accent_text))
                .inert(),
        );
    }
    if picked {
        card = card.child(board::check_mark(p));
    }
    if let Some(mark) = board::landing(p, target, &tile) {
        card = card.child(mark);
    }
    let menu_id = v.id.clone();
    card = card
        .on_press_tx(move |s: &mut Ui, tx: &mut Tx| {
            if board::pick_click(s, Shelf::Voices, &id, &shown_ids, tx) {
                return;
            }
            use_voice(&s.st, &id);
        })
        .on_secondary_press(move |s: &mut Ui, press: rune::PointerPress, _tx: &mut Tx| {
            card_menu(s, &menu_id, At::Point(press.x, press.y))
        })
        .transition(motion::card())
        .transition_motion(motion::POP, motion::SNAP_EXIT);
    widgets::lift(&s.lifts, &key, card)
}

/// The right-click menu of a voice card.
fn card_menu(s: &mut Ui, id: &str, at: At) {
    let Some(v) = s.st.voice(id) else { return };
    let fav = s.st.is_favorite(id);
    let key = format!("voice:{id}");
    let has_key = keys::shown(&s.st, &key).is_some();
    let (id1, id2, id3) = (id.to_string(), id.to_string(), id.to_string());
    let name = t_dyn(&v.name);
    let mut items = vec![
        Item::new("star", if fav { t("Remove from favorites") } else { t("Add to favorites") }, move |s, _| {
            s.st.toggle_favorite(&id1)
        }),
        Item::new("flask-conical", t("Customize"), move |s, _| open_lab(s, &id2)),
        Item::new("keyboard", if has_key { t("Change shortcut") } else { t("Add shortcut") }, move |s, _| {
            keys::record(s, &key, &name)
        }),
    ];
    // Only your own voices, like ones found on Hugging Face. Undo brings it back.
    if !v.builtin {
        items.push(Item::Separator);
        items.push(
            Item::new("trash-2", t("Delete"), move |s, _| s.st.delete_customs(std::slice::from_ref(&id3))).danger(),
        );
    }
    widgets::open_menu(s, at, items);
}

/// A right click on free space: things for all voices.
fn free_menu(s: &mut Ui, press: rune::PointerPress) {
    let ids: Vec<String> = shown(s).0.into_iter().map(|v| v.id).collect();
    let mut items = vec![board::new_folder_item(Shelf::Voices)];
    if !s.voices.board.all_of(&ids) {
        items.push(Item::new("list-checks", t("Select all"), |s, _| pick_all(s)));
    }
    if !s.voices.board.picks.is_empty() {
        items.push(Item::new("x", t("Deselect all"), |s, _| s.voices.board.picks.clear()));
    }
    items.push(Item::Separator);
    items.push(Item::new("plus", t("New voice"), |s, _| super::voicelab::new_voice(s)));
    items.push(Item::new("file-up", t("Import a voice"), |_s, tx| super::voicelab::import_dialog(tx)));
    items.push(Item::new("shuffle", t("Random voice"), |s, _| {
        s.st.random_voice(false);
    }));
    if s.st.config.borrow().favorites.len() >= 2 {
        items.push(Item::new("star", t("Random favorite"), |s, _| {
            s.st.random_voice(true);
        }));
    }
    items.push(if s.st.config.borrow().voices_by_name {
        Item::new("list-ordered", t("Your own order"), |s, _| s.st.set_voices_by_name(false))
    } else {
        Item::new("arrow-down-a-z", t("Sort by name"), |s, _| s.st.set_voices_by_name(true))
    });
    widgets::open_menu(s, At::Point(press.x, press.y), items);
}

fn picks_bar(s: &Ui, p: &Pal) -> El {
    let st = &s.st;
    let b = &s.voices.board;
    let ids: Vec<String> = shown(s).0.into_iter().map(|v| v.id).collect();
    let all = b.all_of(&ids);
    let favs = !b.picks.is_empty() && b.picks.iter().all(|id| st.is_favorite(id));
    let own = b.picks.iter().any(|id| st.voice(id).is_some_and(|v| !v.builtin));
    let mut buttons = vec![
        widgets::button(p, "picks-all", None, if all { t("Deselect all") } else { t("Select all") }, Kind::Flat)
            .help(with_key(t("Select all"), "A"))
            .on_press(|s: &mut Ui| pick_all(s)),
        widgets::button(
            p,
            "picks-star",
            Some("star"),
            if favs { t("Remove from favorites") } else { t("Add to favorites") },
            Kind::Flat,
        )
        .on_press(|s: &mut Ui| {
            let ids = s.voices.board.picks.clone();
            let all = ids.iter().all(|id| s.st.is_favorite(id));
            s.st.set_favorites(&ids, !all);
        }),
        widgets::button(p, "picks-move", Some("folder"), t("Move to folder"), Kind::Normal)
            .on_press(|s: &mut Ui| board::move_to_menu(s, Shelf::Voices, At::Below("picks-move".into()))),
    ];
    if own {
        buttons.push(
            widgets::button(p, "picks-delete", Some("trash-2"), t("Delete"), Kind::Danger)
                .help(t("Deletes your own voices among them. The built-in ones stay.").to_string())
                .on_press(|s: &mut Ui| {
                    delete_picks(s);
                }),
        );
    }
    board::picks_bar(p, Shelf::Voices, b.picks.len(), buttons)
}

/// The selected voice: the orb, name, its main settings.
fn detail(s: &Ui, cx: &mut Cx<Ui>, p: &Pal) -> El {
    let st = &s.st;
    let v = st.current();
    let cat = category(&v.category);
    let color = cat_color(&v.category);
    let fav = st.is_favorite(&v.id);
    let about =
        if v.description.is_empty() { t("Made by you in Voicelab.").to_string() } else { t_dyn(&v.description) };
    let fav_id = v.id.clone();
    let lab_id = v.id.clone();

    let name_row = row()
        .gap(6.0)
        .center()
        .child(el().w(32.0))
        .child(text(t_dyn(&v.name)).font(ty::BIG).color(p.text).wrap().align(rune::Align::Center))
        .child(
            el().key("detail-fav")
                .role("button")
                .label(if fav { t("Remove from favorites") } else { t("Add to favorites") }.to_string())
                .help(if fav { t("Remove from favorites") } else { t("Add to favorites") }.to_string())
                .size(32.0, 32.0)
                .radius(16.0)
                .center()
                .hover_fill(p.card_hover)
                .child(icons::line("star", 18.0, if fav { super::theme::rgb(0xffc83d) } else { p.dim }))
                .on_press(move |s: &mut Ui| s.st.toggle_favorite(&fav_id)),
        );

    let mut inner = col()
        .w_full()
        .px(22.0)
        .pt(18.0)
        .pb(24.0)
        .gap(6.0)
        .items_center()
        .child(orb(s, p, &v, color))
        .child(
            col()
                .key(format!("detail-head-{}", v.id))
                .w_full()
                .gap(6.0)
                .items_center()
                .child(text(t_dyn(cat.label).to_uppercase()).font(ty::CAPTION).color(color).mt(6.0))
                .child(name_row)
                .child(text(about).font(ty::BODY).color(p.dim).wrap().align(rune::Align::Center).max_w(280.0))
                .transition(Transition::blur_replace())
                .transition_motion(motion::SETTLE, motion::SNAP_EXIT),
        )
        .child(
            col()
                .w_full()
                .mt(12.0)
                .gap(8.0)
                .child(
                    widgets::button(p, "detail-lab", Some("flask-conical"), t("Customize"), Kind::Normal)
                        .w_full()
                        .h(42.0)
                        .on_press(move |s: &mut Ui| open_lab(s, &lab_id)),
                )
                .child(keys::button(s, p, &format!("voice:{}", v.id), &t_dyn(&v.name)).w_full()),
        )
        .child(row().w_full().mt(18.0).child(text(t("Voice settings").to_string()).font(ty::HEADING).color(p.text)));
    if st.is_tweaked(&v.id) {
        let id = v.id.clone();
        inner = inner.child(
            row()
                .key("detail-tweaked")
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(8.0)
                .center_y()
                .radius(14.0)
                .fill(p.accent.alpha(0.12))
                .border(1.0, p.accent.alpha(0.3))
                .child(icons::line("sliders-horizontal", 16.0, p.accent_text))
                .child(text(t("Changed by you").to_string()).font(ty::LABEL).color(p.text).grow(1.0).wrap())
                .child(
                    widgets::button(p, "detail-reset", Some("rotate-ccw"), t("Reset"), Kind::Primary)
                        .h(32.0)
                        .help(t("Back to how the voice comes").to_string())
                        .on_press(move |s: &mut Ui| s.st.reset_voice(&id)),
                )
                .transition(Transition::opacity()),
        );
    }
    inner = inner.child(params(s, cx, p, &v));
    let note = if let Some(model) = crate::ai::model_of(&v.block_values()) {
        super::ai::status_text(model)
    } else if v.has_background() && !st.config.borrow().background {
        t("This voice has a background sound. Turn on Background below to hear it.").to_string()
    } else {
        String::new()
    };
    if !note.is_empty() {
        inner = inner.child(text(note).font(ty::SMALL).color(p.dim).wrap().w_full().mt(10.0));
    }
    col()
        .key("voice-detail")
        .w(330.0)
        .h_full()
        .min_h(0.0)
        .mr(12.0)
        .mb(8.0)
        .radius(22.0)
        .fill(p.panel)
        .border(1.0, p.line)
        .clip_rounded(22.0)
        .child(col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(inner))
}

/// The big circle with the voice's picture. Its rings breathe with your voice.
fn orb(s: &Ui, p: &Pal, v: &Voice, color: Color) -> El {
    let size = 210.0;
    let ring = |d: f32, a: f32| {
        el().key(format!("ring-{d}"))
            .absolute((size - d) / 2.0, (size - d) / 2.0)
            .size(d, d)
            .radius(d / 2.0)
            .border(1.5, color.alpha(a))
            .live_scale(s.meters.orb.smooth(rune::Spring::new(0.16, 0.0)))
            .a11y_hidden()
    };
    let (n, at) = s.voices.ripple;
    let mut orb = el().key("orb").size(size, size);
    if s.now - at < 1.0 {
        orb = orb.child(
            el().key(format!("ripple-{n}"))
                .absolute(0.0, 0.0)
                .size(size, size)
                .radius(size / 2.0)
                .border(3.0, color.alpha(0.8))
                .box_shadow(rune::Shadow { blur: 16.0, color: color.alpha(0.5), ..Default::default() })
                .sequence(rune::Sequence::new(RIPPLE))
                .inert()
                .a11y_hidden(),
        );
    }
    orb.child(
        el().key("halo")
            .absolute(0.0, 0.0)
            .size(size, size)
            .radial_gradient(
                [0.5, 0.5],
                size / 2.0,
                [(0.0, color.alpha(0.45)), (0.6, color.alpha(0.12)), (1.0, Color::TRANSPARENT)],
            )
            .a11y_hidden(),
    )
    .child(ring(size - 6.0, 0.35))
    .child(ring(size - 28.0, 0.5))
    .child(
        el().key(format!("orb-{}", v.id))
            .absolute((size - 130.0) / 2.0, (size - 130.0) / 2.0)
            .size(130.0, 130.0)
            .radius(65.0)
            .center()
            .fill(if p.dark { Color::BLACK.alpha(0.25) } else { Color::WHITE.alpha(0.5) })
            .radial_gradient([0.5, 0.3], 90.0, [(0.0, color.alpha(0.5)), (1.0, color.alpha(0.12))])
            .box_shadow(rune::Shadow { y: 8.0, blur: 30.0, color: color.alpha(0.45), ..Default::default() })
            .child(s.pics.view(&v.icon, 100.0))
            // The new picture pops in, the old one grows a little and fades away.
            .transition(Transition::asymmetric(
                Transition::scale(0.6).allow_small_scale(),
                Transition::scale(1.1).combined(Transition::blur(2.0)),
            ))
            .transition_motion(motion::MORPH, motion::SNAP_EXIT),
    )
}

/// The main settings of a voice, each with the way back when you changed it.
fn params(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, v: &Voice) -> El {
    let original = s.st.original(&v.id);
    let mut c = col().key("detail-params").w_full().gap(8.0).mt(4.0);
    let mut any = false;
    for (bi, b) in v.blocks.iter().enumerate() {
        let Some(spec) = blocks::find(&b.kind) else { continue };
        if !b.enabled {
            continue;
        }
        let values = b.values();
        let first = original.as_ref().and_then(|o| o.blocks.get(bi)).filter(|o| o.kind == b.kind).map(|o| o.values());
        for (pi, ps) in spec.params.iter().enumerate() {
            if !ps.main {
                continue;
            }
            any = true;
            let was = first.as_ref().and_then(|f| f.get(pi).copied());
            let id = v.id.clone();
            let key = ps.key;
            c = c.child(param_row(
                s,
                cx,
                p,
                &format!("p-{}-{bi}-{key}", v.id),
                ps,
                values[pi],
                was,
                move |s: &mut Ui, value: f32| s.st.set_param(&id, bi, key, value),
            ));
        }
    }
    if !any {
        c = c.child(text(t("This voice has nothing to adjust.").to_string()).font(ty::BODY).color(p.dim));
    }
    c
}

/// The place of a value on a slider, from 0 to 1. Log sliders run on log(value).
pub fn to_frac(p: &ParamSpec, v: f32) -> f32 {
    let (lo, hi, x) =
        if p.log { (p.min.max(1e-3).ln(), p.max.max(1e-3).ln(), v.max(1e-3).ln()) } else { (p.min, p.max, v) };
    if hi > lo { ((x - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 }
}

pub fn from_frac(p: &ParamSpec, f: f32) -> f32 {
    let v = if p.log {
        let (lo, hi) = (p.min.max(1e-3).ln(), p.max.max(1e-3).ln());
        (lo + f * (hi - lo)).exp()
    } else {
        p.min + f * (p.max - p.min)
    };
    let v = match (p.kind, p.unit) {
        (PKind::Int, _) | (_, blocks::Unit::Semitones) => v.round(),
        _ => v,
    };
    blocks::drag_value(p, p.clamp(v))
}

/// A labelled slider (or switch, or choice) for one parameter. `was` is the value the voice
/// comes with: a changed one gets a blue frame and a way back.
#[allow(clippy::too_many_arguments)]
pub fn param_row(
    s: &Ui,
    _cx: &mut Cx<Ui>,
    p: &Pal,
    key: &str,
    ps: &'static ParamSpec,
    value: f32,
    was: Option<f32>,
    set: impl Fn(&mut Ui, f32) + Clone + 'static,
) -> El {
    let changed = was.is_some_and(|w| (w - value).abs() > 1e-4);
    let mut top = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(text(t_dyn(ps.label)).font(ty::LABEL).color(p.text).grow(1.0).truncate());
    if let (true, Some(w)) = (changed, was) {
        let set = set.clone();
        top = top.child(
            el().key(format!("{key}-undo"))
                .role("button")
                .label(fill(t("Back to {}"), &[&t_dyn(&blocks::format_value(ps, w))]))
                .help(fill(t("Back to {}"), &[&t_dyn(&blocks::format_value(ps, w))]))
                .size(26.0, 26.0)
                .radius(13.0)
                .center()
                .hover_fill(p.card_hover)
                .child(icons::line("rotate-ccw", 14.0, p.accent_text))
                .on_press(move |s: &mut Ui| set(s, w)),
        );
    }
    let mut row_el = col()
        .key(key.to_string())
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(4.0)
        .radius(14.0)
        .fill(p.card)
        .border(1.0, if changed { p.accent.alpha(0.6) } else { p.line });
    match ps.kind {
        PKind::Toggle => {
            let on = value >= 0.5;
            let set = set.clone();
            top = top.child(
                widgets::switch(p, format!("{key}-switch"), on, &t_dyn(ps.label))
                    .on_press(move |s: &mut Ui| set(s, if on { 0.0 } else { 1.0 })),
            );
            row_el = row_el.child(top);
        }
        PKind::Choice(_) | PKind::Model => {
            let names: Vec<String> = match ps.kind {
                PKind::Choice(list) => list.iter().map(|c| t_dyn(c)).collect(),
                _ => crate::ai::models().iter().map(|m| t_dyn(m.name)).collect(),
            };
            let current = names.get(value as usize).cloned().unwrap_or_default();
            let dd_key = format!("{key}-choice");
            let set = set.clone();
            let k2 = dd_key.clone();
            top = top.child(widgets::dropdown(p, &dd_key, &current).on_press(move |s: &mut Ui| {
                let items = names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        let set = set.clone();
                        Item::choice(n.clone(), i == value as usize, move |s, _| set(s, i as f32))
                    })
                    .collect();
                widgets::open_menu(s, At::Below(k2.clone()), items);
            }));
            row_el = row_el.child(top);
        }
        PKind::Float | PKind::Int => {
            let frac = s.slid(key, to_frac(ps, value));
            let shown = if s.sliding.as_ref().is_some_and(|(k, _)| k == key) { from_frac(ps, frac) } else { value };
            top = top.child(super::settings::value_label(s, p, key, ps, shown, set.clone()));
            let mut notches = vec![to_frac(ps, ps.default)];
            notches.extend(was.map(|w| to_frac(ps, w)));
            if !ps.log && ps.min < 0.0 && ps.max > 0.0 {
                notches.push(to_frac(ps, 0.0));
            }
            if matches!(ps.unit, blocks::Unit::Percent) {
                notches.push(to_frac(ps, 0.5));
            }
            let wheel_set = set.clone();
            let slider = widgets::slider(
                p,
                format!("{key}-slider"),
                &t_dyn(ps.label),
                frac,
                &notches,
                move |s: &mut Ui, f: f32, done: bool, _tx: &mut Tx| {
                    let v = from_frac(ps, f);
                    // While you drag, the voice follows, unless Settings says to wait until you let go.
                    if done || s.st.config.borrow().live_sliders {
                        set(s, v);
                    }
                },
            );
            let slider = slider.on_wheel(move |s: &mut Ui, e: rune::WheelEvent, _tx: &mut Tx| {
                if !s.st.config.borrow().wheel_sliders || e.precise {
                    return false;
                }
                let dir = widgets::wheel_dir(&e);
                if dir == 0.0 {
                    return false;
                }
                wheel_set(s, blocks::wheel_notch(ps, value, dir, was));
                true
            });
            row_el = row_el.child(top).child(slider);
        }
    }
    row_el
}
