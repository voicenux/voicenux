//! The editor of a stack: sounds one after another and over each other on lanes, like clips on
//! the timeline of a video editor. The sounds of the soundboard are on the left: a click puts
//! one at the playhead, and the playhead moves to its end, so clicks make a row. Or drag one onto
//! a lane. Listening plays in the headphones only.
//!
//! Mouse: drag a sound to move it, along its lane or to another one, and its ends to cut it. It
//! sticks to the ends of the others and to the playhead; with Alt held it goes anywhere. A sound
//! never covers another on its lane: it moves to the nearest free lane. Click the ruler or an
//! empty lane to move the playhead. Ctrl with the wheel zooms, the wheel alone scrolls. Keys:
//! Space listens or pauses, ← and → move the playhead and Alt with them the picked sound (Shift
//! for bigger steps, Ctrl for smaller ones), S splits the picked sound at the playhead, Ctrl+D
//! doubles it, Delete removes it, + and − zoom, 0 shows all, Ctrl+Z undoes, Ctrl+S saves, Escape
//! lets go of the picked sound, then closes.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::shape::{LineCap, Shape};
use rune::{
    Color, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, ScrollSpec, TextEdit, Tween, Tx, canvas, col, el, row, text,
};

use super::dialogs::Dialog;
use super::theme::{Pal, ty};
use super::widgets::{self, Kind};
use super::{Ui, icons, settings, trim, with_key};
use crate::i18n::{fill, t, t_dyn};
use crate::soundboard::stack::{self, Clip, LANES};
use crate::soundboard::{self, RATE, SoundData};
use crate::state::St;

/// Height of the time ruler over the lanes.
const RULER: f32 = 26.0;
/// Height of a lane, and the room between two.
const LANE: f32 = 58.0;
const GAP: f32 = 6.0;
/// Room left and right of the time, so a sound at the very start can be grabbed by its end.
const MARGIN: f32 = 12.0;
/// How far from its end a sound can be grabbed to cut it.
const EDGE: f32 = 7.0;
/// How close a dragged sound comes to an end or the playhead before it sticks to it, in points.
const SNAP: f32 = 8.0;
/// The shortest part of a sound, in seconds.
const SHORTEST: f32 = 0.05;
/// The shortest stretch the editor zooms in to, in seconds.
const CLOSEST: f32 = 0.05;
/// Width of the list of sounds on the left.
const BIN: f32 = 230.0;
/// How finely waveforms are kept, at least and at most.
const PEAKS: (usize, usize) = (800, 60_000);
/// The highest volume of a sound in the stack.
const LOUDEST: f32 = 2.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Start,
    End,
}

/// What is under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Zone {
    /// The ruler: a click moves the playhead there.
    Ruler,
    /// A sound in the stack, by its place in the list.
    Clip(usize),
    /// An end of one, to cut it.
    Edge(usize, Side),
    /// A lane where no sound is: a click moves the playhead there.
    Empty,
}

/// What a drag moves.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    Head,
    /// A sound, and how far after its start it was grabbed, in seconds.
    Move(usize, f32),
    /// An end of a sound, and how far the pointer is from it, in points.
    Edge(usize, Side, f32),
}

/// The audio of a sound in the stack, all of it, and its waveform.
struct Part {
    data: Arc<SoundData>,
    peaks: Rc<Vec<f32>>,
    length: f32,
}

