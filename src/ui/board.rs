//! What the soundboard and the voice page share: a grid with folders on it, like a file manager.
//! Tiles are picked with Ctrl+click and Shift+click, dragged to a new place or into a folder.
//! Folders stay at the start and move among themselves.

use std::cell::RefCell;
use std::rc::Rc;

use rune::shape::{LineCap, Shape};
use rune::{Color, Drag, El, Live, Phase, Transition, Tx, col, el, row, text};

use super::theme::{Pal, motion, ty};
use super::widgets::{self, At, Bouncy, Item, Kind};
use super::{Ui, icons};
use crate::i18n::{fill, t};
use crate::state::St;

/// Which grid: the voices or the sounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shelf {
    Voices,
    Sounds,
}

impl Shelf {
    pub fn folders(self, st: &St) -> Vec<String> {
        match self {
            Shelf::Voices => st.config.borrow().voice_folders.clone(),
            Shelf::Sounds => st.library.borrow().folders.clone(),
        }
    }

    pub fn folder_of(self, st: &St, id: &str) -> Option<String> {
        match self {
            Shelf::Voices => st.voice_folder(id),
            Shelf::Sounds => st.library.borrow().find(id).and_then(|s| s.folder.clone()),
        }
    }

    /// All ids, in the order they are stored: a group that moves keeps this order.
    pub fn order(self, st: &St) -> Vec<String> {
        match self {
            Shelf::Voices => st.voices_shown(),
            Shelf::Sounds => st.library.borrow().sound.iter().map(|s| s.id.clone()).collect(),
        }
    }

    pub fn add_folder(self, st: &St, name: &str) -> String {
        match self {
            Shelf::Voices => st.add_voice_folder(name),
            Shelf::Sounds => st.add_folder(name),
        }
    }

    pub fn rename_folder(self, st: &St, old: &str, new: &str) -> bool {
        match self {
            Shelf::Voices => st.rename_voice_folder(old, new),
            Shelf::Sounds => st.rename_folder(old, new),
        }
    }

    pub fn remove_folder(self, st: &St, name: &str) {
        match self {
            Shelf::Voices => st.remove_voice_folder(name),
            Shelf::Sounds => st.remove_folder(name),
        }
    }

    pub fn move_folder(self, st: &St, name: &str, target: &str, after: bool) {
        match self {
            Shelf::Voices => st.move_voice_folder(name, target, after),
            Shelf::Sounds => st.move_folder(name, target, after),
        }
    }

    pub fn move_to_folder(self, st: &St, ids: &[String], folder: Option<&str>) {
        match self {
            Shelf::Voices => st.voices_to_folder(ids, folder),
            Shelf::Sounds => st.move_to_folder(ids, folder),
        }
    }

    pub fn move_items(self, st: &St, ids: &[String], target: &str, after: bool) {
        match self {
            Shelf::Voices => st.move_voices(ids, target, after),
            Shelf::Sounds => st.move_sounds(ids, target, after),
        }
    }

    fn board(self, s: &mut Ui) -> &mut Board {
        match self {
            Shelf::Voices => &mut s.voices.board,
            Shelf::Sounds => &mut s.sounds.board,
        }
    }

    fn board_ref(self, s: &Ui) -> &Board {
        match self {
            Shelf::Voices => &s.voices.board,
            Shelf::Sounds => &s.sounds.board,
        }
    }

    fn count_text(self, n: usize) -> String {
        match (self, n) {
            (_, 0) => t("Empty").to_string(),
            (Shelf::Voices, 1) => t("1 voice").to_string(),
            (Shelf::Sounds, 1) => t("1 sound").to_string(),
            (Shelf::Voices, n) => fill(t("{} voices"), &[&n.to_string()]),
            (Shelf::Sounds, n) => fill(t("{} sounds"), &[&n.to_string()]),
        }
    }
}

/// What a tile is, for drops.
#[derive(Clone, Debug, PartialEq)]
pub enum Tile {
    Item(String),
    Folder(String),
    /// The way back up, over the grid.
    Up,
}

/// Where a drag would land.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Next to an item, after it when true.
    Next(String, bool),
    /// Into a folder.
    Into(String),
    /// Next to a folder, for a folder that moves.
    NextFolder(String, bool),
    /// Out of the folder, back to the top.
    Up,
}

