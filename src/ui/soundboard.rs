//! The soundboard page: big pads that play sounds into your microphone, folders, the deck under
//! them, and Find sounds on the right.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rune::{Color, Cx, El, FileDialogOptions, Key, ScrollSpec, TextEdit, Transition, Tween, Tx, col, el, row, text};

use super::board::{self, Shelf, Tile};
use super::dialogs::Dialog;
use super::theme::{Pal, motion, ty};
use super::widgets::{self, At, Bouncy, Item, Kind};
use super::{Ui, find_sounds, icons, keys, with_key};
use crate::i18n::{fill, t, t_dyn};
use crate::soundboard::{PlayMode, Sound};
use crate::state::{St, all_paused};

pub struct SoundsUi {
    pub search: TextEdit,
    pub board: board::Board,
    pub find: find_sounds::Finder,
    /// Find sounds shows on the right.
    pub find_open: bool,
}

impl SoundsUi {
    pub fn new(_st: &St) -> SoundsUi {
        SoundsUi {
            search: TextEdit::new(""),
            board: board::Board::default(),
            find: find_sounds::Finder::default(),
            find_open: false,
        }
    }
}

/// The sounds the grid shows, and whether the folders show: like a file manager, the top shows
/// the folders and the sounds in none, a folder its sounds. A search on the top looks in all
/// folders.
fn shown(s: &Ui) -> (Vec<Sound>, bool) {
    let words: Vec<String> = super::fold(s.sounds.search.text.trim()).split_whitespace().map(String::from).collect();
    let folder = s.sounds.board.folder.clone();
    let top = folder.is_none() && words.is_empty();
    let list =
        s.st.sounds_shown()
            .into_iter()
            .filter(|x| x.folder == folder || (folder.is_none() && !words.is_empty()))
            .filter(|x| {
                let name = super::fold(&format!("{} {}", t_dyn(&x.name), x.name));
                words.iter().all(|w| name.contains(w.as_str()))
            })
            .collect();
    (list, top)
}

/// Opens the file chooser to add sounds.
pub fn add_files(tx: &mut Tx) {
    let options = FileDialogOptions { title: t("Add sounds").to_string(), ..Default::default() }
        .filter(t("Audio files"), &["mp3", "ogg", "oga", "opus", "flac", "wav", "m4a", "aac", "webm", "mp4"]);
    tx.open_files(options, |s: &mut Ui, result, _tx: &mut Tx| {
        if let Ok(Some(paths)) = result {
            s.st.import_files(paths);
        }
    });
}

/// Searches MyInstants for these words, in the panel on the right.
pub fn find_online(s: &mut Ui, words: &str) {
    s.sounds.find_open = true;
    s.sounds.find.search_for(&s.st, words);
}

pub fn pick_all(s: &mut Ui) {
    let ids: Vec<String> = shown(s).0.into_iter().map(|x| x.id).collect();
    if s.sounds.board.all_of(&ids) {
        s.sounds.board.picks.clear();
    } else {
        for id in ids {
            if !s.sounds.board.picked(&id) {
                s.sounds.board.picks.push(id);
            }
        }
    }
}