pub struct Stack {
    /// The stack, None for a new one, which is added on Save.
    id: Option<String>,
    name: TextEdit,
    icon: String,
    /// The folder a new stack goes to.
    folder: Option<String>,
    clips: Vec<Clip>,
    /// What is saved, to know if there is something to lose.
    saved: (Vec<Clip>, String, String),
    /// Earlier states for Ctrl+Z, and undone ones for Ctrl+Shift+Z.
    undo: Vec<Vec<Clip>>,
    redo: Vec<Vec<Clip>>,
    /// What the last entry of `undo` came before. More of the same, like turning one volume,
    /// adds no new entry.
    last_change: Option<(usize, &'static str)>,
    parts: HashMap<String, Part>,
    /// The picked sound, by its place in `clips`.
    picked: Option<usize>,
    /// The part on screen, where it starts and how long it is. None shows all.
    zoom: Option<(f32, f32)>,
    /// How long all is while a drag goes on, so the time under the pointer stays put.
    hold: Option<f32>,
    head: f32,
    /// When listening started, while it plays.
    playing: Option<Instant>,
    /// Where listening started and where it stops.
    from: f32,
    until: f32,
    /// Listening went on when a drag began, so it goes on after.
    resume: bool,
    hover: Option<Zone>,
    pointer: (f32, f32),
    dragging: Option<Grab>,
    /// The time a dragged sound sticks to, shown as a line.
    snap: Option<f32>,
    /// A sound dragged in from the list: which, and where it would land.
    incoming: Option<(String, f32, u32)>,
    /// The width of the lanes as drawn last, and where they are in the window.
    width: Cell<f32>,
    rect: Cell<[f32; 4]>,
    search: TextEdit,
}

/// Opens the editor of a stack.
pub fn open(s: &mut Ui, id: &str) {
    let Some(sound) = s.st.library.borrow().find(id).cloned() else { return };
    let mut sk = Stack::new(Some(id.to_string()), t_dyn(&sound.name), sound.icon.clone(), sound.folder.clone());
    for c in sound.stack.unwrap_or_default() {
        // A sound that is gone, or that does not load, leaves the stack.
        if sk.part(&s.st, &c.sound).is_some() {
            sk.clips.push(c);
        }
    }
    sk.saved.0 = sk.clips.clone();
    s.open_dialog(Dialog::Stack(Box::new(sk)));
}

/// Opens the editor of a new stack, with these sounds one after another.
pub fn open_new(s: &mut Ui, sounds: &[String]) {
    let folder = s.sounds.board.folder.clone();
    let mut sk = Stack::new(None, t("New stack").to_string(), "clapper-board".into(), folder);
    for id in sounds {
        sk.add(&s.st, id, sk.head, 0);
    }
    sk.undo.clear();
    sk.picked = None;
    sk.head = 0.0;
    s.open_dialog(Dialog::Stack(Box::new(sk)));
}

/// The editor went away: listening stops.
pub fn closed(s: &mut Ui, mut sk: Stack) {
    sk.stop(&s.st);
}

fn stack(s: &mut Ui) -> Option<&mut Stack> {
    s.dialogs.iter_mut().rev().find_map(|d| match d {
        Dialog::Stack(sk) => Some(&mut **sk),
        _ => None,
    })
}

fn name_edit(s: &mut Ui) -> &mut TextEdit {
    &mut stack(s).expect("the stack editor is open").name
}

fn search_edit(s: &mut Ui) -> &mut TextEdit {
    &mut stack(s).expect("the stack editor is open").search
}

fn seconds(v: f32) -> String {
    format!("{v:.2} s")
}

fn lane_y(lane: u32) -> f32 {
    RULER + GAP + lane as f32 * (LANE + GAP)
}

/// The color of a lane: blues and cyan of the gradient, each lane its own.
fn lane_color(p: &Pal, lane: u32) -> Color {
    match lane % 3 {
        0 => p.grad[0],
        1 => p.grad[1].mix(p.grad[2], 0.35),
        _ => p.grad[2].mix(p.grad[0], 0.3),
    }
}

/// How wide a stack is on its tile.
pub const TILE_W: f32 = 116.0;

/// A stack on its tile, like the editor in small: its sounds as clips on their lanes, each with
/// its picture. Up to three lanes show. While it plays, a playhead moves over them. None for a
/// stack without sounds: it shows its own picture.
pub fn tile_art(s: &Ui, p: &Pal, key: &str, clips: &[Clip], head: Option<&Tween<[f32; 2]>>) -> Option<El> {
    const W: f32 = TILE_W;
    const H: f32 = 86.0;
    let len = stack::length(clips);
    let mut lanes: Vec<u32> = clips.iter().map(|c| c.lane).collect();
    lanes.sort_unstable();
    lanes.dedup();
    lanes.truncate(3);
    if lanes.is_empty() || len <= 0.0 {
        return None;
    }
    // Fewer lanes are taller. The pictures are a bit bigger than their clips.
    let (lane, gap) = match lanes.len() {
        1 => (34.0, 0.0),
        2 => (28.0, 8.0),
        _ => (22.0, 6.0),
    };
    let size = lane + 8.0;
    let all = lanes.len() as f32 * (lane + gap) - gap;
    let top = (H - all) / 2.0;
    let track = if p.dark { Color::WHITE.alpha(0.05) } else { p.accent.alpha(0.07) };
    let mut sh = Shape::new();
    for i in 0..lanes.len() {
        sh = sh.rounded_rect([0.0, top + i as f32 * (lane + gap), W, lane], lane * 0.4, track);
    }
    let lib = s.st.library.borrow();
    let mut art = el().size(W, H).inert().a11y_hidden();
    let mut pics = Vec::new();
    for (k, c) in clips.iter().enumerate() {
        let Some(i) = lanes.iter().position(|l| *l == c.lane) else { continue };
        let y = top + i as f32 * (lane + gap);
        // Short clips still have room for their picture.
        let w = (c.len() / len * W).max(lane).min(W);
        let x = (c.at / len * W).min(W - w);
        sh = sh.rounded_rect([x, y, w, lane], lane * 0.35, lane_color(p, c.lane).mix(p.popover, 0.3));
        // A waveform after the picture, made up: the tile has no audio.
        let mut wx = x + lane * 0.8 + 3.0;
        let mid = y + lane / 2.0;
        while wx < x + w - 4.0 {
            let v = ((wx * 0.7 + k as f32 * 1.9).sin() * (wx * 0.23).cos()).abs() * 0.75 + 0.25;
            let half = v * (lane - 12.0) / 2.0;
            sh = sh.line([wx, mid - half], [wx, mid + half], 1.6, LineCap::Round, Color::WHITE.alpha(0.55));
            wx += 3.0;
        }
        if let Some(sound) = lib.find(&c.sound) {
            pics.push(el().absolute(x + lane / 2.0 - size / 2.0, mid - size / 2.0).child(widgets::lift_pic(
                &s.lifts,
                key,
                s.pics.view(&sound.icon, size),
            )));
        }
    }
    art = art.child(el().absolute(0.0, 0.0).size(W, H).shape(sh)).children(pics);
    if let Some(head) = head {
        art = art.child(
            el().absolute(-1.0, top - 6.0)
                .size(2.0, all + 12.0)
                .radius(1.0)
                .fill(Color::WHITE)
                .box_shadow(rune::Shadow { blur: 8.0, color: p.glow, ..Default::default() })
                .live_offset(head),
        );
    }
    Some(art)
}

impl Stack {
    fn new(id: Option<String>, name: String, icon: String, folder: Option<String>) -> Stack {
        Stack {
            id,
            saved: (Vec::new(), name.clone(), icon.clone()),
            name: TextEdit::new(name),
            icon,
            folder,
            clips: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_change: None,
            parts: HashMap::new(),
            picked: None,
            zoom: None,
            hold: None,
            head: 0.0,
            playing: None,
            from: 0.0,
            until: 0.0,
            resume: false,
            hover: None,
            pointer: (0.0, 0.0),
            dragging: None,
            snap: None,
            incoming: None,
            width: Cell::new(700.0),
            rect: Cell::new([0.0; 4]),
            search: TextEdit::new(""),
        }
    }

    fn changed(&self) -> bool {
        let (clips, name, icon) = &self.saved;
        self.clips != *clips || self.name.text.trim() != name.trim() || self.icon != *icon
    }

    /// The audio of a sound, loaded the first time.
    fn part(&mut self, st: &St, id: &str) -> Option<&Part> {
        if !self.parts.contains_key(id) {
            let data = st.sound(id).filter(|s| !s.is_stack()).and_then(|_| st.sound_uncut(id))?;
            let length = data.frames.len() as f32 / RATE as f32;
            if length < SHORTEST {
                return None;
            }
            let peaks = Rc::new(soundboard::peaks(&data, (data.frames.len() / 64).clamp(PEAKS.0, PEAKS.1)));
            self.parts.insert(id.to_string(), Part { data, peaks, length });
        }
        self.parts.get(id)
    }

    /// How long the time line is: a bit more than the stack, so there is room after it.
    fn world(&self) -> f32 {
        self.hold.unwrap_or_else(|| (stack::length(&self.clips) * 1.25 + 0.5).max(4.0))
    }

    /// The part of the time on screen: where it starts and how long it is.
    fn view(&self) -> (f32, f32) {
        let world = self.world();
        match self.zoom {
            Some((from, span)) if span < world => (from.clamp(0.0, world - span), span),
            _ => (0.0, world),
        }
    }

    /// Where a time is on the lanes, and back.
    fn x(&self, t: f32) -> f32 {
        let (from, span) = self.view();
        MARGIN + (t - from) / span * (self.width.get() - 2.0 * MARGIN).max(1.0)
    }

    fn t(&self, x: f32) -> f32 {
        let (from, span) = self.view();
        from + (x - MARGIN) / (self.width.get() - 2.0 * MARGIN).max(1.0) * span
    }

    /// Seconds in a point.
    fn per_point(&self) -> f32 {
        self.view().1 / (self.width.get() - 2.0 * MARGIN).max(1.0)
    }

    /// The lanes shown: the ones in use and a free one under them, three at least.
    fn lanes(&self) -> u32 {
        self.clips.iter().map(|c| c.lane + 2).max().unwrap_or(0).clamp(3, LANES)
    }

    fn lane_at(&self, y: f32) -> u32 {
        (((y - RULER - GAP / 2.0) / (LANE + GAP)).floor().max(0.0) as u32).min(self.lanes() - 1)
    }

    fn height(&self) -> f32 {
        lane_y(self.lanes())
    }