/// A drag of tiles, or of a folder.
#[derive(Clone)]
pub struct Dragging {
    pub ids: Vec<String>,
    /// The tile the pointer took: it goes in front, the other picks behind it.
    pub grabbed: Option<String>,
    pub folder: Option<String>,
    /// Where the pointer is, in the window.
    pub x: f32,
    pub y: f32,
    /// Where in the tile it was grabbed, and its size: the tile under the pointer hangs from
    /// the same spot.
    pub grab: [f32; 2],
    pub size: [f32; 2],
    /// The size of what hangs under the pointer: full when the drag starts, then it shrinks.
    pub shrink: Live<f32>,
    pub target: Option<Target>,
}

#[derive(Default)]
pub struct Board {
    /// The folder the grid shows, None for the top.
    pub folder: Option<String>,
    /// Picked tiles. While some are, a click picks instead of doing what it does.
    pub picks: Vec<String>,
    /// Where Shift+click starts its row of picks.
    pub anchor: Option<String>,
    pub drag: Option<Dragging>,
    /// The folder under the pointer: it opens its front a little.
    pub hover: Option<String>,
}

impl Board {
    pub fn open(&mut self, folder: Option<String>) {
        self.folder = folder;
        self.picks.clear();
        self.anchor = None;
    }

    pub fn toggle(&mut self, id: &str) {
        match self.picks.iter().position(|p| p == id) {
            Some(i) => {
                self.picks.remove(i);
            }
            None => self.picks.push(id.to_string()),
        }
        self.anchor = Some(id.to_string());
    }

    pub fn picked(&self, id: &str) -> bool {
        self.picks.iter().any(|p| p == id)
    }

    /// Every one of these tiles is picked.
    pub fn all_of(&self, shown: &[String]) -> bool {
        !shown.is_empty() && shown.iter().all(|id| self.picked(id))
    }

    /// Keeps only picks that still exist.
    pub fn keep(&mut self, exists: impl Fn(&str) -> bool) {
        self.picks.retain(|p| exists(p));
    }

    /// The picked ones in the order of the shelf.
    pub fn in_order(&self, st: &St, shelf: Shelf) -> Vec<String> {
        shelf.order(st).into_iter().filter(|id| self.picked(id)).collect()
    }
}

/// A click on a tile with Ctrl or Shift picks it, like in a file manager: Shift picks all tiles
/// from the last pick to this one. Gives true when it picked.
pub fn pick_click(s: &mut Ui, shelf: Shelf, id: &str, shown: &[String], tx: &mut Tx) -> bool {
    let m = tx.mods();
    let board = shelf.board(s);
    if !(m.ctrl || m.shift || !board.picks.is_empty()) {
        return false;
    }
    match board.anchor.clone().filter(|a| m.shift && shown.iter().any(|i| i == a)) {
        Some(anchor) => {
            let (mut on, mut range) = (false, Vec::new());
            for i in shown {
                let edge = *i == anchor || i == id;
                if edge || on {
                    range.push(i.clone());
                }
                if edge && anchor != id {
                    on = !on;
                }
            }
            for i in range {
                if !board.picked(&i) {
                    board.picks.push(i);
                }
            }
        }
        None => board.toggle(id),
    }
    true
}

/// Makes a tile draggable: to a new place, into a folder, or out of one. Picked tiles go along.
pub fn draggable(tile: El, shelf: Shelf, what: Tile) -> El {
    tile.data(what.clone()).on_drag(move |s: &mut Ui, d: &mut Drag, tx: &mut Tx| {
        let [wx, wy] = d.window_point();
        match d.phase {
            Phase::Down => {}
            Phase::Move => {
                let fresh = shelf.board_ref(s).drag.is_none();
                if fresh {
                    if d.dx.abs() + d.dy.abs() < 6.0 {
                        return;
                    }
                    let grabbed = match &what {
                        Tile::Item(id) => Some(id.clone()),
                        _ => None,
                    };
                    let (ids, folder) = match &what {
                        Tile::Item(id) => {
                            let b = shelf.board_ref(s);
                            let ids = if b.picked(id) { b.in_order(&s.st, shelf) } else { vec![id.clone()] };
                            (ids, None)
                        }
                        Tile::Folder(name) => (Vec::new(), Some(name.clone())),
                        Tile::Up => return,
                    };
                    shelf.board(s).drag = Some(Dragging {
                        ids,
                        grabbed,
                        folder,
                        x: wx,
                        y: wy,
                        grab: [d.start_x, d.start_y],
                        size: [d.w, d.h],
                        shrink: Live::new(1.0),
                        target: None,
                    });
                }
                tx.instant();
                if let Some(dr) = &mut shelf.board(s).drag {
                    dr.x = wx;
                    dr.y = wy;
                    // It shows full the first frame, so it has a size to shrink from.
                    if !fresh {
                        dr.shrink.set(GHOST);
                    }
                }
                aim(shelf, tx, wx, wy);
            }
            Phase::Up => {
                let Some(dr) = shelf.board(s).drag.take() else { return };
                if d.cancelled() {
                    return;
                }
                land(s, shelf, dr);
            }
        }
    })
}