/// Removes the picked sounds. False when none were picked.
pub fn delete_picks(s: &mut Ui) -> bool {
    if s.sounds.board.picks.is_empty() {
        return false;
    }
    let ids = s.sounds.board.in_order(&s.st, Shelf::Sounds);
    s.sounds.board.picks.clear();
    s.st.remove_sounds(&ids);
    true
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal) -> El {
    let st = &s.st;
    let (list, top) = shown(s);
    let ids: Vec<String> = list.iter().map(|x| x.id.clone()).collect();
    let query = s.sounds.search.text.trim().to_string();
    let first = (!query.is_empty()).then(|| ids.first().cloned()).flatten();

    let mut grid = el().key("sound-grid").role("grid").focus_group().w_full().auto_fill_columns(136.0).gap(board::GAP);
    let cols = cx.layout_size("sound-grid").map_or(4, |[w, _]| ((w + 16.0) / 152.0) as usize);
    let mut count = 0;
    if top {
        for name in st.library.borrow().folders.iter() {
            let (inside, icons_of) = folder_contents(st, name);
            grid = grid.child(
                board::folder_tile(s, p, Shelf::Sounds, name, &inside, (0.0, 152.0), &icons_of)
                    .w_full()
                    .enter_delay(motion::stagger(count, cols)),
            );
            count += 1;
        }
    }
    for x in &list {
        grid =
            grid.child(pad(s, p, x, &ids, first.as_deref() == Some(&x.id)).enter_delay(motion::stagger(count, cols)));
        count += 1;
    }
    let lib_empty = st.library.borrow().sound.is_empty() && st.library.borrow().folders.is_empty();
    let body = if lib_empty {
        board::empty(
            p,
            s,
            "speaker-high-volume",
            t("No sounds yet"),
            t("Add audio files, or drop them here. MP3, OGG, FLAC and WAV work."),
        )
        .child(
            widgets::button(p, "restore-starters", Some("undo-2"), t("Bring back the starter sounds"), Kind::Normal)
                .mt(8.0)
                .on_press(|s: &mut Ui| s.st.restore_starter_sounds()),
        )
    } else if count == 0 {
        if s.sounds.board.folder.is_some() && query.is_empty() {
            board::empty(
                p,
                s,
                "open-file-folder",
                t("Nothing in this folder yet"),
                t("Drag sounds onto the folder, or pick some with Ctrl+click and move them here."),
            )
        } else {
            let q = query.clone();
            board::empty(
                p,
                s,
                "magnifying-glass-tilted-left",
                t("No sounds found"),
                &fill(t("Nothing on your soundboard is called “{}”."), &[&query]),
            )
            .child(
                widgets::button(
                    p,
                    "ask-online",
                    Some("search"),
                    &fill(t("Search MyInstants for “{}”"), &[&query]),
                    Kind::Primary,
                )
                .mt(8.0)
                .on_press(move |s: &mut Ui| find_online(s, &q)),
            )
        }
    } else {
        grid
    };
    let scroll = col()
        .key("sound-scroll")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(16.0)
        .px(20.0)
        .pt(8.0)
        .pb(24.0)
        .child(body)
        .on_secondary_press(|s: &mut Ui, press: rune::PointerPress, _tx: &mut Tx| {
            free_menu(s, At::Point(press.x, press.y))
        });

    let mut left = col().key("sounds-left").grow(1.0).min_w(0.0).h_full();
    if st.discord_listens() && !st.config.borrow().discord_tip {
        left = left.child(discord_banner(p));
    }
    if let Some(path) = board::path_bar(s, p, Shelf::Sounds, t("All sounds"), t("Back to all sounds (Backspace)")) {
        left = left.child(path);
    }
    left = left.child(scroll);
    if !s.sounds.board.picks.is_empty() {
        left = left.child(picks_bar(s, p));
    }
    left = left.child(deck(s, cx, p));

    let mut content = row().w_full().grow(1.0).min_h(0.0).child(left);
    if s.sounds.find_open {
        content = content.child(find_sounds::panel(s, cx, p));
    }
    col().key("sounds-page").w_full().h_full().child(header(s, p)).child(content)
}

fn header(s: &Ui, p: &Pal) -> El {
    let search = widgets::search_field(
        p,
        "sound-search",
        &s.sounds.search,
        t("Search sounds"),
        |s: &mut Ui| &mut s.sounds.search,
        |_s: &mut Ui, _tx: &mut Tx| {},
        // Enter plays the first match and leaves the search as it is, for the next one. Nothing
        // on the soundboard: Enter asks MyInstants.
        |s: &mut Ui, _tx: &mut Tx| {
            let q = s.sounds.search.text.trim().to_string();
            match shown(s).0.first() {
                Some(x) => s.st.play_sound(&x.id),
                None if !q.is_empty() => find_online(s, &q),
                None => {}
            }
        },
    );
    let open = s.sounds.find_open;
    let find = widgets::button(
        p,
        "find-sounds",
        Some("search"),
        t("Find sounds"),
        if open { Kind::Primary } else { Kind::Normal },
    )
    .role("switch")
    .checked(open)
    .help(t("Find sounds on MyInstants").to_string())
    .on_press(|s: &mut Ui| {
        s.sounds.find_open = !s.sounds.find_open;
        if s.sounds.find_open {
            s.sounds.find.opened(&s.st);
        } else {
            s.st.stop_preview();
        }
    });
    let new_stack = widgets::button(p, "new-stack", Some("chart-gantt"), t("New stack"), Kind::Normal)
        .help(t("Put sounds one after another and over each other, on one button").to_string())
        .on_press(|s: &mut Ui| super::stack::open_new(s, &[]));
    row()
        .key("sound-tools")
        .h(64.0)
        .px(20.0)
        .gap(10.0)
        .center_y()
        .child(search)
        .child(find)
        .child(new_stack)
        .child(el().grow(1.0).h_full().window_drag())
}