    /// Whether `at..end` on `lane` is free, but for the sound `except`.
    fn fits(&self, lane: u32, at: f32, end: f32, except: Option<usize>) -> bool {
        self.clips.iter().enumerate().all(|(i, c)| Some(i) == except || !c.overlaps(lane, at, end))
    }

    /// The lane nearest to `want` where `at..end` is free.
    fn free_lane(&self, want: u32, at: f32, end: f32, except: Option<usize>) -> Option<u32> {
        let want = want.min(LANES - 1) as i64;
        (0..LANES as i64)
            .flat_map(|d| [want + d, want - d])
            .filter(|l| (0..LANES as i64).contains(l))
            .map(|l| l as u32)
            .find(|l| self.fits(*l, at, end, except))
    }

    /// The nearest of the times a dragged sound sticks to, within reach of one of `times`: how
    /// far to move, and to which time. They are the start, the playhead and the ends of the
    /// other sounds.
    fn stick(&self, times: &[f32], except: Option<usize>) -> Option<(f32, f32)> {
        let reach = SNAP * self.per_point();
        let mut marks = vec![0.0, self.head];
        for (_, c) in self.clips.iter().enumerate().filter(|(i, _)| Some(*i) != except) {
            marks.extend([c.at, c.end()]);
        }
        marks
            .into_iter()
            .flat_map(|m| times.iter().map(move |t| (m - t, m)))
            .filter(|(d, _)| d.abs() <= reach)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    }