/// Where to look around the pointer when it is in the gap between two tiles: left and right
/// first, then above and below, then the corners. A bit further than the gap is wide.
const NEAR: [(f32, f32); 8] = {
    let g = 18.0;
    [(-g, 0.0), (g, 0.0), (0.0, -g), (0.0, g), (-g, -g), (g, -g), (-g, g), (g, g)]
};

/// What a pick found: the tile and its rect.
type Found = Option<(Tile, [f32; 4])>;

/// Finds the tile under the pointer and where the drag would land on it. Only on the page:
/// the dragged tile hangs above it, and a search of the whole window would find that. In the
/// gap between tiles, where the mark of the landing is drawn, it takes the nearest tile.
fn aim(shelf: Shelf, tx: &mut Tx, x: f32, y: f32) {
    let page = match shelf {
        Shelf::Voices => "vn-page-voices",
        Shelf::Sounds => "vn-page-soundboard",
    };
    let found: Rc<RefCell<Vec<(usize, Found)>>> = Rc::default();
    for (i, (ox, oy)) in std::iter::once((0.0, 0.0)).chain(NEAR).enumerate() {
        let found = found.clone();
        tx.element_at_in(page, x + ox, y + oy, move |s: &mut Ui, picked: Option<rune::Picked>, _tx: &mut Tx| {
            let hit = picked.and_then(|p| Some((p.data::<Tile>()?.clone(), p.rect())));
            found.borrow_mut().push((i, hit));
            if found.borrow().len() <= NEAR.len() {
                return;
            }
            let mut found = found.take();
            found.sort_by_key(|f| f.0);
            let target = shelf.board_ref(s).drag.as_ref().and_then(|dr| target_near(dr, x, &found));
            set_target(s, shelf, target);
        });
    }
}

/// On a tile: that tile, or nothing when it cannot take the drag. In a gap: the first tile
/// around that the drag can go next to.
fn target_near(dr: &Dragging, x: f32, found: &[(usize, Found)]) -> Option<Target> {
    if let Some((tile, rect)) = &found[0].1 {
        return target_on(dr, tile, *rect, x, true);
    }
    found[1..].iter().find_map(|(_, f)| f.as_ref().and_then(|(tile, rect)| target_on(dr, tile, *rect, x, false)))
}

/// Where the drag lands on `tile`. Only `on` it, not next to it, does it go into a folder.
fn target_on(dr: &Dragging, tile: &Tile, [rx, _, rw, _]: [f32; 4], x: f32, on: bool) -> Option<Target> {
    let after = x > rx + rw / 2.0;
    match (tile, dr.folder.as_ref()) {
        (Tile::Up, None) if on => Some(Target::Up),
        (Tile::Folder(f), None) if on => Some(Target::Into(f.clone())),
        (Tile::Item(id), None) if !dr.ids.contains(id) => Some(Target::Next(id.clone(), after)),
        (Tile::Folder(f), Some(moving)) if f != moving => Some(Target::NextFolder(f.clone(), after)),
        _ => None,
    }
}

fn set_target(s: &mut Ui, shelf: Shelf, target: Option<Target>) {
    let Some(dr) = &mut shelf.board(s).drag else { return };
    let old = std::mem::replace(&mut dr.target, target.clone());
    // The folder under the drag rises, and goes back when the drag moves on.
    if let Some(Target::Into(f)) = &old
        && target.as_ref() != old.as_ref()
    {
        s.lifts.set(&format!("folder-{f}"), 1.0);
    }
    if let Some(Target::Into(f)) = &target {
        s.lifts.set(&format!("folder-{f}"), 1.07);
    }
}