/// A note while Discord hears the Voicenux Microphone: Discord filters out sounds that are not
/// speech, so friends may not hear the soundboard. It goes away for good once read.
fn discord_banner(p: &Pal) -> El {
    row()
        .key("discord-banner")
        .mx(20.0)
        .mb(8.0)
        .px(14.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .radius(14.0)
        .fill(p.warn.alpha(0.12))
        .border(1.0, p.warn.alpha(0.3))
        .child(icons::line("info", 16.0, p.warn))
        .child(text(t("Discord may filter out your sounds").to_string()).font(ty::LABEL).color(p.text).grow(1.0))
        .child(
            widgets::button(p, "discord-fix", None, t("How to fix"), Kind::Normal)
                .h(32.0)
                .on_press(|s: &mut Ui| s.open_dialog(Dialog::Discord)),
        )
        .transition(Transition::opacity())
}

/// How far a playing sound is: the frame of its pad that fills, and the playhead of a stack.
/// Rune runs them on its own from where the sound was when they began, so they move smoothly
/// and the view stays as it is.
pub struct Ring {
    /// How far the sound was when the ring began, when that was on the poll clock, and how long
    /// the sound is in seconds.
    from: f32,
    at: f64,
    len: f32,
    /// Which start of the sound it shows, see [`crate::state::State::sound_starts`].
    start: u32,
    /// It stands still.
    paused: bool,
    /// Keys its line, so the line stays the same element when it turns into a dot.
    pub id: u64,
    pub trim: Tween<[f32; 2]>,
    /// The same, as a dot that runs around: how an older copy shows.
    pub dot: Tween<[f32; 2]>,
    pub head: Tween<[f32; 2]>,
}

/// How long a dot is, of the whole frame.
const DOT: f32 = 0.003;

impl Ring {
    fn new(from: f32, at: f64, len: f32, start: u32, paused: bool) -> Ring {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let w = super::stack::TILE_W;
        Ring {
            from,
            at,
            len,
            start,
            paused,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            trim: Self::run([0.0, from], [0.0, 1.0], from, len, paused),
            dot: Self::dot(from, len, paused),
            head: Self::run([from * w, 0.0], [w, 0.0], from, len, paused),
        }
    }

    /// Goes to `to` in the time the sound has left, or stays where it is.
    fn run(now: [f32; 2], to: [f32; 2], from: f32, len: f32, paused: bool) -> Tween<[f32; 2]> {
        if paused {
            return Tween::linear(now, now, Duration::ZERO);
        }
        Tween::linear(now, to, Duration::from_secs_f32(((1.0 - from) * len).max(0.0)))
    }

    fn dot(from: f32, len: f32, paused: bool) -> Tween<[f32; 2]> {
        let at = from.max(DOT);
        Self::run([at - DOT, at], [1.0 - DOT, 1.0], from, len, paused)
    }

    /// How far the sound should be by now.
    fn expected(&self, now: f64) -> f32 {
        if self.paused {
            return self.from;
        }
        (self.from + (now - self.at) as f32 / self.len.max(0.01)).min(1.0)
    }
}

/// Gives each copy of a sound that plays a ring, oldest first. Only On top shows every copy: in
/// the other modes the older one only fades out. A new start begins at 0 at once: when you click
/// fast, how far it is may still be the old one's. True when the view has to change.
pub fn follow_rings(s: &mut Ui, playing: &[(String, f32, bool)], now: f64) -> bool {
    let before = s.rings.len();
    s.rings.retain(|id, _| playing.iter().any(|(p, ..)| p == id));
    let mut changed = s.rings.len() != before;
    let overlap = s.st.sound_mode() == PlayMode::Overlap;
    let keep = if overlap { usize::MAX } else { 1 };
    for group in playing.chunk_by(|a, b| a.0 == b.0) {
        let id = &group[0].0;
        let fs: Vec<(f32, bool)> =
            group[group.len().saturating_sub(keep)..].iter().map(|(_, f, paused)| (*f, *paused)).collect();
        let start = s.st.sound_starts(id);
        let len = s.st.sound_length(id).unwrap_or(1.0);
        let rings = s.rings.entry(id.clone()).or_default();
        let fresh = |fs: &[(f32, bool)]| {
            fs.iter().map(|(f, paused)| Ring::new(*f, now, len, start, *paused)).collect::<Vec<_>>()
        };
        match rings.last().map(|r| (r.start, r.at)) {
            None => *rings = fresh(&fs),
            Some((was, _)) if was != start => {
                if !overlap {
                    rings.clear();
                } else if let Some(r) = rings.last_mut() {
                    // Its dot only starts to run now: from where the line got to.
                    r.dot = Ring::dot(r.expected(now), len, r.paused);
                }
                rings.push(Ring::new(0.0, now, len, start, false));
            }
            // Right after a start the engine may not have it yet.
            Some((_, at)) if now - at < 0.25 => continue,
            Some(_) => {
                // The oldest copies end first.
                if rings.len() > fs.len() {
                    rings.drain(..rings.len() - fs.len());
                    changed = true;
                }
                let off = rings.len() != fs.len()
                    || rings.iter().zip(&fs).any(|(r, (f, paused))| {
                        let d = (r.expected(now) - f).abs();
                        r.paused != *paused || d > 0.15 || d * r.len > 0.3
                    });
                if !off {
                    continue;
                }
                *rings = fresh(&fs);
            }
        }
        changed = true;
    }
    changed
}

/// One pad.
/// The glow of a pad while its sound plays.
const BEAT: &[rune::Beat] = &[
    rune::Beat::new(0.0).opacity(0.35),
    rune::Beat::new(0.55).opacity(1.0).easing(rune::Easing::EASE_IN_OUT),
    rune::Beat::new(1.1).opacity(0.35).easing(rune::Easing::EASE_IN_OUT),
];

/// A sound pad in the grid, which you can drag. While dragged, it fades in its place.
fn pad(s: &Ui, p: &Pal, x: &Sound, shown_ids: &[String], first: bool) -> El {
    let mut c = face(s, p, x, shown_ids, first);
    if s.sounds.board.drag.as_ref().is_some_and(|d| d.ids.contains(&x.id)) {
        c = c.opacity(board::DRAGGED);
    }
    board::draggable(c, Shelf::Sounds, Tile::Item(x.id.clone()))
}

/// The size of the picture on a pad.
pub const PIC: f32 = 58.0;

/// The pictures at the pointer while dragging, on top of the window.
pub fn ghost(s: &Ui, p: &Pal) -> Option<El> {
    let dr = s.sounds.board.drag.as_ref()?;
    let pic_of = |id: &String| s.st.sound(id).map(|x| s.pics.view(&x.icon, PIC * board::GROW));
    let front = match &dr.folder {
        Some(name) => board::folder_pic(s, p, name, &folder_contents(&s.st, name).1),
        None => pic_of(dr.front_first().next()?)?,
    };
    let behind = dr.front_first().skip(1).take(2).filter_map(pic_of).collect();
    Some(board::drag_ghost(p, dr, front, behind))
}

/// The sounds in a folder, and the pictures of the first three.
fn folder_contents(st: &St, name: &str) -> (Vec<String>, Vec<String>) {
    let all = st.sounds_shown();
    let inside: Vec<&Sound> = all.iter().filter(|x| x.folder.as_deref() == Some(name)).collect();
    (inside.iter().map(|x| x.id.clone()).collect(), inside.iter().take(3).map(|x| x.icon.clone()).collect())
}

/// A sound pad without its drag, also for what hangs under the pointer.
fn face(s: &Ui, p: &Pal, x: &Sound, shown_ids: &[String], first: bool) -> El {
    let st = &s.st;
    let rings = s.rings.get(&x.id).map_or(&[][..], Vec::as_slice);
    let playing = rings.iter().any(|r| !r.paused);
    let picked = s.sounds.board.picked(&x.id);
    let target = s.sounds.board.drag.as_ref().and_then(|d| d.target.as_ref());
    let tile = Tile::Item(x.id.clone());
    let id = x.id.clone();
    let shown_ids = shown_ids.to_vec();
    let key = format!("sound-{}", x.id);

    // A stack shows its sounds on their lanes, like a small editor.
    let art =
        x.stack.as_ref().and_then(|clips| super::stack::tile_art(s, p, &key, clips, rings.last().map(|r| &r.head)));
    let lanes = art.is_some();
    let pic = art.unwrap_or_else(|| {
        el().size(86.0, 86.0).center().child(widgets::lift_pic(&s.lifts, &key, s.pics.view(&x.icon, PIC)))
    });
    let mut content = col()
        .key("content")
        .w_full()
        .h_full()
        .pt(12.0)
        .gap(6.0)
        .items_center()
        .child(pic)
        .child(text(t_dyn(&x.name)).font(ty::LABEL).color(p.text).truncate().max_w(124.0).a11y_hidden());
    if let Some(k) = keys::shown(st, &format!("sound:{}", x.id)) {
        content = content.child(widgets::keycaps(p, &k));
    }
    let mut card = el()
        .key(key.clone())
        .role("button")
        .label(t_dyn(&x.name))
        .focusable(true)
        .w_full()
        .h(152.0)
        .radius(20.0)
        .fill(p.card)
        .gradient(Color::WHITE.alpha(if p.dark { 0.03 } else { 0.2 }), Color::TRANSPARENT)
        .border(1.0, p.line)
        .hover_fill(p.card_hover)
        .bouncy(0.95)
        .motion(motion::POP)
        .hover_group();
    if playing {
        // A glow that beats while the sound plays.
        card = card.child(
            el().key("beat")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(20.0)
                .radial_gradient([0.5, 0.4], 90.0, [(0.0, p.grad[2].alpha(0.22)), (1.0, Color::TRANSPARENT)])
                .sequence(rune::Sequence::new(BEAT).repeating())
                .inert()
                .a11y_hidden(),
        );
    }
    card = card.child(content);
    if let Some((newest, older)) = rings.split_last() {
        // The frame fills as the newest copy plays. Older ones, in On top, run ahead as dots.
        let dot = p.grad[2].mix(Color::WHITE, 0.6);
        card = widgets::glow(card.border(2.0, p.accent.alpha(0.3)), p, 0.9);
        for r in older {
            card = card.child(widgets::play_frame(dot, 20.0, 4.5, &r.dot).key(format!("{key}-run-{}", r.id)));
        }
        card =
            card.child(widgets::play_frame(p.grad[2], 20.0, 2.5, &newest.trim).key(format!("{key}-run-{}", newest.id)));
    } else if picked {
        card = card.border(2.0, p.accent);
    } else if first {
        card = card.border(1.5, p.accent.alpha(0.7));
    }
    // Top left: a mark when it is cut, or an empty stack. A check takes its place while picked.
    if picked {
        card = card.child(board::check_mark(p));
    } else if x.is_stack() && !lanes {
        card = card.child(
            el().absolute(10.0, 10.0)
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .fill(p.well)
                .help(t("Stack").to_string())
                .child(icons::line("chart-gantt", 12.0, p.dim)),
        );
    } else if x.is_edited() {
        card = card.child(
            el().absolute(10.0, 10.0)
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .fill(p.well)
                .help(t("Edited").to_string())
                .child(icons::line("audio-lines", 12.0, p.dim)),
        );
    }
    // Top right: the star and the menu.
    let (star_id, menu_id) = (x.id.clone(), x.id.clone());
    card = card.child(
        row()
            .absolute(0.0, 0.0)
            .pin(None, Some(6.0), Some(6.0), None)
            .gap(0.0)
            .child(
                el().key("star")
                    .role("button")
                    .label(t("Favorite").to_string())
                    .help(t("Favorite").to_string())
                    .size(28.0, 28.0)
                    .radius(14.0)
                    .center()
                    .hover_fill(p.card_hover)
                    .group_opacity(if x.favorite { 1.0 } else { 0.0 }, 1.0)
                    .child(
                        icons::line("star", 15.0, if x.favorite { super::theme::rgb(0xffc83d) } else { p.dim })
                            .a11y_hidden(),
                    )
                    .on_press(move |s: &mut Ui| s.st.toggle_sound_favorite(&star_id)),
            )
            .child(
                el().key("menu")
                    .role("button")
                    .label(t("Edit sound").to_string())
                    .help(t("Edit sound").to_string())
                    .size(28.0, 28.0)
                    .radius(14.0)
                    .center()
                    .hover_fill(p.card_hover)
                    .group_opacity(0.0, 1.0)
                    .child(icons::line("ellipsis-vertical", 15.0, p.dim).a11y_hidden())
                    .on_press(move |s: &mut Ui| edit(s, &menu_id)),
            ),
    );
    if let Some(mark) = board::landing(p, target, &tile) {
        card = card.child(mark);
    }
    let (key_id, menu2) = (x.id.clone(), x.id.clone());
    card = card
        .on_press_tx(move |s: &mut Ui, tx: &mut Tx| {
            if board::pick_click(s, Shelf::Sounds, &id, &shown_ids, tx) {
                return;
            }
            s.st.play_sound(&id);
        })
        .on_secondary_press(move |s: &mut Ui, _press: rune::PointerPress, _tx: &mut Tx| edit(s, &menu2))
        // Delete removes the focused sound, Alt with the arrows moves it.
        .on_key(move |s: &mut Ui, ev: &rune::KeyEvent, _tx: &mut Tx| {
            let alt = ev.mods.alt && !s.st.config.borrow().sounds_by_name;
            match ev.key {
                Key::Delete if s.sounds.board.picks.is_empty() => s.st.remove_sound(&key_id),
                Key::Left if alt => s.st.shift_sound(&key_id, false),
                Key::Right if alt => s.st.shift_sound(&key_id, true),
                _ => return false,
            }
            true
        })
        .transition(motion::card())
        .transition_motion(motion::POP, motion::SNAP_EXIT);
    widgets::lift(&s.lifts, &key, card)
}

/// A right click on free space: things for the whole board.
fn free_menu(s: &mut Ui, at: At) {
    let ids: Vec<String> = shown(s).0.into_iter().map(|x| x.id).collect();
    let mut items = vec![
        board::new_folder_item(Shelf::Sounds),
        Item::new("chart-gantt", t("New stack"), |s, _| super::stack::open_new(s, &[])),
    ];
    if !s.sounds.board.all_of(&ids) {
        items.push(Item::new("list-checks", t("Select all"), |s, _| pick_all(s)));
    }
    if !s.sounds.board.picks.is_empty() {
        items.push(Item::new("x", t("Deselect all"), |s, _| s.sounds.board.picks.clear()));
    }
    items.push(Item::Separator);
    items.push(Item::new("plus", t("Add audio files"), |_s, tx| add_files(tx)));
    items.push(Item::new("search", t("Find sounds"), |s, _| {
        s.sounds.find_open = true;
        s.sounds.find.opened(&s.st);
    }));
    items.push(if s.st.config.borrow().sounds_by_name {
        Item::new("list-ordered", t("Your own order"), |s, _| s.st.set_sounds_by_name(false))
    } else {
        Item::new("arrow-down-a-z", t("Sort by name"), |s, _| s.st.set_sounds_by_name(true))
    });
    if !s.playing.is_empty() {
        let (icon, label) = pause_look(s);
        items.push(Item::new(icon, label, |s, _| crate::app::run(s, "pause-sounds", true)));
        items.push(Item::new("square", t("Stop all"), |s, _| s.st.stop_sounds()));
    }
    items.push(Item::new("undo-2", t("Bring back the starter sounds"), |s, _| s.st.restore_starter_sounds()));
    widgets::open_menu(s, at, items);
}

fn picks_bar(s: &Ui, p: &Pal) -> El {
    let b = &s.sounds.board;
    let ids: Vec<String> = shown(s).0.into_iter().map(|x| x.id).collect();
    let all = b.all_of(&ids);
    let buttons = vec![
        widgets::button(p, "picks-all", None, if all { t("Deselect all") } else { t("Select all") }, Kind::Flat)
            .help(with_key(t("Select all"), "A"))
            .on_press(|s: &mut Ui| pick_all(s)),
        widgets::button(p, "picks-move", Some("folder"), t("Move to folder"), Kind::Normal)
            .on_press(|s: &mut Ui| board::move_to_menu(s, Shelf::Sounds, At::Below("picks-move".into()))),
        widgets::button(p, "picks-stack", Some("chart-gantt"), t("Make a stack"), Kind::Normal)
            .help(t("Put them one after another on one button").to_string())
            .on_press(|s: &mut Ui| {
                let ids = s.sounds.board.in_order(&s.st, Shelf::Sounds);
                s.sounds.board.picks.clear();
                super::stack::open_new(s, &ids);
            }),
        widgets::button(p, "picks-delete", Some("trash-2"), t("Delete"), Kind::Danger).on_press(|s: &mut Ui| {
            delete_picks(s);
        }),
    ];
    board::picks_bar(p, Shelf::Sounds, b.picks.len(), buttons)
}

/// The icon and the text to pause the sounds, or to let them go on.
fn pause_look(s: &Ui) -> (&'static str, &'static str) {
    if all_paused(&s.playing) { ("play", t("Resume")) } else { ("pause", t("Pause")) }
}

/// The deck under the sounds: how loud they play, whether you hear them yourself, what a click
/// does, and a way to pause or stop them all.
fn deck(s: &Ui, cx: &mut Cx<Ui>, p: &Pal) -> El {
    let c = s.st.config.borrow();
    let width = cx.layout_size("sounds-left").map(|[w, _]| w).unwrap_or(800.0);
    // With less room the deck drops the text in front first, then the labels. French is the longest.
    let narrow = width < 1190.0;
    let tiny = width < 720.0;
    let tip = t(
        "How loud the sounds play for everyone: for others in the Voicenux Microphone, and for you when Hear them myself is on.",
    );
    let mut r = row()
        .key("sound-deck")
        .mx(20.0)
        .mb(14.0)
        .h(58.0)
        .px(14.0)
        .gap(10.0)
        .center_y()
        .radius(18.0)
        .fill(p.card)
        .border(1.0, p.line);
    if width >= 1260.0 || narrow && !tiny {
        r = r.child(text(t("For everyone").to_string()).font(ty::SMALL).color(p.dim).help(tip.to_string()));
    }
    r = r.child(
        volume_slider(s, p, "deck-volume", c.sound_volume, 1.0, |s: &mut Ui, v: f32| {
            s.st.update(|c| c.sound_volume = v)
        })
        .w(if tiny { 160.0 } else { 210.0 })
        .help(tip.to_string()),
    );
    let hear = c.hear_sounds;
    let mut hear_b = row()
        .key("deck-hear")
        .role("switch")
        .label(t("Hear sounds myself").to_string())
        .checked(hear)
        .help(t("Hear sounds myself").to_string())
        .focusable(true)
        .h(38.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .bouncy(0.96)
        .child(icons::line("headphones", 16.0, if hear { Color::WHITE } else { p.dim }));
    hear_b = if hear {
        widgets::glow(hear_b.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p)), p, 0.6)
    } else {
        hear_b.hover_fill(p.card_hover)
    };
    if !narrow {
        hear_b = hear_b.child(text(t("Hear them myself").to_string()).font(ty::LABEL).color(if hear {
            Color::WHITE
        } else {
            p.text
        }));
    }
    r = r.child(hear_b.on_press(|s: &mut Ui| {
        let on = !s.st.config.borrow().hear_sounds;
        s.st.update(|c| c.hear_sounds = on);
    }));
    r = r.child(el().grow(1.0));
    // What a click on a sound does, all choices in sight.
    let mut modes =
        row().key("deck-modes").role("radiogroup").focus_group().padding(3.0).gap(2.0).radius(12.0).fill(p.well);
    for m in PlayMode::ALL {
        let on = c.sound_mode == m;
        let icon = match m {
            PlayMode::Restart => "rotate-ccw",
            PlayMode::Toggle => "play",
            PlayMode::Overlap => "layers",
        };
        let mut b = row()
            .key(format!("mode-{}", m.id()))
            .role("radio")
            .label(t_dyn(m.label()))
            .checked(on)
            .help(t_dyn(m.label()))
            .focusable(true)
            .h(34.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(9.0)
            .motion(motion::POP)
            .child(icons::line(icon, 15.0, if on { Color::WHITE } else { p.dim }));
        if !narrow {
            b = b.child(text(t_dyn(m.short())).font(ty::LABEL).color(if on { Color::WHITE } else { p.text }));
        }
        b = if on {
            b.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p))
        } else {
            b.hover_fill(p.card_hover)
        };
        modes = modes.child(b.on_press(move |s: &mut Ui| s.st.set_sound_mode(m)));
    }
    r = r.child(modes);
    // Pause and Stop all wake up while something plays. Paused, the button lights up: nothing else
    // in the deck tells that sounds wait.
    let any = !s.playing.is_empty();
    let paused = all_paused(&s.playing);
    let (icon, label) = pause_look(s);
    let ink = match (paused, any) {
        (true, _) => Color::WHITE,
        (_, true) => p.text,
        _ => p.faint,
    };
    let mut pause = row()
        .key("deck-pause")
        .role("button")
        .label(label.to_string())
        .help(with_key(t("Pause or resume sounds"), "P"))
        .focusable(true)
        .h(38.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .bouncy(0.95)
        .motion(motion::POP)
        .child(icons::line(icon, 15.0, ink));
    if !narrow {
        pause = pause.child(text(label.to_string()).font(ty::LABEL).color(ink));
    }
    pause = if paused {
        widgets::glow(pause.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p)), p, 0.6)
    } else {
        pause.fill(p.well)
    };
    r = r.child(match (paused, any) {
        (_, false) => pause.disabled(true),
        (true, _) => pause.on_press(|s: &mut Ui| crate::app::run(s, "pause-sounds", true)),
        _ => pause.hover_fill(p.card_hover).on_press(|s: &mut Ui| crate::app::run(s, "pause-sounds", true)),
    });
    let mut stop = row()
        .key("deck-stop")
        .role("button")
        .label(t("Stop all").to_string())
        .help(t("Stop all sounds (Esc)").to_string())
        .focusable(true)
        .h(38.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(12.0)
        .bouncy(0.95)
        .motion(motion::POP)
        .child(icons::line("square", 15.0, if any { Color::WHITE } else { p.faint }));
    if !narrow {
        stop =
            stop.child(text(t("Stop all").to_string()).font(ty::LABEL).color(if any { Color::WHITE } else { p.faint }));
    }
    stop = if any {
        stop.fill(p.danger)
            .box_shadow(rune::Shadow { y: 3.0, blur: 14.0, color: p.danger.alpha(0.45), ..Default::default() })
            .on_press(|s: &mut Ui| s.st.stop_sounds())
    } else {
        stop.fill(p.well).disabled(true)
    };
    r.child(stop)
}

