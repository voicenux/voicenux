//! Cuts the start and end of a sound, like a video clip: the waveform with two handles, a time
//! ruler under it, and a playhead that says where listening starts. Listening plays in the
//! headphones only.
//!
//! Mouse: drag a handle to cut, drag the playhead, click into the cut or the ruler to move it,
//! click outside the cut to move the nearest handle there. The playhead sticks to the ends of the
//! cut for a moment, then tears away. Ctrl with the wheel zooms, the wheel alone scrolls along a
//! zoomed sound. Keys: Space listens or pauses, ← and → move the playhead (Shift for bigger
//! steps, Ctrl for smaller ones), Home and End or ↑ and ↓ jump to the ends of the cut, I and O set
//! the start and end at the playhead, + and − zoom, 0 shows all, Ctrl+Z undoes, Ctrl+S saves,
//! Escape cancels.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::shape::{LineCap, Shape};
use rune::{Color, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, Tx, canvas, col, el, row, text};

use super::dialogs::Dialog;
use super::theme::{Pal, ty};
use super::widgets::{self, Kind};
use super::{Ui, icons, settings, with_key};
use crate::i18n::{fill, t, t_dyn};
use crate::soundboard::{self, RATE, SoundData};

/// Width of a handle.
const HANDLE: f32 = 14.0;
/// Height of the time ruler under the waveform.
const RULER: f32 = 30.0;
/// Height of the waveform.
const WAVE: f32 = 150.0;
/// The shortest sound a cut leaves, in seconds.
const SHORTEST: f32 = 0.05;
/// How finely the waveform is kept, at least and at most. Long sounds get more, for zooming.
const PEAKS: (usize, usize) = (1600, 120_000);
/// The shortest stretch the editor zooms in to, in seconds.
const CLOSEST: f32 = 0.05;
/// How far the pointer may be from the playhead to grab it.
const HEAD_REACH: f32 = 7.0;
/// How close to an end of the cut a dragged playhead sticks to it, in points.
const STICK: f32 = 12.0;
/// Labels on the ruler are at least this far apart, in points.
const LABEL_GAP: f32 = 70.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Start,
    End,
}

/// What is under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Zone {
    /// The time ruler: a click moves the playhead there.
    Ruler,
    Handle(Side),
    Head,
    /// Inside the cut: a click moves the playhead there.
    Inside,
    /// Outside the cut: a click moves the nearest handle there.
    Outside,
}

/// What a drag moves.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    /// A handle, and how far the pointer is from its edge.
    Handle(Side, f32),
    Head,
}

pub struct Trim {
    id: String,
    name: String,
    data: Arc<SoundData>,
    peaks: Rc<Vec<f32>>,
    /// All of the sound, in seconds.
    length: f32,
    /// The sound without its silent edges: what plays without a cut.
    whole: (f32, f32),
    start: f32,
    end: f32,
    /// The cut as it is saved, to know if there is something to lose.
    saved: (f32, f32),
    /// Earlier cuts for Ctrl+Z, and undone ones for Ctrl+Shift+Z.
    undo: Vec<(f32, f32)>,
    redo: Vec<(f32, f32)>,
    /// The part of the sound on screen: where it starts and how long it is.
    view: (f32, f32),
    /// When listening started, while it plays.
    playing: Option<Instant>,
    /// The playhead, in seconds of the whole sound.
    head: f32,
    /// Where listening started. The playhead goes back there when the sound is over.
    from: f32,
    /// Where listening stops: the end of the cut, or of the sound behind the cut.
    until: f32,
    /// Listening went on when a drag began, so it goes on after.
    resume: bool,
    hover: Option<Zone>,
    /// Where the pointer is, in points of the waveform.
    pointer: (f32, f32),
    dragging: Option<Grab>,
    /// The width of the waveform as drawn last.
    width: Cell<f32>,
}