    /// Keeps the sounds as they are now for Ctrl+Z, before a change. Changes of the same kind
    /// to the same sound right after each other keep only the first state.
    fn remember(&mut self, what: Option<(usize, &'static str)>) {
        if what.is_some() && what == self.last_change {
            return;
        }
        if self.undo.last() != Some(&self.clips) {
            self.undo.push(self.clips.clone());
        }
        self.redo.clear();
        self.last_change = what;
    }

    /// Goes back one change, or forward again.
    fn step_history(&mut self, st: &St, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(clips) = from.pop() else { return };
        to.push(std::mem::replace(&mut self.clips, clips));
        self.last_change = None;
        self.picked = self.picked.filter(|i| *i < self.clips.len());
        self.stop(st);
    }

    /// Puts a sound in the stack at `at`, on `lane` or the nearest free one, and picks it. It
    /// plays the part its cut says, or without one all but the silent edges. Gives false when
    /// it does not load.
    fn add(&mut self, st: &St, id: &str, at: f32, lane: u32) -> bool {
        let Some(sound) = st.sound(id) else { return false };
        let Some(part) = self.part(st, id) else { return false };
        // A cut of a sound that plays backwards is a cut of the reversed sound: not this one.
        let (from, to) = if sound.is_trimmed() && !sound.reverse {
            (sound.start.clamp(0.0, part.length), sound.end.unwrap_or(part.length).clamp(0.0, part.length))
        } else {
            soundboard::audible(&part.data)
        };
        let (from, to) = if to - from < SHORTEST { (0.0, part.length) } else { (from, to) };
        let len = to - from;
        let at = at.max(0.0);
        // No room there on any lane: after the last sound of its lane.
        let (at, lane) = match self.free_lane(lane, at, at + len, None) {
            Some(l) => (at, l),
            None => {
                let lane = lane.min(LANES - 1);
                (self.clips.iter().filter(|c| c.lane == lane).map(Clip::end).fold(0.0, f32::max), lane)
            }
        };
        self.stop(st);
        self.remember(None);
        self.clips.push(Clip { sound: id.to_string(), lane, at, from, to, volume: sound.volume });
        self.picked = Some(self.clips.len() - 1);
        true
    }

    /// Moves a sound to `at` on `lane`, or the nearest free lane. It sticks to the times of
    /// [`Self::stick`] unless `free`.
    fn move_clip(&mut self, i: usize, at: f32, lane: u32, free: bool) {
        let len = self.clips[i].len();
        let mut at = at.max(0.0);
        self.snap = None;
        if !free
            && let Some((d, m)) = self.stick(&[at, at + len], Some(i))
            && at + d >= 0.0
        {
            at += d;
            self.snap = Some(m);
        }
        match self.free_lane(lane, at, at + len, Some(i)) {
            Some(lane) => {
                self.clips[i].at = at;
                self.clips[i].lane = lane;
            }
            None => self.snap = None,
        }
    }

    /// Cuts a sound at one end, to time `t`. The start moves in the stack and in the sound
    /// together, so what plays stays where it was. Neither end goes past the sound next to it.
    fn cut(&mut self, i: usize, side: Side, t: f32, free: bool) {
        let c = self.clips[i].clone();
        let length = self.parts.get(&c.sound).map_or(c.to, |p| p.length);
        let others = || self.clips.iter().enumerate().filter(move |(j, o)| *j != i && o.lane == c.lane).map(|(_, o)| o);
        let before = others().filter(|o| o.end() <= c.at + 1e-3).map(Clip::end).fold(0.0, f32::max);
        let after = others().filter(|o| o.at >= c.end() - 1e-3).map(|o| o.at).fold(f32::INFINITY, f32::min);
        let mut t = t;
        self.snap = None;
        if !free && let Some((d, m)) = self.stick(&[t], Some(i)) {
            t += d;
            self.snap = Some(m);
        }
        let got = match side {
            Side::Start => {
                let lo = before.max(c.at - c.from);
                let at = t.clamp(lo, (c.end() - SHORTEST).max(lo));
                self.clips[i].from = c.from + (at - c.at);
                self.clips[i].at = at;
                at
            }
            Side::End => {
                let lo = c.at + SHORTEST;
                let end = t.clamp(lo, after.min(c.at + length - c.from).max(lo));
                self.clips[i].to = c.from + (end - c.at);
                end
            }
        };
        if self.snap.is_some_and(|m| (m - got).abs() > 1e-4) {
            self.snap = None;
        }
    }

    /// Puts the picked sound at a time typed in, on its lane or the nearest free one.
    fn place(&mut self, st: &St, at: f32) {
        let Some(i) = self.picked else { return };
        let c = &self.clips[i];
        let at = at.max(0.0);
        let Some(lane) = self.free_lane(c.lane, at, at + c.len(), Some(i)) else { return };
        self.stop(st);
        self.remember(None);
        self.clips[i].at = at;
        self.clips[i].lane = lane;
    }

    /// Gives the picked sound a length typed in, as far as its sound and the next one allow.
    fn set_length(&mut self, st: &St, len: f32) {
        let Some(i) = self.picked else { return };
        self.stop(st);
        self.remember(None);
        let at = self.clips[i].at;
        self.cut(i, Side::End, at + len.max(SHORTEST), true);
    }

    /// Moves the picked sound by `dt`, as far as it can go on its lane.
    fn nudge(&mut self, st: &St, dt: f32) {
        let Some(i) = self.picked else { return };
        let c = self.clips[i].clone();
        let at = (c.at + dt).max(0.0);
        if !self.fits(c.lane, at, at + c.len(), Some(i)) {
            return;
        }
        self.stop(st);
        self.remember(Some((i, "nudge")));
        self.clips[i].at = at;
    }

    /// Splits the picked sound in two at the playhead.
    fn split(&mut self, st: &St) {
        let Some(i) = self.picked else { return };
        let c = self.clips[i].clone();
        let t = self.head;
        if t < c.at + SHORTEST || t > c.end() - SHORTEST {
            return;
        }
        self.stop(st);
        self.remember(None);
        let cut = c.from + (t - c.at);
        self.clips[i].to = cut;
        self.clips.insert(i + 1, Clip { at: t, from: cut, ..c });
        self.picked = Some(i + 1);
    }

    /// Puts a copy of the picked sound right after it.
    fn double(&mut self, st: &St) {
        let Some(i) = self.picked else { return };
        let c = self.clips[i].clone();
        let at = c.end();
        let Some(lane) = self.free_lane(c.lane, at, at + c.len(), None) else { return };
        self.stop(st);
        self.remember(None);
        self.clips.push(Clip { at, lane, ..c });
        self.picked = Some(self.clips.len() - 1);
    }

    fn remove(&mut self, st: &St) {
        let Some(i) = self.picked.take() else { return };
        self.stop(st);
        self.remember(None);
        self.clips.remove(i);
    }

    fn set_volume(&mut self, i: usize, v: f32) {
        if i < self.clips.len() {
            self.remember(Some((i, "volume")));
            self.clips[i].volume = v.clamp(0.0, LOUDEST);
        }
    }

    fn set_head(&mut self, v: f32) {
        self.head = v.clamp(0.0, self.world());
    }

    /// Moves the playhead and goes on listening from there if it was playing.
    fn seek(&mut self, st: &St, v: f32) {
        let was = self.playing.is_some();
        self.stop(st);
        self.set_head(v);
        if was {
            self.toggle_play(st);
        }
        self.keep_in_view();
    }

    /// Zooms in by `factor` (out below 1) and keeps `around` where it is on screen. A factor of
    /// 0 shows all again.
    fn zoom(&mut self, factor: f32, around: f32) {
        let world = self.world();
        let (from, span) = self.view();
        let new_span = if factor <= 0.0 { world } else { (span / factor).clamp(CLOSEST.min(world), world) };
        if new_span >= world - 1e-4 {
            self.zoom = None;
            return;
        }
        let at = ((around - from) / span).clamp(0.0, 1.0);
        self.zoom = Some(((around - at * new_span).clamp(0.0, world - new_span), new_span));
    }

    fn pan(&mut self, dt: f32) {
        if let Some((from, span)) = self.zoom {
            self.zoom = Some(((from + dt).clamp(0.0, (self.world() - span).max(0.0)), span));
        }
    }

    fn keep_in_view(&mut self) {
        let (from, span) = self.view();
        if self.zoom.is_some() && (self.head > from + span || self.head < from) {
            self.pan(self.head - from - span * 0.05);
        }
    }

    fn zone(&self, x: f32, y: f32) -> Zone {
        if y < RULER {
            return Zone::Ruler;
        }
        let lane = self.lane_at(y);
        let top = lane_y(lane);
        if y < top || y > top + LANE {
            return Zone::Empty;
        }
        for (i, c) in self.clips.iter().enumerate().filter(|(_, c)| c.lane == lane) {
            let (a, b) = (self.x(c.at), self.x(c.end()));
            // Short sounds keep their middle third for moving.
            let reach = EDGE.min((b - a) / 3.0);
            if x >= a - 3.0 && x <= a + reach {
                return Zone::Edge(i, Side::Start);
            }
            if x >= b - reach && x <= b + 3.0 {
                return Zone::Edge(i, Side::End);
            }
            if x > a && x < b {
                return Zone::Clip(i);
            }
        }
        Zone::Empty
    }

    /// The playhead sticks to the ends of the sounds, unless `free`.
    fn aim(&self, x: f32, free: bool) -> f32 {
        let t = self.t(x).max(0.0);
        if free {
            return t;
        }
        let reach = SNAP * self.per_point();
        self.clips
            .iter()
            .flat_map(|c| [c.at, c.end()])
            .filter(|m| (m - t).abs() <= reach)
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
            .unwrap_or(t)
    }

    /// Where a sound dragged in from the list would land, for the pointer at `wx`, `wy` in the
    /// window. None outside the lanes.
    fn landing(&mut self, st: &St, id: &str, wx: f32, wy: f32, free: bool) -> Option<(f32, u32)> {
        let [rx, ry, rw, rh] = self.rect.get();
        let (x, y) = (wx - rx, wy - ry);
        if x < 0.0 || y < RULER || x > rw || y > rh {
            return None;
        }
        let len = {
            let part = self.part(st, id)?;
            let (a, b) = soundboard::audible(&part.data);
            b - a
        };
        let mut at = self.t(x).max(0.0);
        if !free && let Some((d, _)) = self.stick(&[at, at + len], None) {
            at = (at + d).max(0.0);
        }
        let lane = self.free_lane(self.lane_at(y), at, at + len, None)?;
        Some((at, lane))
    }

    fn toggle_play(&mut self, st: &St) {
        if self.playing.is_some() {
            self.stop(st);
            return;
        }
        let end = stack::length(&self.clips);
        if end <= 0.0 {
            return;
        }
        let from = if self.head >= end - 0.02 { 0.0 } else { self.head };
        let parts: Vec<(&Clip, &SoundData)> =
            self.clips.iter().filter_map(|c| Some((c, &*self.parts.get(&c.sound)?.data))).collect();
        let all = stack::mix(&parts);
        let rest = if from > 0.0 { soundboard::trim(&all, from, None) } else { all };
        self.from = from;
        self.until = end;
        self.head = from;
        st.preview(Arc::new(rest), 1.0);
        self.playing = Some(Instant::now());
    }

    fn stop(&mut self, st: &St) {
        if self.playing.take().is_some() {
            st.stop_preview();
        }
    }

    /// The playhead moves while listening.
    fn follow(&mut self, st: &St) {
        let Some(started) = self.playing else { return };
        match st.preview_progress() {
            Some(p) => self.head = self.from + p * (self.until - self.from),
            None if started.elapsed() > Duration::from_millis(250) => {
                self.playing = None;
                self.head = self.from;
            }
            None => {}
        }
        self.keep_in_view();
    }

    fn save(&mut self, st: &St) {
        self.stop(st);
        let name = match self.name.text.trim() {
            "" => t("New stack").to_string(),
            n => n.to_string(),
        };
        match &self.id {
            Some(id) => {
                let Some(mut sound) = st.library.borrow().find(id).cloned() else { return };
                if name != t_dyn(&sound.name) {
                    sound.name = name.clone();
                }
                sound.icon = self.icon.clone();
                sound.stack = Some(self.clips.clone());
                st.update_sound(sound);
            }
            None => self.id = Some(st.add_stack(&name, &self.icon, self.clips.clone(), self.folder.clone())),
        }
        self.saved = (self.clips.clone(), name, self.icon.clone());
    }

    /// The lanes, the sounds on them, the ruler and the playhead, in the points of a box `w`
    /// wide.
    fn shape(&self, p: &Pal, w: f32) -> Shape {
        let ink = p.text;
        let h = self.height();
        let mut sh = Shape::new();
        for l in 0..self.lanes() {
            sh = sh.rounded_rect([4.0, lane_y(l), w - 8.0, LANE], 10.0, ink.alpha(0.04));
        }
        // The ruler: ticks along its foot.
        let (from, span) = self.view();
        let (step, parts) = trim::ruler_steps((w - 2.0 * MARGIN) / span);
        let small = step / parts as f32;
        let (first, last) = ((from / small).ceil() as u32, ((from + span) / small).floor() as u32);
        for i in first..=last.min(first + 2000) {
            let x = self.x(i as f32 * small).round();
            let (len, alpha) = if i % parts == 0 { (8.0, 0.5) } else { (4.0, 0.25) };
            sh = sh.rect([x - 0.5, RULER - len, 1.0, len], ink.alpha(alpha));
        }
        sh = sh.rect([0.0, RULER - 0.5, w, 1.0], ink.alpha(0.15));
        // Where a click would put the playhead.
        if self.dragging.is_none() && matches!(self.hover, Some(Zone::Ruler | Zone::Empty)) {
            let x = self.x(self.aim(self.pointer.0, false));
            sh = sh.rect([x - 0.5, 2.0, 1.0, h - 4.0], ink.alpha(0.25));
        }
        for (i, c) in self.clips.iter().enumerate() {
            let picked = self.picked == Some(i);
            let lit = picked
                || matches!(self.hover, Some(Zone::Clip(j) | Zone::Edge(j, _)) if j == i && self.dragging.is_none());
            sh = self.clip_shape(sh, p, c, w, picked, lit);
        }
        // A sound dragged in from the list, where it would land.
        if let Some((id, at, lane)) = &self.incoming
            && let Some(part) = self.parts.get(id)
        {
            let (a, b) = soundboard::audible(&part.data);
            let (x0, x1) = (self.x(*at), self.x(at + b - a));
            let y = lane_y(*lane);
            sh = sh
                .rounded_rect([x0 - 2.0, y - 2.0, x1 - x0 + 4.0, LANE + 4.0], 11.0, Color::WHITE.alpha(0.8))
                .rounded_rect([x0, y, x1 - x0, LANE], 9.0, lane_color(p, *lane).alpha(0.85));
        }
        if let Some(m) = self.snap {
            let x = self.x(m);
            sh = sh.rect([x - 1.0, RULER, 2.0, h - RULER], p.accent_text);
        }
        // The playhead, with its knob in the ruler.
        let x = self.x(self.head);
        sh = sh.rect([x - 1.0, 6.0, 2.0, h - 8.0], Color::WHITE);
        let big = self.dragging == Some(Grab::Head);
        let (half, tall) = if big { (8.0, 17.0) } else { (6.5, 14.0) };
        sh.fill(
            vec![
                [x - half, 2.0],
                [x + half, 2.0],
                [x + half, 2.0 + tall - half],
                [x, 2.0 + tall],
                [x - half, 2.0 + tall - half],
            ],
            Color::WHITE,
        )
    }

    /// One sound on its lane: a block in the color of the lane, its waveform, and grips at its
    /// ends while picked or pointed at.
    fn clip_shape(&self, mut sh: Shape, p: &Pal, c: &Clip, w: f32, picked: bool, lit: bool) -> Shape {
        let (x0, x1) = (self.x(c.at), self.x(c.end()));
        if x1 < -4.0 || x0 > w + 4.0 {
            return sh;
        }
        let y = lane_y(c.lane);
        let cw = (x1 - x0).max(3.0);
        let color = lane_color(p, c.lane);
        if picked {
            sh = sh.rounded_rect([x0 - 2.0, y - 2.0, cw + 4.0, LANE + 4.0], 11.0, Color::WHITE);
        }
        let fill = if picked || lit { color } else { color.mix(p.popover, 0.3) };
        sh = sh.rounded_rect([x0, y, cw, LANE], 9.0, fill);
        if let Some(part) = self.parts.get(&c.sound) {
            let (top, bottom) = (y + 24.0, y + LANE - 5.0);
            let mid = (top + bottom) / 2.0;
            let n = part.peaks.len();
            let per = self.per_point();
            let index = |t: f32| ((t / part.length * n as f32).max(0.0) as usize).min(n - 1);
            let mut x = x0.max(0.0) + 4.0;
            while x < x1.min(w) - 3.0 {
                let ta = c.from + (self.t(x) - c.at);
                let (a, b) = (index(ta), index(ta + 3.0 * per));
                let peak = part.peaks[a..(b + 1).min(n)].iter().fold(0.0f32, |m, v| m.max(*v));
                let half = ((peak * c.volume.min(1.0)).powf(0.7) * (bottom - top) / 2.0).max(0.75);
                sh = sh.line([x, mid - half], [x, mid + half], 1.8, LineCap::Round, Color::WHITE.alpha(0.55));
                x += 3.0;
            }
        }
        if (picked || lit) && cw > 24.0 {
            let grip = Color::WHITE.alpha(0.9);
            for gx in [x0 + 3.0, x1 - 7.0] {
                sh = sh.rounded_rect([gx, y + LANE / 2.0 - 11.0, 4.0, 22.0], 2.0, grip);
            }
        }
        sh
    }
}

/// Keys of the editor. Typing in a field keeps its keys, and Ctrl+S always saves.
pub fn on_key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let st = s.st.clone();
    let in_field = tx.focused().is_some_and(|k| k.starts_with("stack-name") || k.starts_with("stack-search"));
    let typing = s.typing_key.is_some() || in_field;
    let Some(sk) = stack(s) else { return false };
    let m = ev.mods;
    if let Key::Command('s') = ev.key {
        sk.save(&st);
        s.dialogs.pop();
        return true;
    }
    if typing {
        return false;
    }
    let step = if m.shift {
        1.0
    } else if m.ctrl {
        0.01
    } else {
        0.1
    };
    match &ev.key {
        Key::Text(c) if c == " " => sk.toggle_play(&st),
        Key::Left if m.alt => sk.nudge(&st, -step),
        Key::Right if m.alt => sk.nudge(&st, step),
        Key::Left => sk.seek(&st, sk.head - step),
        Key::Right => sk.seek(&st, sk.head + step),
        Key::Home => sk.seek(&st, 0.0),
        Key::End => sk.seek(&st, stack::length(&sk.clips)),
        Key::Delete | Key::Backspace => sk.remove(&st),
        Key::Text(c) if c.eq_ignore_ascii_case("s") => sk.split(&st),
        Key::Command('d') => sk.double(&st),
        Key::Command('f') => tx.focus("stack-search-field", true),
        Key::Text(c) if c == "+" || c == "=" => sk.zoom(1.6, sk.head),
        Key::Text(c) if c == "-" || c == "−" => sk.zoom(1.0 / 1.6, sk.head),
        Key::Text(c) if c == "0" => sk.zoom(0.0, 0.0),
        Key::Command('z') if m.shift => sk.step_history(&st, false),
        Key::Command('z') => sk.step_history(&st, true),
        Key::Command('y') => sk.step_history(&st, false),
        Key::Escape if sk.picked.is_some() => sk.picked = None,
        Key::Escape => s.close_dialog(),
        _ => return false,
    }
    true
}

/// While listening, the playhead moves. Gives true when it did.
pub fn poll(s: &mut Ui) -> bool {
    let st = s.st.clone();
    match stack(s) {
        Some(sk) if sk.playing.is_some() => {
            sk.follow(&st);
            true
        }
        _ => false,
    }
}

/// Listening goes on: the window checks back often.
pub fn busy(s: &Ui) -> bool {
    s.dialogs.iter().any(|d| matches!(d, Dialog::Stack(sk) if sk.playing.is_some()))
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, sk: &Stack, key: &str, size: (f32, f32)) -> El {
    if let Some(r) = cx.layout("stack-lanes") {
        sk.width.set(r[2].max(200.0));
        sk.rect.set(r);
    }
    let width = (size.0 - 48.0).clamp(760.0, 1240.0);
    let main =
        col().grow(1.0).min_w(0.0).gap(12.0).child(transport(p, sk)).child(lanes(s, p, sk)).child(inspector(s, p, sk));
    let body = row().w_full().px(20.0).pt(6.0).pb(14.0).gap(16.0).child(bin(s, p, sk, sk.height() + 112.0)).child(main);
    let mut hints = row().gap(18.0).center();
    for (keys, what) in [
        (vec![t("Spacebar")], t("Listen")),
        (vec!["Alt"], t("Move freely")),
        (vec!["S"], t("Split at the playhead")),
        (vec![t("Ctrl"), "Z"], t("Undo")),
    ] {
        let mut item = row().gap(4.0).center_y();
        for k in keys {
            item = item.child(widgets::keycap(p, k));
        }
        hints = hints.child(item.child(text(what.to_string()).font(ty::SMALL).color(p.dim).ml(2.0)));
    }
    let footer = row()
        .w_full()
        .px(20.0)
        .py(14.0)
        .gap(16.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], p.line)
        .child(
            text(t("Listening plays in your headphones only.").to_string())
                .font(ty::SMALL)
                .color(p.dim)
                .grow(1.0)
                .truncate(),
        )
        .child(
            widgets::button(p, "stack-cancel", None, t("Cancel"), Kind::Normal)
                .help(t("Close without saving (Esc)").to_string())
                .on_press(|s: &mut Ui| s.close_dialog()),
        )
        .child(
            widgets::button(p, "stack-save", None, t("Save"), Kind::Primary)
                .default_button()
                .help(with_key(t("Save the stack"), "S"))
                .on_press(|s: &mut Ui| {
                    let st = s.st.clone();
                    if let Some(sk) = stack(s) {
                        sk.save(&st);
                    }
                    s.dialogs.pop();
                }),
        );
    widgets::dialog_frame(
        p,
        key,
        width,
        size.1 * 0.95,
        !sk.changed(),
        col()
            .w_full()
            .on_key_preview(on_key)
            .child(title(s, p, sk))
            .child(body)
            .child(row().w_full().pb(12.0).center().child(hints))
            .child(footer),
        |s: &mut Ui| s.close_dialog(),
    )
}