/// A volume slider with a speaker that shows the level, and the value in percent. It holds at
/// 50 %, 100 % and 150 % on the way, so those are easy to hit.
pub fn volume_slider(
    s: &Ui,
    p: &Pal,
    key: &str,
    value: f32,
    max: f32,
    set: impl Fn(&mut Ui, f32) + Clone + 'static,
) -> El {
    let shown = s.slid(key, value / max) * max;
    let speaker = match shown {
        v if v < 0.005 => "volume-x",
        _ => "volume-2",
    };
    let notches: Vec<f32> = [0.5, 1.0, 1.5].iter().filter(|n| **n < max).map(|n| n / max).collect();
    let (set2, set3) = (set.clone(), set.clone());
    let slider = widgets::slider(
        p,
        key.to_string(),
        t("Volume"),
        value / max,
        &notches,
        move |s: &mut Ui, f: f32, _done: bool, _tx: &mut Tx| {
            // Holds at the notches, and moves in steps of 5 %.
            let mut v = (f * max * 20.0).round() / 20.0;
            for n in [0.5f32, 1.0, 1.5] {
                if (v - n).abs() < 0.03 {
                    v = n;
                }
            }
            set2(s, v.clamp(0.0, max));
        },
    )
    .grow(1.0)
    .min_w(60.0)
    .on_wheel(move |s: &mut Ui, e: rune::WheelEvent, _tx: &mut Tx| {
        if !s.st.config.borrow().wheel_sliders || e.precise {
            return false;
        }
        let dir = widgets::wheel_dir(&e) * 0.05;
        if dir == 0.0 {
            return false;
        }
        set(s, ((value + dir) * 20.0).round() / 20.0);
        true
    });
    row().key(format!("{key}-row")).gap(6.0).center_y().child(icons::line(speaker, 16.0, p.dim)).child(slider).child(
        super::settings::value_field(
            s,
            p,
            key,
            format!("{:.0} %", shown * 100.0),
            format!("{:.0}", value * 100.0),
            move |t| super::typed_number(t, &["%"]).map(|v| (v as f32 / 100.0).clamp(0.0, max)),
            set3,
        )
        .w(super::settings::VALUE_W),
    )
}