/// Opens the editor of a sound.
pub fn open(s: &mut Ui, id: &str) {
    let Some(sound) = s.st.library.borrow().find(id).cloned() else { return };
    let Some(data) = s.st.sound_uncut(id) else {
        s.toast(fill(t("Could not play {}"), &[&t_dyn(&sound.name)]));
        return;
    };
    let length = data.frames.len() as f32 / RATE as f32;
    if length < SHORTEST * 2.0 {
        return;
    }
    let whole = soundboard::audible(&data);
    let (start, end) = if sound.is_trimmed() { (sound.start, sound.end.unwrap_or(length)) } else { whole };
    let start = if start.is_finite() { start } else { 0.0 }.clamp(0.0, (length - SHORTEST).max(0.0));
    let mut end = if end.is_finite() { end } else { length }.clamp(SHORTEST.min(length), length);
    if end < start + SHORTEST {
        end = (start + SHORTEST).min(length);
    }
    let peaks = Rc::new(soundboard::peaks(&data, (data.frames.len() / 32).clamp(PEAKS.0, PEAKS.1)));
    let tr = Trim {
        id: id.to_string(),
        name: t_dyn(&sound.name),
        data,
        peaks,
        length,
        whole,
        start,
        end,
        saved: (start, end),
        undo: Vec::new(),
        redo: Vec::new(),
        view: (0.0, length),
        playing: None,
        head: start,
        from: start,
        until: end,
        resume: false,
        hover: None,
        pointer: (0.0, 0.0),
        dragging: None,
        width: Cell::new(640.0),
    };
    s.open_dialog(Dialog::Trim(Box::new(tr)));
}

/// The editor went away: listening stops.
pub fn closed(s: &mut Ui, mut tr: Trim) {
    tr.stop(&s.st);
}

fn trim(s: &mut Ui) -> Option<&mut Trim> {
    s.dialogs.iter_mut().rev().find_map(|d| match d {
        Dialog::Trim(tr) => Some(&mut **tr),
        _ => None,
    })
}

fn seconds(v: f32) -> String {
    format!("{v:.2} s")
}

/// A good step between labels on the ruler, and how many small ticks it has, for `per_second`
/// points in a second.
pub(super) fn ruler_steps(per_second: f32) -> (f32, u32) {
    const STEPS: [(f32, u32); 16] = [
        (0.05, 5),
        (0.1, 5),
        (0.2, 4),
        (0.25, 5),
        (0.5, 5),
        (1.0, 5),
        (2.0, 4),
        (5.0, 5),
        (10.0, 5),
        (15.0, 3),
        (30.0, 6),
        (60.0, 6),
        (120.0, 4),
        (300.0, 5),
        (600.0, 6),
        (1800.0, 6),
    ];
    STEPS.into_iter().find(|(step, _)| step * per_second >= LABEL_GAP).unwrap_or(STEPS[STEPS.len() - 1])
}

/// A ruler label: "1.5 s", or "1:30" in sounds of a minute or more.
pub(super) fn ruler_label(v: f32, step: f32, long: bool) -> String {
    // As many decimals as the step needs: 0.25 needs two, 0.5 one.
    let decimals = (0..3).find(|d| ((step * 10f32.powi(*d)).fract()).abs() < 1e-3).unwrap_or(2) as usize;
    if long {
        let whole = v.floor() as u32;
        let rest = if decimals > 0 {
            format!("{:.*}", decimals, v.fract()).trim_start_matches('0').to_string()
        } else {
            String::new()
        };
        format!("{}:{:02}{rest}", whole / 60, whole % 60)
    } else {
        format!("{v:.decimals$} s")
    }
}

impl Trim {
    fn time(&self, side: Side) -> f32 {
        match side {
            Side::Start => self.start,
            Side::End => self.end,
        }
    }

    fn changed(&self) -> bool {
        (self.start, self.end) != self.saved
    }

    /// Moves one side, but never past the other one.
    fn set(&mut self, st: &crate::state::St, side: Side, v: f32) {
        if !v.is_finite() {
            return;
        }
        match side {
            Side::Start => self.start = v.clamp(0.0, (self.end - SHORTEST).max(0.0)),
            Side::End => self.end = v.clamp((self.start + SHORTEST).min(self.length), self.length),
        }
        self.stop(st);
    }