/// The picture and the name of the stack.
fn title(s: &Ui, p: &Pal, sk: &Stack) -> El {
    let pic = el()
        .key("stack-picture")
        .role("button")
        .label(t("Change picture").to_string())
        .help(t("Change picture").to_string())
        .size(46.0, 46.0)
        .radius(14.0)
        .center()
        .fill(p.well)
        .hover_fill(p.card_hover)
        .child(s.pics.view(&sk.icon, 32.0))
        .on_press(|s: &mut Ui| {
            super::emoji_picker::open(s, |s: &mut Ui, pic: &str| {
                if let Some(sk) = stack(s) {
                    sk.icon = pic.to_string();
                }
            });
        });
    let name = widgets::input(p, &sk.name, ty::LABEL)
        .key("stack-name")
        .single_line()
        .label(t("Name").to_string())
        .color(p.text)
        .w_full()
        .on_edit(name_edit);
    row()
        .w_full()
        .px(20.0)
        .pt(18.0)
        .pb(10.0)
        .gap(12.0)
        .center_y()
        .child(pic)
        .child(row().w(320.0).h(40.0).px(12.0).center_y().radius(12.0).fill(p.well).border(1.0, p.line).child(name))
        .child(el().grow(1.0))
        .child(icons::line("chart-gantt", 20.0, p.accent_text))
}