/// The drop: the tiles move, and say so when it is not plain to see.
fn land(s: &mut Ui, shelf: Shelf, dr: Dragging) {
    let st = s.st.clone();
    match dr.target {
        Some(Target::Into(folder)) => {
            shelf.move_to_folder(&st, &dr.ids, Some(&folder));
            shelf.board(s).picks.clear();
            s.lifts.gulp(&format!("folder-{folder}"));
        }
        Some(Target::Up) => {
            shelf.move_to_folder(&st, &dr.ids, None);
            shelf.board(s).picks.clear();
        }
        Some(Target::Next(target, after)) => {
            // Into the folder the target is in, then next to it.
            let folder = shelf.folder_of(&st, &target);
            let moving: Vec<String> = dr.ids.iter().filter(|i| shelf.folder_of(&st, i) != folder).cloned().collect();
            if !moving.is_empty() {
                shelf.move_to_folder(&st, &moving, folder.as_deref());
            }
            let by_name = match shelf {
                Shelf::Voices => st.config.borrow().voices_by_name,
                Shelf::Sounds => st.config.borrow().sounds_by_name,
            };
            if by_name {
                s.toast(t("Sorted by name. Pick Your own order to move them."));
            } else {
                shelf.move_items(&st, &dr.ids, &target, after);
            }
        }
        Some(Target::NextFolder(target, after)) => {
            if let Some(f) = dr.folder {
                shelf.move_folder(&st, &f, &target, after);
            }
        }
        None => {}
    }
}

impl Dragging {
    /// The grabbed tile first, then the other picks.
    pub fn front_first(&self) -> impl Iterator<Item = &String> {
        self.grabbed.iter().chain(self.ids.iter().filter(move |i| Some(*i) != self.grabbed.as_ref()))
    }
}

/// How much a tile that is being dragged fades in its place.
pub const DRAGGED: f32 = 0.35;
/// How big it hangs under the pointer, so more of the grid shows.
const GHOST: f32 = 0.6;

/// What hangs under the pointer while dragging: the tile `face` itself, from where it was
/// grabbed. It sits on top of the window, in window points. With more tiles, the next ones
/// (`behind`, up to two) stack up behind it, and a badge says how many.
pub fn drag_ghost(p: &Pal, dr: &Dragging, face: El, behind: Vec<El>) -> El {
    let [w, h] = dr.size;
    let n = dr.ids.len();
    let mut ghost = el()
        .key("vn-ghost")
        .absolute(dr.x - dr.grab[0], dr.y - dr.grab[1])
        .size(w, h)
        .origin(dr.grab[0] / w.max(1.0), dr.grab[1] / h.max(1.0))
        .live_scale(dr.shrink.smooth(motion::LIFT))
        .inert()
        .a11y_hidden();
    for (i, b) in behind.into_iter().take(2).enumerate().rev() {
        let off = 9.0 * (i + 1) as f32;
        ghost = ghost.child(
            el().key(format!("behind-{i}"))
                .absolute(off, off)
                .size(w, h)
                .radius(20.0)
                .fill(p.bg)
                .opacity(0.85 - 0.2 * i as f32)
                .child(b),
        );
    }
    ghost = ghost.child(
        // On the color of the window: the tiles are glass, and what is under them would show.
        el().key("face")
            .absolute(0.0, 0.0)
            .size(w, h)
            .radius(20.0)
            .fill(p.bg)
            .box_shadow(rune::Shadow { y: 12.0, blur: 32.0, color: p.shadow, ..Default::default() })
            .child(face),
    );
    if n > 1 {
        ghost = ghost.child(
            el().absolute(w - 32.0, 6.0)
                .h(26.0)
                .min_w(26.0)
                .px(7.0)
                .radius(13.0)
                .center()
                .fill(p.accent)
                .child(text(n.to_string()).font(ty::KEY).color(Color::WHITE)),
        );
    }
    ghost
}