    /// Moves both sides at once without clamping the new start against the old end.
    fn set_range(&mut self, st: &crate::state::St, start: f32, end: f32) {
        let start = if start.is_finite() { start } else { 0.0 }.clamp(0.0, (self.length - SHORTEST).max(0.0));
        let mut end = if end.is_finite() { end } else { self.length }.clamp(SHORTEST.min(self.length), self.length);
        if end < start + SHORTEST {
            end = (start + SHORTEST).min(self.length);
        }
        self.start = start;
        self.end = end;
        self.stop(st);
    }

    /// Keeps the cut as it is now for Ctrl+Z. Called before every change.
    fn remember(&mut self) {
        let now = (self.start, self.end);
        if self.undo.last() != Some(&now) {
            self.undo.push(now);
        }
        self.redo.clear();
    }

    /// Goes back one cut, or forward again.
    fn step_history(&mut self, st: &crate::state::St, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some((start, end)) = from.pop() else { return };
        to.push((self.start, self.end));
        self.start = start;
        self.end = end;
        self.stop(st);
    }

    fn set_head(&mut self, v: f32) {
        self.head = v.clamp(0.0, self.length);
    }

    /// A time near an end of the cut snaps to it, so the playhead sticks there for a moment
    /// before it tears away.
    fn stick(&self, t: f32) -> f32 {
        let x = self.x(t);
        [self.start, self.end]
            .into_iter()
            .find(|edge| (x - self.x(*edge)).abs() <= STICK)
            .unwrap_or(t)
            .clamp(0.0, self.length)
    }

    /// Moves the playhead and goes on listening from there if it was playing.
    fn seek(&mut self, st: &crate::state::St, v: f32) {
        let was = self.playing.is_some();
        self.stop(st);
        self.set_head(v);
        if was {
            self.toggle_play(st);
        }
        self.keep_in_view();
    }

    /// Where a time is on the waveform, and back.
    fn x(&self, t: f32) -> f32 {
        let (from, span) = self.view;
        let w = self.width.get();
        HANDLE + (t - from) / span * (w - 2.0 * HANDLE)
    }

    fn t(&self, x: f32) -> f32 {
        let (from, span) = self.view;
        let w = self.width.get();
        from + ((x - HANDLE) / (w - 2.0 * HANDLE)).clamp(0.0, 1.0) * span
    }

    /// Zooms in by `factor` (out below 1) and keeps `around` where it is on screen. A factor of
    /// 0 shows all of the sound again.
    fn zoom(&mut self, factor: f32, around: f32) {
        let (from, span) = self.view;
        let w = (self.width.get() - 2.0 * HANDLE).max(1.0);
        // So close that a column of the waveform still has a peak of its own.
        let closest = CLOSEST.max(self.length * (w / 4.0) / self.peaks.len() as f32).min(self.length);
        let new_span = if factor <= 0.0 { self.length } else { (span / factor).clamp(closest, self.length) };
        let at = ((around - from) / span).clamp(0.0, 1.0);
        let new_from = (around - at * new_span).clamp(0.0, self.length - new_span);
        self.view = (new_from, new_span);
    }

    fn pan(&mut self, dt: f32) {
        let (from, span) = self.view;
        self.view.0 = (from + dt).clamp(0.0, self.length - span);
    }

    fn keep_in_view(&mut self) {
        let (from, span) = self.view;
        if self.head > from + span || self.head < from {
            self.pan(self.head - from - span * 0.05);
        }
    }

    fn aim(&self) -> f32 {
        self.stick(self.t(self.pointer.0))
    }

    fn zone(&self, x: f32, y: f32) -> Zone {
        let (sx, ex, hx) = (self.x(self.start), self.x(self.end), self.x(self.head));
        if y >= WAVE {
            return if (x - hx).abs() <= HEAD_REACH + 2.0 { Zone::Head } else { Zone::Ruler };
        }
        if x >= sx - HANDLE - 3.0 && x <= sx {
            Zone::Handle(Side::Start)
        } else if x >= ex && x <= ex + HANDLE + 3.0 {
            Zone::Handle(Side::End)
        } else if (x - hx).abs() <= HEAD_REACH {
            Zone::Head
        } else if x > sx && x <= sx + 4.0 {
            Zone::Handle(Side::Start)
        } else if x >= ex - 4.0 && x < ex {
            Zone::Handle(Side::End)
        } else if x > sx && x < ex {
            Zone::Inside
        } else {
            Zone::Outside
        }
    }