/// The sounds of the soundboard: a click puts one at the playhead, or drag it onto a lane.
fn bin(s: &Ui, p: &Pal, sk: &Stack, h: f32) -> El {
    let words: Vec<String> = super::fold(sk.search.text.trim()).split_whitespace().map(String::from).collect();
    let own = sk.id.clone();
    let sounds: Vec<_> =
        s.st.sounds_shown()
            .into_iter()
            .filter(|x| !x.is_stack() && Some(&x.id) != own.as_ref())
            .filter(|x| {
                let name = super::fold(&format!("{} {}", t_dyn(&x.name), x.name));
                words.iter().all(|w| name.contains(w.as_str()))
            })
            .collect();
    let first = sounds.first().map(|x| x.id.clone());
    let search = widgets::search_field(
        p,
        "stack-search",
        &sk.search,
        t("Search sounds"),
        search_edit,
        |_s: &mut Ui, _tx: &mut Tx| {},
        move |s: &mut Ui, _tx: &mut Tx| {
            if let Some(id) = &first {
                add_at_head(s, id);
            }
        },
    )
    .w_full();
    let mut list = col().key("stack-bin").w_full().gap(2.0);
    for x in &sounds {
        list = list.child(bin_row(s, p, x));
    }
    if sounds.is_empty() {
        list = list.child(text(t("No sounds found").to_string()).font(ty::SMALL).color(p.dim).px(8.0).py(6.0));
    }
    col()
        .w(BIN)
        .h(h)
        .gap(8.0)
        .child(search)
        .child(
            col()
                .key("stack-bin-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(12.0)
                .child(list),
        )
        .child(
            text(t("Click to add at the playhead, or drag onto a lane.").to_string())
                .font(ty::CAPTION)
                .color(p.faint)
                .wrap(),
        )
}

fn bin_row(s: &Ui, p: &Pal, x: &soundboard::Sound) -> El {
    let (id, id_drag, id_listen) = (x.id.clone(), x.id.clone(), x.id.clone());
    let listen = el()
        .key("listen")
        .role("button")
        .label(t("Listen").to_string())
        .help(t("Listen").to_string())
        .size(28.0, 28.0)
        .radius(14.0)
        .center()
        .hover_fill(p.card)
        .group_opacity(0.0, 1.0)
        .child(icons::line("play", 14.0, p.dim).a11y_hidden())
        .on_press(move |s: &mut Ui| {
            let st = s.st.clone();
            let Some(sk) = stack(s) else { return };
            sk.stop(&st);
            let Some(sound) = st.sound(&id_listen) else { return };
            if let Some(part) = sk.part(&st, &id_listen) {
                st.preview(soundboard::playable(&sound, part.data.clone()), sound.volume);
            }
        });
    row()
        .key(format!("stack-add-{}", x.id))
        .role("button")
        .label(t_dyn(&x.name))
        .help(t("Add at the playhead").to_string())
        .w_full()
        .h(40.0)
        .pl(6.0)
        .pr(4.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .hover_fill(p.card_hover)
        .hover_group()
        .cursor(Cursor::Grab)
        .child(s.pics.view(&x.icon, 26.0))
        .child(text(t_dyn(&x.name)).font(ty::LABEL).color(p.text).truncate().grow(1.0).min_w(0.0).a11y_hidden())
        .child(listen)
        .on_press(move |s: &mut Ui| add_at_head(s, &id))
        .on_drag(move |s: &mut Ui, d: &mut Drag, tx: &mut Tx| {
            let st = s.st.clone();
            let free = tx.mods().alt;
            let [wx, wy] = d.window_point();
            let Some(sk) = stack(s) else { return };
            tx.instant();
            match d.phase {
                Phase::Down => sk.incoming = None,
                Phase::Move => {
                    sk.incoming = sk.landing(&st, &id_drag, wx, wy, free).map(|(at, lane)| (id_drag.clone(), at, lane))
                }
                Phase::Up => {
                    if let Some((id, at, lane)) = sk.incoming.take()
                        && !d.cancelled()
                    {
                        sk.add(&st, &id, at, lane);
                    }
                }
            }
        })
}

/// Puts a sound at the playhead and moves the playhead to its end, so the next one follows it.
fn add_at_head(s: &mut Ui, id: &str) {
    let st = s.st.clone();
    let Some(sk) = stack(s) else { return };
    if sk.add(&st, id, sk.head, 0) {
        let end = sk.picked.map_or(sk.head, |i| sk.clips[i].end());
        sk.set_head(end);
        sk.keep_in_view();
    } else if let Some(x) = st.sound(id) {
        s.toast(fill(t("Could not play {}"), &[&t_dyn(&x.name)]));
    }
}

/// Listen, the time, and zoom.
fn transport(p: &Pal, sk: &Stack) -> El {
    let playing = sk.playing.is_some();
    let play = widgets::button(
        p,
        "stack-play",
        Some(if playing { "pause" } else { "play" }),
        if playing { t("Pause") } else { t("Listen") },
        Kind::Primary,
    )
    .help(t("Listen or pause (Space)").to_string())
    .on_press(|s: &mut Ui| {
        let st = s.st.clone();
        if let Some(sk) = stack(s) {
            sk.toggle_play(&st);
        }
    });
    let zoom = |k: &str, icon: &str, tip: &str, keyname: &str, factor: f32| {
        widgets::icon_button(p, k.to_string(), icon, &format!("{tip} ({keyname})")).on_press(move |s: &mut Ui| {
            if let Some(sk) = stack(s) {
                sk.zoom(factor, sk.head);
            }
        })
    };
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(play)
        .child(text(seconds(sk.head)).font(ty::NUMBER).color(p.text))
        .child(text(format!("/ {}", seconds(stack::length(&sk.clips)))).font(ty::NUMBER).color(p.faint))
        .child(el().grow(1.0))
        .child(zoom("stack-out", "zoom-out", t("Zoom out"), "−", 1.0 / 1.6))
        .child(zoom("stack-in", "zoom-in", t("Zoom in"), "+", 1.6))
}

/// The lanes with the sounds on them.
fn lanes(s: &Ui, p: &Pal, sk: &Stack) -> El {
    let w = sk.width.get();
    let h = sk.height();
    let (from, span) = sk.view();
    // The labels of the ruler, as text over the drawing.
    let mut over = el().absolute(0.0, 0.0).size(w, h).inert().a11y_hidden();
    let (step, parts) = trim::ruler_steps((w - 2.0 * MARGIN) / span);
    let small = step / parts as f32;
    let long = sk.world() >= 60.0;
    let (first, last) = ((from / small).ceil() as u32, ((from + span) / small).floor() as u32);
    for i in (first..=last.min(first + 2000)).filter(|i| i % parts == 0) {
        let v = i as f32 * small;
        let x = sk.x(v).round();
        if x + 46.0 > w {
            continue;
        }
        over = over.child(
            el().absolute(x + 4.0, 4.0)
                .child(text(trim::ruler_label(v, step, long)).font(ty::KEY).color(p.text.alpha(0.55))),
        );
    }
    // The picture and name on each sound.
    for c in &sk.clips {
        let (x0, x1) = (sk.x(c.at).max(0.0), sk.x(c.end()).min(w));
        if x1 - x0 < 28.0 {
            continue;
        }
        let Some(x) = s.st.sound(&c.sound) else { continue };
        over = over.child(
            row()
                .absolute(x0, lane_y(c.lane))
                .size(x1 - x0, 24.0)
                .px(7.0)
                .pt(3.0)
                .gap(5.0)
                .center_y()
                .clip_rounded(9.0)
                .child(s.pics.view(&x.icon, 16.0))
                .child(text(t_dyn(&x.name)).font(ty::CAPTION).color(Color::WHITE).truncate().min_w(0.0)),
        );
    }
    if sk.clips.is_empty() && sk.incoming.is_none() {
        over = over.child(el().absolute(0.0, RULER).size(w, h - RULER).center().child(
            text(t("Click a sound on the left, or drag it onto a lane.").to_string()).font(ty::BODY).color(p.dim),
        ));
    }
    // The time of what is dragged or pointed at.
    let shown = match (sk.dragging, sk.hover) {
        (Some(Grab::Head), _) => Some(sk.head),
        (Some(Grab::Move(i, _)), _) => sk.clips.get(i).map(|c| c.at),
        (Some(Grab::Edge(i, side, _)), _) | (None, Some(Zone::Edge(i, side))) => {
            sk.clips.get(i).map(|c| if side == Side::Start { c.at } else { c.end() })
        }
        (None, Some(Zone::Ruler | Zone::Empty)) => Some(sk.aim(sk.pointer.0, false)),
        _ => None,
    };
    if let Some(time) = shown {
        let x = (sk.x(time) + 8.0).clamp(0.0, (w - 64.0).max(0.0));
        over = over.child(
            el().absolute(x, 2.0)
                .h(22.0)
                .px(8.0)
                .center()
                .radius(8.0)
                .fill(p.popover)
                .border(1.0, p.line)
                .child(text(seconds(time)).font(ty::NUMBER).color(p.text)),
        );
    }
    let cursor = match (sk.dragging, sk.hover) {
        (Some(Grab::Move(..)), _) | (Some(Grab::Head), _) => Cursor::Grabbing,
        (Some(Grab::Edge(..)), _) | (None, Some(Zone::Edge(..))) => Cursor::ResizeEw,
        (None, Some(Zone::Clip(_))) => Cursor::Grab,
        _ => Cursor::Pointer,
    };
    // It takes the focus when the editor opens, so Space listens and does not type in the name.
    el().key("stack-lanes")
        .role("group")
        .label(t("Lanes").to_string())
        .focusable(true)
        .autofocus()
        .instant_changes()
        .w_full()
        .h(h)
        .radius(12.0)
        .fill(p.well)
        .clip_rounded(12.0)
        .cursor(cursor)
        .child(canvas(sk.shape(p, w)).w_full().h(h).a11y_hidden())
        .child(over)
        .on_pointer_move_local(|s: &mut Ui, e: rune::PointerEvent, _tx: &mut Tx| {
            if let Some(sk) = stack(s) {
                sk.pointer = (e.x, e.y);
                sk.hover = Some(sk.zone(e.x, e.y));
            }
        })
        .on_hover_change(|s: &mut Ui, on: bool, _tx: &mut Tx| {
            if !on && let Some(sk) = stack(s) {
                sk.hover = None;
            }
        })
        .on_drag(|s: &mut Ui, d: &mut Drag, tx: &mut Tx| {
            let st = s.st.clone();
            let free = tx.mods().alt;
            let Some(sk) = stack(s) else { return };
            let (x, y) = (d.x, d.y);
            tx.instant();
            match d.phase {
                Phase::Down => {
                    sk.resume = sk.playing.is_some();
                    sk.stop(&st);
                    sk.hold = Some(sk.world());
                    let grab = match sk.zone(x, y) {
                        Zone::Clip(i) => Grab::Move(i, sk.t(x) - sk.clips[i].at),
                        Zone::Edge(i, side) => {
                            let edge = if side == Side::Start { sk.clips[i].at } else { sk.clips[i].end() };
                            Grab::Edge(i, side, sk.x(edge) - x)
                        }
                        Zone::Empty => {
                            sk.picked = None;
                            Grab::Head
                        }
                        Zone::Ruler => Grab::Head,
                    };
                    if let Grab::Move(i, _) | Grab::Edge(i, ..) = grab {
                        sk.picked = Some(i);
                        sk.remember(None);
                    }
                    sk.pointer = (x, y);
                    sk.dragging = Some(grab);
                    if grab == Grab::Head {
                        sk.set_head(sk.aim(x, free));
                    }
                }
                Phase::Move => {
                    sk.pointer = (x, y);
                    match sk.dragging {
                        Some(Grab::Head) => sk.set_head(sk.aim(x, free)),
                        Some(Grab::Move(i, offset)) => sk.move_clip(i, sk.t(x) - offset, sk.lane_at(y), free),
                        Some(Grab::Edge(i, side, offset)) => sk.cut(i, side, sk.t(x + offset), free),
                        None => {}
                    }
                }
                Phase::Up => {
                    let moved = matches!(sk.dragging, Some(Grab::Move(..) | Grab::Edge(..)));
                    if moved && d.cancelled() {
                        if let Some(before) = sk.undo.pop() {
                            sk.clips = before;
                        }
                    } else if moved && sk.undo.last() == Some(&sk.clips) {
                        sk.undo.pop();
                    }
                    sk.dragging = None;
                    sk.snap = None;
                    sk.hold = None;
                    sk.hover = Some(sk.zone(x, y));
                    if std::mem::take(&mut sk.resume) {
                        sk.toggle_play(&st);
                    }
                }
            }
        })
        // Ctrl with the wheel zooms, the wheel alone scrolls along a zoomed stack.
        .on_wheel(|s: &mut Ui, e: rune::WheelEvent, _tx: &mut Tx| {
            let Some(sk) = stack(s) else { return false };
            let (_, span) = sk.view();
            if e.mods.ctrl {
                let at = sk.t(e.x);
                let steps = if e.precise { e.dy / 40.0 } else { e.dy / 20.0 };
                sk.zoom(1.25f32.powf(steps), at);
            } else {
                if sk.zoom.is_none() {
                    return false;
                }
                let d = -(if e.dx != 0.0 { e.dx } else { e.dy });
                sk.pan(if e.precise { d * sk.per_point() } else { d * span * 0.005 });
            }
            true
        })
}

/// The picked sound: when it starts, how long it is, its volume, and what to do with it.
fn inspector(s: &Ui, p: &Pal, sk: &Stack) -> El {
    let bar = row().key("stack-picked").w_full().h(46.0).gap(14.0).center_y();
    let Some((i, c)) = sk.picked.and_then(|i| Some((i, sk.clips.get(i)?))) else {
        return bar.child(
            text(t("Click a sound to change it. Drag its ends to cut it.").to_string())
                .font(ty::SMALL)
                .color(p.dim)
                .truncate(),
        );
    };
    let Some(x) = s.st.sound(&c.sound) else { return bar };
    let field = |k: &str, title: &str, value: f32, set: fn(&mut Stack, &St, f32)| {
        col().gap(2.0).child(text(title.to_string()).font(ty::CAPTION).color(p.dim)).child(settings::value_field(
            s,
            p,
            k,
            seconds(value),
            format!("{value:.2}"),
            |text| text.replace(',', ".").trim_end_matches('s').trim().parse::<f32>().ok().filter(|v| v.is_finite()),
            move |s: &mut Ui, v: f32| {
                let st = s.st.clone();
                if let Some(sk) = stack(s) {
                    set(sk, &st, v);
                }
            },
        ))
    };
    let tool = |k: &str, icon: &str, tip: String, run: fn(&mut Stack, &St)| {
        widgets::icon_button(p, k.to_string(), icon, &tip).on_press(move |s: &mut Ui| {
            let st = s.st.clone();
            if let Some(sk) = stack(s) {
                run(sk, &st);
            }
        })
    };
    let splits = sk.head > c.at + SHORTEST && sk.head < c.end() - SHORTEST;
    let mut split = tool("stack-split", "scissors", format!("{} (S)", t("Split at the playhead")), Stack::split);
    if !splits {
        split = split.opacity(0.4);
    }
    bar.child(
        row()
            .w(180.0)
            .gap(8.0)
            .center_y()
            .child(s.pics.view(&x.icon, 28.0))
            .child(text(t_dyn(&x.name)).font(ty::LABEL).color(p.text).truncate().min_w(0.0)),
    )
    .child(field("stack-at", t("Starts at"), c.at, Stack::place))
    .child(field("stack-length", t("Length"), c.len(), Stack::set_length))
    .child(el().grow(1.0).min_w(140.0).max_w(300.0).child(super::soundboard::volume_slider(
        s,
        p,
        "stack-volume",
        c.volume,
        LOUDEST,
        move |s: &mut Ui, v: f32| {
            if let Some(sk) = stack(s) {
                sk.set_volume(i, v);
            }
        },
    )))
    .child(el().grow(1.0))
    .child(split)
    .child(tool("stack-double", "copy", format!("{} ({}+D)", t("Duplicate"), t("Ctrl")), Stack::double))
    .child(tool("stack-remove", "trash-2", format!("{} ({})", t("Remove"), t("Del")), Stack::remove))
}