/// A sound being edited: its name, picture, volume, cut and shortcut.
pub struct SoundEdit {
    pub id: String,
    pub name: TextEdit,
}

/// Opens the editor of a sound.
pub fn edit(s: &mut Ui, id: &str) {
    let Some(x) = s.st.sound(id) else { return };
    s.open_dialog(Dialog::SoundEdit(SoundEdit { id: id.to_string(), name: TextEdit::new(t_dyn(&x.name)) }));
}

/// The editor went away: a new name is saved.
pub fn edit_closed(s: &mut Ui, e: SoundEdit) {
    let name = e.name.text.trim().to_string();
    let Some(mut x) = s.st.sound(&e.id) else { return };
    if !name.is_empty() && name != t_dyn(&x.name) {
        x.name = name;
        s.st.update_sound(x);
    }
}

fn edit_name(s: &mut Ui) -> &mut TextEdit {
    let e = s.dialogs.iter_mut().rev().find_map(|d| match d {
        Dialog::SoundEdit(e) => Some(e),
        _ => None,
    });
    &mut e.expect("the sound editor is open").name
}

pub fn edit_view(s: &Ui, p: &Pal, e: &SoundEdit, key: &str, max_h: f32) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let Some(x) = s.st.sound(&e.id) else { return el() };
    let id = e.id.clone();
    let (id_pic, id_vol, id_trim, id_rm) = (id.clone(), id.clone(), id.clone(), id.clone());
    let pic = el()
        .key("edit-picture")
        .role("button")
        .label(t("Change picture").to_string())
        .help(t("Change picture").to_string())
        .size(56.0, 56.0)
        .radius(16.0)
        .center()
        .fill(p.well)
        .hover_fill(p.card_hover)
        .child(s.pics.view(&x.icon, 40.0))
        .on_press(move |s: &mut Ui| {
            let id = id_pic.clone();
            super::emoji_picker::open(s, move |s: &mut Ui, pic: &str| {
                if let Some(mut x) = s.st.sound(&id) {
                    x.icon = pic.to_string();
                    s.st.update_sound(x);
                }
            });
        });
    let name = widgets::input(p, &e.name, ty::BODY)
        .key("edit-name")
        .single_line()
        .label(t("Name").to_string())
        .color(p.text)
        .w_full()
        .on_edit(edit_name)
        .on_submit(|s: &mut Ui, _tx: &mut Tx| s.close_dialog());
    let body = col()
        .w_full()
        .px(22.0)
        .pb(22.0)
        .gap(14.0)
        .child(row().w_full().gap(12.0).center_y().child(pic).child(
            row().grow(1.0).h(42.0).px(12.0).center_y().radius(12.0).fill(p.well).border(1.0, p.line).child(name),
        ))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .help(t("Only this sound. It comes on top of the volume for everyone under the sounds.").to_string())
                .child(text(t("Volume of this sound").to_string()).font(ty::CAPTION).color(p.dim))
                .child(volume_slider(s, p, "edit-volume", x.volume, 2.0, move |s: &mut Ui, v: f32| {
                    s.st.set_sound_volume(&id_vol, v)
                })),
        )
        .child(if x.is_stack() {
            widgets::button(p, "edit-stack", Some("chart-gantt"), t("Edit stack"), Kind::Normal)
                .w_full()
                .h(42.0)
                .on_press(move |s: &mut Ui| {
                    s.close_dialog();
                    super::stack::open(s, &id_trim);
                })
        } else {
            widgets::button(p, "edit-trim", Some("audio-lines"), t("Sound editor"), Kind::Normal)
                .w_full()
                .h(42.0)
                .on_press(move |s: &mut Ui| {
                    s.close_dialog();
                    super::trim::open(s, &id_trim);
                })
        })
        .child(keys::button(s, p, &format!("sound:{}", x.id), &t_dyn(&x.name)).w_full())
        .child(
            widgets::button(p, "edit-remove", Some("trash-2"), t("Remove"), Kind::Danger).w_full().h(42.0).on_press(
                move |s: &mut Ui| {
                    s.dialogs.pop();
                    s.st.remove_sound(&id_rm);
                },
            ),
        );
    widgets::dialog_frame(
        p,
        key,
        380.0,
        max_h,
        true,
        col().w_full().child(widgets::dialog_title(p, t("Edit sound"), close)).child(body),
        close,
    )
}