/// The mark of where a drag lands, on a tile.
pub fn landing(p: &Pal, target: Option<&Target>, tile: &Tile) -> Option<El> {
    let (side, into) = match (target?, tile) {
        (Target::Next(id, after), Tile::Item(t)) if id == t => (Some(*after), false),
        (Target::NextFolder(f, after), Tile::Folder(t)) if f == t => (Some(*after), false),
        (Target::Into(f), Tile::Folder(t)) if f == t => (None, true),
        (Target::Up, Tile::Up) => (None, true),
        _ => return None,
    };
    Some(if into {
        el().absolute(0.0, 0.0).w_full().h_full().radius(18.0).border(3.0, p.accent).fill(p.accent.alpha(0.12)).inert()
    } else {
        let bar = el().w(4.0).h_full().radius(2.0).fill(p.accent).box_shadow(rune::Shadow {
            blur: 10.0,
            color: p.glow.alpha(0.8),
            ..Default::default()
        });
        let pin = if side == Some(true) {
            (None, Some(0.0), Some(-11.0), Some(0.0))
        } else {
            (Some(-11.0), Some(0.0), None, Some(0.0))
        };
        el().pin(pin.0, pin.1, pin.2, pin.3).w(4.0).inert().child(bar)
    })
}

/// A folder tile: a glass folder with the pictures of the first three things in it.
pub fn folder_tile(
    s: &Ui,
    p: &Pal,
    shelf: Shelf,
    name: &str,
    inside: &[String],
    size: (f32, f32),
    icons_of: &[String],
) -> El {
    let mut face = folder_face(s, p, shelf, name, inside, size, icons_of);
    if shelf.board_ref(s).drag.as_ref().is_some_and(|d| d.folder.as_deref() == Some(name)) {
        face = face.opacity(DRAGGED);
    }
    draggable(face, shelf, Tile::Folder(name.to_string()))
}

/// A folder tile without its drag, also for what hangs under the pointer.
pub fn folder_face(
    s: &Ui,
    p: &Pal,
    shelf: Shelf,
    name: &str,
    inside: &[String],
    size: (f32, f32),
    icons_of: &[String],
) -> El {
    let board = shelf.board_ref(s);
    let target = board.drag.as_ref().and_then(|d| d.target.as_ref());
    let tile = Tile::Folder(name.to_string());
    let key = format!("folder-{name}");
    let open = if matches!(target, Some(Target::Into(f)) if f == name) {
        Open::Wide
    } else if board.drag.is_none() && board.hover.as_deref() == Some(name) {
        Open::Peek
    } else {
        Open::Shut
    };
    let art = folder_art(s, p, &key, icons_of, open);
    let name_owned = name.to_string();
    let mut card = widgets::glass(p, 18.0)
        .key(key.clone())
        .role("button")
        .label(name.to_string())
        .focusable(true)
        .size(size.0, size.1)
        .gap(6.0)
        .center()
        .hover_fill(p.card_hover)
        .bouncy(0.96)
        .motion(motion::POP)
        .child(art)
        .child(text(name.to_string()).font(ty::LABEL).color(p.text).truncate().max_w(128.0))
        .child(text(shelf.count_text(inside.len())).font(ty::SMALL).color(p.dim))
        .on_press(move |s: &mut Ui| shelf.board(s).open(Some(name_owned.clone())))
        .transition(motion::card())
        .transition_motion(motion::POP, motion::SNAP_EXIT);
    if let Some(mark) = landing(p, target, &tile) {
        card = card.child(mark);
    }
    let n = name.to_string();
    card = card.on_secondary_press(move |s: &mut Ui, press: rune::PointerPress, _tx: &mut Tx| {
        folder_menu(s, shelf, &n, At::Point(press.x, press.y));
    });
    let n = name.to_string();
    widgets::lift_with(&s.lifts, &key, card, move |s: &mut Ui, on: bool| {
        let b = shelf.board(s);
        let was = b.hover.clone();
        if on {
            b.hover = Some(n.clone());
        } else if b.hover.as_deref() == Some(&n) {
            b.hover = None;
        }
        b.hover != was
    })
}

/// How far a folder's front is open: shut, a little under the pointer, wide with a tile over it.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    Shut,
    Peek,
    Wide,
}

/// The back of a folder in a 100 × 84 box, as one shape with its tab: the tab rises at the top
/// left and slopes down into the top edge.
const FOLDER_BACK: &str = "M0.5 14.5A6 6 0 0 1 6.5 8.5H34C40 8.5 40 16.5 47 16.5H89.5A10 10 0 0 1 99.5 26.5V72.5\
    A11 11 0 0 1 88.5 83.5H11.5A11 11 0 0 1 0.5 72.5Z";