    fn toggle_play(&mut self, st: &crate::state::St) {
        if self.playing.is_some() {
            self.stop(st);
            return;
        }
        let (start, end, head) = (self.start, self.end, self.head);
        let (from, until) = if (head - end).abs() <= 0.02 || head >= self.length - 0.02 {
            (start, end)
        } else if head > end {
            (head, self.length)
        } else {
            (head, end)
        };
        self.from = from;
        self.until = until;
        self.head = from;
        let cut = soundboard::trim(&self.data, from, Some(until));
        st.preview(Arc::new(cut), 1.0);
        self.playing = Some(Instant::now());
    }

    fn stop(&mut self, st: &crate::state::St) {
        if self.playing.take().is_some() {
            st.stop_preview();
        }
    }

    /// The playhead moves while listening.
    fn follow(&mut self, st: &crate::state::St) {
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

    fn save(&mut self, st: &crate::state::St) {
        self.stop(st);
        let Some(mut sound) = st.library.borrow().find(&self.id).cloned() else { return };
        let (start, end) = (self.start, self.end);
        let near = |a: f32, b: f32| (a - b).abs() < 0.005;
        let whole = near(start, self.whole.0) && near(end, self.whole.1);
        sound.start = if start < 0.005 || whole { 0.0 } else { start };
        sound.end = if end > self.length - 0.005 || whole { None } else { Some(end) };
        st.update_sound(sound);
    }

    /// The waveform, the cut, the handles and the playhead, in the points of a box `w` wide.
    fn shape(&self, p: &Pal, w: f32) -> Shape {
        let ink = p.text;
        let (sx, ex) = (self.x(self.start), self.x(self.end));
        let (left, right) = (HANDLE, w - HANDLE);
        let bottom = WAVE;
        let mid = bottom / 2.0;
        let mut sh = Shape::new().rounded_rect([left, 0.0, right - left, bottom], 10.0, ink.alpha(0.05));
        let columns = ((right - left) / 4.0).max(1.0) as usize;
        let (from, span) = self.view;
        let n = self.peaks.len();
        let index = |t: f32| ((t / self.length * n as f32) as usize).min(n - 1);
        for c in 0..columns {
            let a = index(from + span * c as f32 / columns as f32);
            let b = index(from + span * (c + 1) as f32 / columns as f32).max(a + 1).min(n);
            let peak = self.peaks[a..b].iter().fold(0.0f32, |m, p| m.max(*p));
            let x = left + 2.0 + c as f32 * 4.0;
            let half = (peak.powf(0.7) * (bottom / 2.0 - 14.0)).max(1.0);
            // Inside the cut in the colors of the gradient, outside gray.
            let color = if x >= sx && x <= ex {
                let f = ((x - sx) / (ex - sx).max(1.0)).clamp(0.0, 1.0);
                if f < 0.5 { p.grad[0].mix(p.grad[1], f * 2.0) } else { p.grad[1].mix(p.grad[2], f * 2.0 - 1.0) }
            } else {
                ink.alpha(0.22)
            };
            sh = sh.line([x, mid - half], [x, mid + half], 2.5, LineCap::Round, color);
        }
        // The frame of the cut and its handles.
        sh = sh
            .rect([sx - 1.5, 0.0, ex - sx + 3.0, 3.0], p.accent)
            .rect([sx - 1.5, bottom - 3.0, ex - sx + 3.0, 3.0], p.accent);
        let lit = |side: Side| match (self.dragging, self.hover) {
            (Some(Grab::Handle(sd, _)), _) => sd == side,
            (None, Some(Zone::Handle(sd))) => sd == side,
            _ => false,
        };
        for (side, x) in [(Side::Start, sx - HANDLE), (Side::End, ex)] {
            let c = if lit(side) { p.accent_text } else { p.accent };
            sh = sh.rounded_rect([x, 0.0, HANDLE, bottom], 6.0, c);
            for dx in [-2.0, 2.0] {
                sh =
                    sh.rounded_rect([x + HANDLE / 2.0 + dx - 1.0, mid - 10.0, 2.0, 20.0], 1.0, Color::WHITE.alpha(0.9));
            }
        }
        // The ruler: the cut on it, a line, ticks.
        let base = bottom + 4.0;
        sh = sh
            .rect([sx, base + 1.0, (ex - sx).max(0.0), RULER - 5.0], p.accent.alpha(0.14))
            .rect([left, base, right - left, 1.0], ink.alpha(0.18));
        let (step, parts) = ruler_steps((right - left) / span);
        let small = step / parts as f32;
        let (first, last) = ((from / small).ceil() as u32, ((from + span) / small).floor() as u32);
        for i in first..=last.min(first + 2000) {
            let x = self.x(i as f32 * small).round();
            let (len, alpha) = if i % parts == 0 { (8.0, 0.5) } else { (4.0, 0.25) };
            sh = sh.rect([x - 0.5, base + 1.0, 1.0, len], ink.alpha(alpha));
        }
        // Where a click would put the playhead.
        if self.dragging.is_none() && matches!(self.hover, Some(Zone::Inside | Zone::Ruler)) {
            let x = self.x(self.aim());
            sh = sh.rect([x - 0.5, 4.0, 1.0, WAVE + RULER - 10.0], Color::WHITE.alpha(0.35));
        }
        // The playhead, with its knob at the foot.
        let x = self.x(self.head);
        let big = self.dragging == Some(Grab::Head) || (self.dragging.is_none() && self.hover == Some(Zone::Head));
        let stuck = self.dragging == Some(Grab::Head) && (self.head == self.start || self.head == self.end);
        let knob = if stuck { p.accent_text } else { Color::WHITE };
        let h = WAVE + RULER;
        sh = sh.rect([x - 1.0, 4.0, 2.0, h - 12.0], Color::WHITE);
        let (half, tall) = if big { (8.0, 17.0) } else { (6.5, 14.0) };
        let foot = h - 3.0;
        sh.fill(
            vec![
                [x - half, foot],
                [x + half, foot],
                [x + half, foot - tall + half],
                [x, foot - tall],
                [x - half, foot - tall + half],
            ],
            knob,
        )
    }
}

/// Keys of the editor. Only typing a time keeps its keys, and Ctrl+S always saves.
pub fn on_key(s: &mut Ui, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let st = s.st.clone();
    let typing = s.typing_key.is_some();
    let Some(tr) = trim(s) else { return false };
    let m = ev.mods;
    if let Key::Command('s') = ev.key {
        tr.save(&st);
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
        Key::Text(c) if c == " " => tr.toggle_play(&st),
        Key::Left => tr.seek(&st, tr.head - step),
        Key::Right => tr.seek(&st, tr.head + step),
        Key::Home | Key::Up => tr.seek(&st, tr.start),
        Key::End | Key::Down => tr.seek(&st, tr.end),
        Key::Text(c) if c.eq_ignore_ascii_case("i") => {
            tr.remember();
            tr.set(&st, Side::Start, tr.head);
        }
        Key::Text(c) if c.eq_ignore_ascii_case("o") => {
            tr.remember();
            tr.set(&st, Side::End, tr.head);
        }
        Key::Text(c) if c == "+" || c == "=" => tr.zoom(1.6, tr.head),
        Key::Text(c) if c == "-" || c == "−" => tr.zoom(1.0 / 1.6, tr.head),
        Key::Text(c) if c == "0" => tr.zoom(0.0, 0.0),
        Key::Command('z') if m.shift => tr.step_history(&st, false),
        Key::Command('z') => tr.step_history(&st, true),
        Key::Command('y') => tr.step_history(&st, false),
        Key::Escape => {
            s.close_dialog();
        }
        _ => return false,
    }
    true
}

/// While listening, the playhead moves. Gives true when it did.
pub fn poll(s: &mut Ui) -> bool {
    let st = s.st.clone();
    match trim(s) {
        Some(tr) if tr.playing.is_some() => {
            tr.follow(&st);
            true
        }
        _ => false,
    }
}

/// Listening goes on: the window checks back often.
pub fn busy(s: &Ui) -> bool {
    s.dialogs.iter().any(|d| matches!(d, Dialog::Trim(tr) if tr.playing.is_some()))
}

pub fn view(s: &Ui, cx: &mut Cx<Ui>, p: &Pal, tr: &Trim, key: &str, size: (f32, f32)) -> El {
    let w = cx.layout_size("trim-wave").map(|[w, _]| w).unwrap_or(640.0).max(100.0);
    tr.width.set(w);
    let (from, span) = tr.view;
    let wave_shape = tr.shape(p, w);
    // The labels of the ruler, as text over the drawing.
    let mut labels = el().absolute(0.0, 0.0).size(w, WAVE + RULER).inert().a11y_hidden();
    let (step, parts) = ruler_steps((w - 2.0 * HANDLE) / span);
    let small = step / parts as f32;
    let long = tr.length >= 60.0;
    let (first, last) = ((from / small).ceil() as u32, ((from + span) / small).floor() as u32);
    for i in first..=last.min(first + 2000) {
        if i % parts != 0 {
            continue;
        }
        let v = i as f32 * small;
        let x = tr.x(v).round();
        if x + 46.0 > w - HANDLE {
            continue;
        }
        labels = labels.child(
            el().absolute(x + 4.0, WAVE + 8.0)
                .child(text(ruler_label(v, step, long)).font(ty::KEY).color(p.text.alpha(0.6))),
        );
    }
    // The time of what is dragged or pointed at, over the waveform.
    let shown = match (tr.dragging, tr.hover) {
        (Some(Grab::Head), _) | (None, Some(Zone::Head)) => Some(tr.head),
        (Some(Grab::Handle(side, _)), _) | (None, Some(Zone::Handle(side))) => Some(tr.time(side)),
        (None, Some(Zone::Inside | Zone::Ruler)) => Some(tr.aim()),
        _ => None,
    };
    let cursor = match (tr.dragging, tr.hover) {
        (Some(Grab::Head), _) => Cursor::Grabbing,
        (Some(Grab::Handle(..)), _) | (None, Some(Zone::Handle(_))) => Cursor::ResizeEw,
        (None, Some(Zone::Head)) => Cursor::Grab,
        _ => Cursor::Pointer,
    };
    let mut wave = el()
        .key("trim-wave")
        .role("slider")
        .label(t("Waveform").to_string())
        .range_value(tr.head as f64, 0.0, tr.length as f64)
        .focusable(true)
        .w_full()
        .h(WAVE + RULER)
        .cursor(cursor)
        .child(canvas(wave_shape).w_full().h(WAVE + RULER).a11y_hidden())
        .child(labels)
        .on_pointer_move_local(|s: &mut Ui, e: rune::PointerEvent, _tx: &mut Tx| {
            if let Some(tr) = trim(s) {
                tr.pointer = (e.x, e.y);
                tr.hover = Some(tr.zone(e.x, e.y));
            }
        })
        .on_hover_change(|s: &mut Ui, on: bool, _tx: &mut Tx| {
            if !on && let Some(tr) = trim(s) {
                tr.hover = None;
            }
        })
        .on_drag(|s: &mut Ui, d: &mut Drag, tx: &mut Tx| {
            let st = s.st.clone();
            let Some(tr) = trim(s) else { return };
            let (x, y) = (d.x, d.y);
            tx.instant();
            match d.phase {
                Phase::Down => {
                    tr.resume = tr.playing.is_some();
                    tr.stop(&st);
                    let grab = match tr.zone(x, y) {
                        Zone::Head | Zone::Inside | Zone::Ruler => Grab::Head,
                        Zone::Handle(side) => Grab::Handle(side, tr.x(tr.time(side)) - x),
                        Zone::Outside => Grab::Handle(if x < tr.x(tr.start) { Side::Start } else { Side::End }, 0.0),
                    };
                    if matches!(grab, Grab::Handle(..)) {
                        tr.remember();
                    }
                    tr.pointer = (x, y);
                    tr.dragging = Some(grab);
                    match grab {
                        Grab::Head => tr.set_head(tr.stick(tr.t(x))),
                        Grab::Handle(side, offset) => tr.set(&st, side, tr.t(x + offset)),
                    }
                }
                Phase::Move => {
                    tr.pointer = (x, y);
                    match tr.dragging {
                        Some(Grab::Head) => tr.set_head(tr.stick(tr.t(x))),
                        Some(Grab::Handle(side, offset)) => tr.set(&st, side, tr.t(x + offset)),
                        None => {}
                    }
                }
                Phase::Up => {
                    let now = (tr.start, tr.end);
                    if matches!(tr.dragging, Some(Grab::Handle(..))) && tr.undo.last() == Some(&now) {
                        tr.undo.pop();
                    }
                    tr.dragging = None;
                    tr.hover = Some(tr.zone(x, y));
                    if std::mem::take(&mut tr.resume) {
                        tr.toggle_play(&st);
                    }
                }
            }
        })
        // Ctrl with the wheel zooms, the wheel alone scrolls along a zoomed sound.
        .on_wheel(|s: &mut Ui, e: rune::WheelEvent, _tx: &mut Tx| {
            let Some(tr) = trim(s) else { return false };
            let (_, span) = tr.view;
            if e.mods.ctrl {
                let at = tr.t(e.x);
                // Up zooms in. Rune's deltas follow the content: up is a positive `dy`.
                let steps = if e.precise { e.dy / 40.0 } else { e.dy / 20.0 };
                tr.zoom(1.25f32.powf(steps), at);
            } else {
                let per = span / (tr.width.get() - 2.0 * HANDLE).max(1.0);
                // Down or right goes on in the sound, so the content moves the other way.
                let d = -(if e.dx != 0.0 { e.dx } else { e.dy });
                tr.pan(if e.precise { d * per } else { d * span * 0.005 });
            }
            true
        });
    if let Some(time) = shown {
        let x = (tr.x(time) - 30.0).clamp(0.0, (w - 60.0).max(0.0));
        wave = wave.child(
            el().absolute(x, 6.0)
                .h(22.0)
                .px(8.0)
                .center()
                .radius(8.0)
                .fill(p.popover)
                .border(1.0, p.line)
                .inert()
                .child(text(seconds(time)).font(ty::NUMBER).color(p.text)),
        );
    }
    // A thin bar that shows the part of a zoomed sound on screen.
    let zoomed = span < tr.length * 0.999;
    let bar = el().w_full().h(4.0).px(HANDLE).child(if zoomed {
        row()
            .w_full()
            .h_full()
            .radius(2.0)
            .fill(p.well)
            .child(el().w_frac(from / tr.length).h_full())
            .child(el().w_frac(span / tr.length).h_full().radius(2.0).fill(p.accent.alpha(0.6)))
    } else {
        el()
    });

    let time_field = |side: Side, title: &str| {
        let value = tr.time(side);
        let k = if side == Side::Start { "trim-start" } else { "trim-end" };
        col().gap(2.0).items_center().child(text(title.to_string()).font(ty::CAPTION).color(p.dim)).child(
            settings::value_field(
                s,
                p,
                k,
                seconds(value),
                format!("{value:.2}"),
                |text| {
                    text.replace(',', ".").trim_end_matches('s').trim().parse::<f32>().ok().filter(|v| v.is_finite())
                },
                move |s: &mut Ui, v: f32| {
                    let st = s.st.clone();
                    if let Some(tr) = trim(s)
                        && (v - tr.time(side)).abs() > 1e-4
                    {
                        tr.remember();
                        tr.set(&st, side, v);
                    }
                },
            ),
        )
    };
    let times = row()
        .w_full()
        .center_y()
        .child(el().grow(1.0).child(time_field(Side::Start, t("Start"))))
        .child(
            col()
                .gap(2.0)
                .items_center()
                .child(text(t("Length").to_string()).font(ty::CAPTION).color(p.dim))
                .child(text(seconds(tr.end - tr.start)).font(ty::NUMBER).color(p.text).h(28.0)),
        )
        .child(row().grow(1.0).justify_end().child(time_field(Side::End, t("End"))));

    let playing = tr.playing.is_some();
    let play = widgets::button(
        p,
        "trim-play",
        Some(if playing { "pause" } else { "play" }),
        if playing { t("Pause") } else { t("Listen") },
        Kind::Primary,
    )
    .help(t("Listen or pause (Space)").to_string())
    .on_press(|s: &mut Ui| {
        let st = s.st.clone();
        if let Some(tr) = trim(s) {
            tr.toggle_play(&st);
        }
    });
    let zoom = |k: &str, icon: &str, tip: &str, keyname: &str, factor: f32| {
        widgets::icon_button(p, k.to_string(), icon, &format!("{tip} ({keyname})")).on_press(move |s: &mut Ui| {
            if let Some(tr) = trim(s) {
                tr.zoom(factor, tr.head);
            }
        })
    };
    let transport = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(play)
        .child(text(seconds(tr.head)).font(ty::NUMBER).color(p.text))
        .child(text(format!("/ {}", seconds(tr.length))).font(ty::NUMBER).color(p.faint))
        .child(el().grow(1.0))
        .child(zoom("trim-out", "zoom-out", t("Zoom out"), "−", 1.0 / 1.6))
        .child(zoom("trim-in", "zoom-in", t("Zoom in"), "+", 1.6))
        .child(widgets::button(p, "trim-all", None, t("Use all of it"), Kind::Normal).on_press(|s: &mut Ui| {
            let st = s.st.clone();
            if let Some(tr) = trim(s) {
                tr.remember();
                let (a, b) = tr.whole;
                tr.set_range(&st, a, b);
            }
        }));
    let mut hints = row().gap(18.0).center();
    for (keys, what) in [
        (vec![t("Spacebar")], t("Listen")),
        (vec!["←", "→"], t("Move the playhead")),
        (vec!["I", "O"], t("Set start and end")),
        (vec![t("Ctrl"), "Z"], t("Undo")),
    ] {
        let mut item = row().gap(4.0).center_y();
        for k in keys {
            item = item.child(widgets::keycap(p, k));
        }
        hints = hints.child(item.child(text(what.to_string()).font(ty::SMALL).color(p.dim).ml(2.0)));
    }
    let changed = tr.changed();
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
            widgets::button(p, "trim-cancel", None, t("Cancel"), Kind::Normal)
                .help(t("Close without saving (Esc)").to_string())
                .on_press(|s: &mut Ui| s.close_dialog()),
        )
        .child(
            widgets::button(p, "trim-save", None, t("Save"), Kind::Primary)
                .default_button()
                .help(with_key(t("Save the cut"), "S"))
                .on_press(|s: &mut Ui| {
                    let st = s.st.clone();
                    if let Some(tr) = trim(s) {
                        tr.save(&st);
                    }
                    s.dialogs.pop();
                }),
        );
    let body = col()
        .w_full()
        .px(20.0)
        .pt(8.0)
        .pb(14.0)
        .gap(16.0)
        .child(col().w_full().gap(2.0).child(wave).child(bar))
        .child(times)
        .child(transport)
        .child(hints);
    let title = row()
        .w_full()
        .px(22.0)
        .pt(18.0)
        .pb(6.0)
        .gap(10.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(text(t("Trim sound").to_string()).font(ty::TITLE).color(p.text))
                .child(text(tr.name.clone()).font(ty::SMALL).color(p.dim)),
        )
        .child(icons::line("scissors", 20.0, p.accent_text));
    // A cut that is not saved yet stays open on a click next to the dialog.
    widgets::dialog_frame(
        p,
        key,
        700.0,
        size.1 * 0.95,
        !changed,
        col().w_full().on_key_preview(on_key_preview).child(title).child(body).child(footer),
        |s: &mut Ui| s.close_dialog(),
    )
}

/// The editor's keys come before the buttons, so a focused button never takes Space or the
/// arrows.
fn on_key_preview(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    on_key(s, ev, tx)
}