/// A glass folder: the back with its tab, the pictures of the first three things in it, then
/// the frosted glass front. Open, the front tips forward and the pictures jump up and fan out.
fn folder_art(s: &Ui, p: &Pal, key: &str, icons: &[String], open: Open) -> El {
    let (back, back_edge, front, front_edge, shine) = if p.dark {
        (
            Color::WHITE.alpha(0.06),
            Color::WHITE.alpha(0.16),
            Color::WHITE.alpha(0.06),
            Color::WHITE.alpha(0.22),
            Color::WHITE.alpha(0.1),
        )
    } else {
        (
            p.accent.alpha(0.14),
            p.accent.alpha(0.3),
            Color::WHITE.alpha(0.5),
            p.accent.alpha(0.3),
            Color::WHITE.alpha(0.4),
        )
    };
    let mut art = el().size(100.0, 84.0).inert().a11y_hidden().child(
        el().absolute(0.0, 0.0).size(100.0, 84.0).shape(Shape::new().fill_svg(FOLDER_BACK, back).stroke_svg(
            FOLDER_BACK,
            1.0,
            LineCap::Round,
            back_edge,
        )),
    );
    // One picture sits deep in the folder, more of them fan out. Side -1 is left, 1 right.
    let spots: &[(f32, f32, f32)] = match icons.len() {
        0 => &[],
        1 => &[(32.0, 24.0, 0.0)],
        2 => &[(18.0, 18.0, -1.0), (46.0, 18.0, 1.0)],
        _ => &[(6.0, 20.0, -1.0), (32.0, 12.0, 0.0), (58.0, 20.0, 1.0)],
    };
    for (i, (pic, &(x, y, side))) in icons.iter().zip(spots).enumerate() {
        let mid = side == 0.0;
        let (up, turn, grow) = match open {
            Open::Shut => (0.0, 14.0, 1.0),
            Open::Peek => (if mid { -4.0 } else { -3.0 }, 17.0, 1.0),
            Open::Wide => (if mid { -12.0 } else { -9.0 }, 24.0, if mid { 1.08 } else { 1.0 }),
        };
        art = art.child(
            el().key(format!("peek-{i}"))
                .absolute(x, y)
                .offset(0.0, up)
                .offset_motion(motion::PEEK)
                .rotate((turn * side).to_radians())
                .rotate_motion(motion::PEEK)
                .scale(grow)
                .scale_motion(motion::PEEK)
                .child(s.pics.view(pic, 36.0)),
        );
    }
    // The front tips forward on its bottom edge: its top comes down and grows wider.
    let rest = [0.0, 38.0, 100.0, 46.0];
    let flap = s.lifts.rect(&format!("{key}/front"), rest);
    flap.set(match open {
        Open::Shut => rest,
        Open::Peek => [-1.0, 41.0, 102.0, 43.0],
        Open::Wide => [-4.0, 50.0, 108.0, 34.0],
    });
    art.child(
        el().key("front")
            .absolute(0.0, 38.0)
            .size(100.0, 46.0)
            .radius(10.5)
            .backdrop_blur(4.0)
            .fill(front)
            .linear_gradient(std::f32::consts::PI, [(0.0, shine), (0.6, Color::TRANSPARENT)])
            .border(1.0, front_edge)
            .live_rect(flap.smooth(motion::PEEK)),
    )
}

/// The menu of a folder: open, rename, delete.
pub fn folder_menu(s: &mut Ui, shelf: Shelf, name: &str, at: At) {
    let (n1, n2, n3) = (name.to_string(), name.to_string(), name.to_string());
    let items = vec![
        Item::new("folder-open", t("Open"), move |s, _| shelf.board(s).open(Some(n1.clone()))),
        Item::new("pencil", t("Rename"), move |s, _| {
            s.open_dialog(super::dialogs::Dialog::FolderName(super::dialogs::FolderName::rename(shelf, &n2)))
        }),
        Item::Separator,
        Item::new("trash-2", t("Delete folder"), move |s, _| {
            let st = s.st.clone();
            shelf.remove_folder(&st, &n3);
        })
        .danger(),
    ];
    widgets::open_menu(s, at, items);
}

/// "New folder", for the menus of free space.
pub fn new_folder_item(shelf: Shelf) -> Item {
    Item::new("folder-plus", t("New folder"), move |s, _| {
        s.open_dialog(super::dialogs::Dialog::FolderName(super::dialogs::FolderName::new_folder(shelf)))
    })
}

/// "Move to folder": a menu of the folders, and No folder.
pub fn move_to_menu(s: &mut Ui, shelf: Shelf, at: At) {
    let st = s.st.clone();
    let mut items = vec![Item::new("folder", t("No folder"), move |s, _| {
        let ids = shelf.board_ref(s).in_order(&s.st, shelf);
        let st = s.st.clone();
        shelf.move_to_folder(&st, &ids, None);
        shelf.board(s).picks.clear();
    })];
    for f in shelf.folders(&st) {
        items.push(Item::new("folder", f.clone(), move |s, _| {
            let ids = shelf.board_ref(s).in_order(&s.st, shelf);
            let st = s.st.clone();
            shelf.move_to_folder(&st, &ids, Some(&f));
            shelf.board(s).picks.clear();
        }));
    }
    items.push(Item::Separator);
    items.push(new_folder_item(shelf));
    widgets::open_menu(s, at, items);
}

/// The way back up out of a folder, over the grid. Drop tiles on it to take them out.
pub fn path_bar(s: &Ui, p: &Pal, shelf: Shelf, all: &str, tip: &str) -> Option<El> {
    let b = shelf.board_ref(s);
    let folder = b.folder.clone()?;
    let target = b.drag.as_ref().and_then(|d| d.target.as_ref());
    let mut up = widgets::button(p, format!("{shelf:?}-up"), Some("chevron-left"), all, Kind::Normal)
        .help(tip.to_string())
        .data(Tile::Up)
        .on_press(move |s: &mut Ui| shelf.board(s).open(None));
    if let Some(mark) = landing(p, target, &Tile::Up) {
        up = up.child(mark);
    }
    Some(
        row()
            .key(format!("{shelf:?}-path"))
            .px(20.0)
            .pb(6.0)
            .gap(10.0)
            .center_y()
            .child(up)
            .child(icons::line("chevron-right", 14.0, p.faint))
            .child(icons::line("folder", 16.0, p.dim))
            .child(text(folder).font(ty::HEADING).color(p.text))
            .transition(Transition::opacity()),
    )
}

/// The bar for picked tiles, under the grid.
pub fn picks_bar(p: &Pal, shelf: Shelf, count: usize, buttons: Vec<El>) -> El {
    let mut r = row()
        .key(format!("{shelf:?}-picks"))
        .mx(20.0)
        .mb(12.0)
        .h(56.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(16.0)
        .fill(p.popover)
        .border(1.0, p.accent.alpha(0.4))
        .shadow(8.0, 28.0, p.shadow)
        .child(
            el().key("picks-done")
                .role("button")
                .label(t("Stop selecting (Esc)").to_string())
                .help(t("Stop selecting (Esc)").to_string())
                .size(34.0, 34.0)
                .radius(17.0)
                .center()
                .hover_fill(p.card_hover)
                .child(icons::line("x", 16.0, p.dim).a11y_hidden())
                .on_press(move |s: &mut Ui| shelf.board(s).picks.clear()),
        )
        .child(text(fill(t("{} selected"), &[&count.to_string()])).font(ty::HEADING).color(p.text))
        .child(el().grow(1.0));
    for b in buttons {
        r = r.child(b);
    }
    r.transition(Transition::offset(0.0, 40.0).combined(Transition::opacity()))
        .transition_motion(motion::POP, motion::SNAP_EXIT)
}

/// The check on a picked tile.
pub fn check_mark(p: &Pal) -> El {
    el().absolute(8.0, 8.0)
        .size(24.0, 24.0)
        .radius(12.0)
        .center()
        .fill(p.accent)
        .child(icons::line("check", 14.0, Color::WHITE))
        .inert()
        .transition(Transition::scale(0.5).allow_small_scale())
        .transition_motion(motion::MORPH, motion::SNAP_EXIT)
        .a11y_hidden()
}

/// What an empty grid says.
pub fn empty(p: &Pal, s: &Ui, picture: &str, title: &str, text_: &str) -> El {
    col()
        .w_full()
        .py(60.0)
        .gap(10.0)
        .items_center()
        .child(s.pics.view(picture, 96.0))
        .child(text(title.to_string()).font(ty::TITLE).color(p.text))
        .child(text(text_.to_string()).font(ty::BODY).color(p.dim).wrap().max_w(420.0))
        .transition(Transition::offset(0.0, 14.0).combined(Transition::opacity()))
        .transition_motion(motion::GLIDE, motion::SNAP_EXIT)
}
