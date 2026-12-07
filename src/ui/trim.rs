//! The sound editor, like the audio of a clip in a video editor: the waveform with two handles
//! to cut, knobs to fade in and out, a yellow volume line, a time ruler under it, and a playhead
//! that says where listening starts. It also plays a sound faster or backwards. Listening plays
//! in the headphones only.
//!
//! Mouse: drag a handle to cut, drag the knobs at the top corners of the cut to fade in and out,
//! drag the volume line up or down. A double-click on the line adds a point, on a point removes
//! it; a part between two points moves as one. Drag the playhead, click into the cut or the ruler
//! to move it, click outside the cut to move the nearest handle there. The playhead sticks to
//! the ends of the cut for a moment, then tears away. Ctrl with the wheel zooms, the wheel alone scrolls along a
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
/// The knobs that set the fades: how far down from the top they sit, and how big they are.
const KNOB_Y: f32 = 10.0;
const KNOB: f32 = 7.5;
/// How far the pointer may be from a point of the volume line, or from the line, to grab it.
const POINT_REACH: f32 = 8.0;
const LINE_REACH: f32 = 6.0;
/// How close to 100 % the volume line holds there, in points.
const SNAP: f32 = 5.0;
/// How far the pointer moves before a press on the line drags it.
const MOVED: f32 = 3.0;
/// Where the volume line can go: its loudest at the top, silence at the bottom.
const LINE_TOP: f32 = 6.0;
const LINE_LOW: f32 = WAVE - 6.0;

/// Everything the editor changes, for Ctrl+Z. Times are of the sound as it plays: reversed when
/// it plays backwards.
#[derive(Clone, PartialEq)]
struct Edit {
    start: f32,
    end: f32,
    fade_in: f32,
    fade_out: f32,
    line: Vec<[f32; 2]>,
    speed: f32,
    reverse: bool,
}

/// Where a volume is on the waveform, and back.
fn level_y(v: f32) -> f32 {
    LINE_TOP + (1.0 - v.clamp(0.0, soundboard::LOUDEST) / soundboard::LOUDEST) * (LINE_LOW - LINE_TOP)
}

fn y_level(y: f32) -> f32 {
    (1.0 - (y - LINE_TOP) / (LINE_LOW - LINE_TOP)).clamp(0.0, 1.0) * soundboard::LOUDEST
}

/// A volume near 100 % holds there.
fn snap_level(v: f32) -> f32 {
    if (level_y(v) - level_y(1.0)).abs() <= SNAP { 1.0 } else { v.clamp(0.0, soundboard::LOUDEST) }
}

fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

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
    /// The knob of the fade in (start) or out (end).
    Fade(Side),
    /// A point of the volume line, and the line between points.
    Point(usize),
    Line,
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
    /// A fade knob, and how far the pointer is from it.
    Fade(Side, f32),
    /// A point of the volume line, and how far the pointer is from it.
    Point(usize, f32, f32),
    /// The part of the line between two points, where the pointer took it and their volumes
    /// then.
    Segment(usize, usize, f32, [f32; 2]),
    /// A press on the line that did not move yet: where it was.
    Line(f32, f32),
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
    /// How long the cut fades in and out, in seconds.
    fade_in: f32,
    fade_out: f32,
    /// The volume line: points of time and volume, in order of time.
    line: Vec<[f32; 2]>,
    /// How fast it plays.
    speed: f32,
    /// It plays backwards: `data`, `peaks`, `whole` and all times are of the reversed sound.
    reverse: bool,
    /// The speed slider is held: Ctrl+Z has the speed from before.
    sliding: bool,
    /// The edit as it is saved, to know if there is something to lose.
    saved: Edit,
    /// Earlier edits for Ctrl+Z, and undone ones for Ctrl+Shift+Z.
    undo: Vec<Edit>,
    redo: Vec<Edit>,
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
    let data = if sound.reverse { Arc::new(soundboard::reversed(&data)) } else { data };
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
    let mut tr = Trim {
        id: id.to_string(),
        name: t_dyn(&sound.name),
        data,
        peaks,
        length,
        whole,
        start,
        end,
        fade_in: sound.fade_in,
        fade_out: sound.fade_out,
        line: sound.volume_line.iter().copied().filter(|p| p[0].is_finite() && p[1].is_finite()).collect(),
        speed: sound.play_speed(),
        reverse: sound.reverse,
        sliding: false,
        saved: Edit { start: 0.0, end: 0.0, fade_in: 0.0, fade_out: 0.0, line: Vec::new(), speed: 1.0, reverse: false },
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
    tr.fit_fades();
    tr.line.sort_by(|a, b| a[0].total_cmp(&b[0]));
    tr.saved = tr.edit();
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

    fn fade(&self, side: Side) -> f32 {
        match side {
            Side::Start => self.fade_in,
            Side::End => self.fade_out,
        }
    }

    fn edit(&self) -> Edit {
        Edit {
            start: self.start,
            end: self.end,
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            line: self.line.clone(),
            speed: self.speed,
            reverse: self.reverse,
        }
    }

    /// Goes back to an edit. Its times are of the sound as it played then, so the sound turns
    /// around first when it played the other way.
    fn restore(&mut self, e: Edit) {
        if e.reverse != self.reverse {
            self.flip();
        }
        (self.start, self.end, self.fade_in, self.fade_out) = (e.start, e.end, e.fade_in, e.fade_out);
        (self.line, self.speed) = (e.line, e.speed);
    }

    fn changed(&self) -> bool {
        self.edit() != self.saved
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
        self.fit_fades();
        self.stop(st);
    }

    /// Sets how long one side fades, but never into the fade of the other side.
    fn set_fade(&mut self, st: &crate::state::St, side: Side, v: f32) {
        if !v.is_finite() {
            return;
        }
        let len = self.end - self.start;
        match side {
            Side::Start => self.fade_in = v.clamp(0.0, (len - self.fade_out).max(0.0)),
            Side::End => self.fade_out = v.clamp(0.0, (len - self.fade_in).max(0.0)),
        }
        self.stop(st);
    }

    /// A fade dot dragged to `x` on the waveform.
    fn drag_fade(&mut self, st: &crate::state::St, side: Side, x: f32) {
        let t = self.t(x);
        let v = match side {
            Side::Start => t - self.start,
            Side::End => self.end - t,
        };
        self.set_fade(st, side, v);
    }

    /// Fades that no longer fit in the cut shrink to fit it.
    fn fit_fades(&mut self) {
        let ok = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let (a, b, len) = (ok(self.fade_in), ok(self.fade_out), self.end - self.start);
        let k = if a + b > len { len.max(0.0) / (a + b) } else { 1.0 };
        (self.fade_in, self.fade_out) = (a * k, b * k);
    }

    /// Where a fade ends on the waveform: where its knob is.
    fn fade_x(&self, side: Side) -> f32 {
        match side {
            Side::Start => self.x(self.start + self.fade_in),
            Side::End => self.x(self.end - self.fade_out),
        }
    }

    fn loudness(&self) -> soundboard::Loudness<'_> {
        soundboard::Loudness::new(self.start, self.end, self.fade_in, self.fade_out, &self.line)
    }

    /// The point of the volume line near (x, y), if any.
    fn point_near(&self, x: f32, y: f32) -> Option<usize> {
        self.line
            .iter()
            .enumerate()
            .map(|(i, p)| (i, (self.x(p[0]) - x).hypot(level_y(p[1]) - y)))
            .filter(|(_, d)| *d <= POINT_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The volume line passes (x, y), inside the cut.
    fn on_line(&self, x: f32, y: f32) -> bool {
        x > self.x(self.start)
            && x < self.x(self.end)
            && (y - level_y(soundboard::line_level(&self.line, self.t(x)))).abs() <= LINE_REACH
    }

    /// Adds a point to the volume line at `t`, where the line is now. Gives its index.
    fn add_point(&mut self, t: f32) -> usize {
        let t = t.clamp(0.0, self.length);
        let v = soundboard::line_level(&self.line, t);
        let i = self.line.partition_point(|p| p[0] < t);
        self.line.insert(i, [t, v]);
        i
    }

    /// Moves point `i` of the volume line, but not past its neighbors.
    fn move_point(&mut self, st: &crate::state::St, i: usize, t: f32, v: f32) {
        let lo = if i > 0 { self.line[i - 1][0] + 0.001 } else { 0.0 };
        let hi = self.line.get(i + 1).map_or(self.length, |p| p[0] - 0.001).max(lo);
        self.line[i] = [t.clamp(lo, hi), snap_level(v)];
        self.stop(st);
    }

    /// Moves the part of the line between points `a` and `b` up or down, from their volumes
    /// `was` as the pointer went from `y0` to `y`.
    fn move_segment(&mut self, st: &crate::state::St, a: usize, b: usize, y0: f32, y: f32, was: [f32; 2]) {
        let d = y_level(y) - y_level(y0);
        let level = |v: f32| (v + d).clamp(0.0, soundboard::LOUDEST);
        let (va, vb) = if (was[0] - was[1]).abs() < 1e-4 {
            let v = snap_level(was[0] + d);
            (v, v)
        } else {
            (level(was[0]), level(was[1]))
        };
        self.line[a][1] = va;
        self.line[b][1] = vb;
        self.stop(st);
    }

    /// Turns the sound around, so the same part stays cut, faded and as loud.
    fn toggle_reverse(&mut self, st: &crate::state::St) {
        self.remember();
        self.flip();
        let len = self.length;
        (self.start, self.end) = (len - self.end, len - self.start);
        (self.fade_in, self.fade_out) = (self.fade_out, self.fade_in);
        self.line = self.line.iter().rev().map(|p| [len - p[0], p[1]]).collect();
        self.set_head(len - self.head);
        let (from, span) = self.view;
        self.view.0 = (len - from - span).clamp(0.0, len - span);
        self.stop(st);
    }

    /// Turns only the audio around.
    fn flip(&mut self) {
        self.data = Arc::new(soundboard::reversed(&self.data));
        self.peaks = Rc::new(self.peaks.iter().rev().copied().collect());
        self.whole = (self.length - self.whole.1, self.length - self.whole.0);
        self.reverse = !self.reverse;
    }

    fn set_speed(&mut self, st: &crate::state::St, v: f32) {
        // In steps of 5 %, so it holds at 1.
        let v = ((v * 20.0).round() / 20.0).clamp(soundboard::SPEEDS.0, soundboard::SPEEDS.1);
        if v != self.speed {
            self.speed = v;
            self.stop(st);
        }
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
        self.fit_fades();
        self.stop(st);
    }

    /// Keeps the edit as it is now for Ctrl+Z. Called before every change.
    fn remember(&mut self) {
        let now = self.edit();
        if self.undo.last() != Some(&now) {
            self.undo.push(now);
        }
        self.redo.clear();
    }

    /// Goes back one cut, or forward again.
    fn step_history(&mut self, st: &crate::state::St, back: bool) {
        let now = self.edit();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(edit) = from.pop() else { return };
        to.push(now);
        self.restore(edit);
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
        // The nearer fade knob.
        let off = |side: Side| (x - self.fade_x(side)).hypot(y - KNOB_Y);
        let side = if off(Side::Start) <= off(Side::End) { Side::Start } else { Side::End };
        if off(side) <= KNOB + 5.0 {
            return Zone::Fade(side);
        }
        if let Some(i) = self.point_near(x, y) {
            return Zone::Point(i);
        }
        if self.on_line(x, y) {
            return Zone::Line;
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
        let mut cut = soundboard::trim(&self.data, from, Some(until));
        self.loudness().apply(&mut cut.frames, from);
        st.preview(Arc::new(soundboard::sped(cut, self.speed)), 1.0);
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
        let short = |v: f32| if v < 0.005 { 0.0 } else { v };
        (sound.fade_in, sound.fade_out) = (short(self.fade_in), short(self.fade_out));
        (sound.volume_line, sound.speed, sound.reverse) = (self.line.clone(), self.speed, self.reverse);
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
        let loud = self.loudness();
        for c in 0..columns {
            let a = index(from + span * c as f32 / columns as f32);
            let b = index(from + span * (c + 1) as f32 / columns as f32).max(a + 1).min(n);
            let peak = self.peaks[a..b].iter().fold(0.0f32, |m, p| m.max(*p));
            let x = left + 2.0 + c as f32 * 4.0;
            let t = from + span * (c as f32 + 0.5) / columns as f32;
            let half = (peak.powf(0.7) * (bottom / 2.0 - 14.0) * loud.at(t)).clamp(1.0, bottom / 2.0 - 4.0);
            // Inside the cut in the colors of the gradient, outside gray.
            let color = if x >= sx && x <= ex {
                let f = ((x - sx) / (ex - sx).max(1.0)).clamp(0.0, 1.0);
                if f < 0.5 { p.grad[0].mix(p.grad[1], f * 2.0) } else { p.grad[1].mix(p.grad[2], f * 2.0 - 1.0) }
            } else {
                ink.alpha(0.22)
            };
            sh = sh.line([x, mid - half], [x, mid + half], 2.5, LineCap::Round, color);
        }
        // The fades: what they take away shaded, and the curve of how loud it is.
        let (top, low) = (3.0, bottom - 3.0);
        let fade = |side: Side, t: f32| match side {
            Side::Start => soundboard::fade_curve((t - self.start) / self.fade_in),
            Side::End => soundboard::fade_curve((self.end - t) / self.fade_out),
        };
        for (side, a, b) in
            [(Side::Start, self.start, self.start + self.fade_in), (Side::End, self.end - self.fade_out, self.end)]
        {
            let (a, b) = (a.max(from), b.min(from + span));
            if b - a <= 0.0 {
                continue;
            }
            let steps = ((self.x(b) - self.x(a)) / 3.0).clamp(2.0, 200.0) as usize;
            let curve: Vec<[f32; 2]> = (0..=steps)
                .map(|i| {
                    let t = a + (b - a) * i as f32 / steps as f32;
                    [self.x(t), top + (1.0 - fade(side, t)) * (low - top)]
                })
                .collect();
            // Closed along the top, without a point twice.
            let mut area = curve.clone();
            if curve[curve.len() - 1][1] > top + 0.5 {
                area.push([self.x(b), top]);
            }
            if curve[0][1] > top + 0.5 {
                area.push([self.x(a), top]);
            }
            sh = sh.fill(area, Color::BLACK.alpha(if p.dark { 0.5 } else { 0.16 })).stroke(
                curve,
                2.0,
                Color::WHITE.alpha(0.85),
            );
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
        // The volume line: bright in the cut, faint outside, straight from point to point.
        let yellow = super::theme::rgb(if p.dark { 0xffc83d } else { 0xd99a00 });
        let (until, level) = (from + span, |t: f32| level_y(soundboard::line_level(&self.line, t)));
        let path = |a: f32, b: f32| -> Vec<[f32; 2]> {
            let mut path = vec![[self.x(a), level(a)]];
            path.extend(self.line.iter().filter(|p| p[0] > a && p[0] < b).map(|p| [self.x(p[0]), level_y(p[1])]));
            path.push([self.x(b), level(b)]);
            path
        };
        sh = sh.stroke(path(from, until), 2.0, yellow.alpha(0.35));
        let (a, b) = (self.start.max(from), self.end.min(until));
        if b > a {
            sh = sh.stroke(path(a, b), 2.0, yellow);
        }
        let lit_point = |i: usize| match (self.dragging, self.hover) {
            (Some(Grab::Point(j, ..)), _) => i == j,
            (Some(Grab::Segment(j, k, ..)), _) => i == j || i == k,
            (None, Some(Zone::Point(j))) => i == j,
            _ => false,
        };
        for (i, pt) in self.line.iter().enumerate() {
            let (x, y) = (self.x(pt[0]), level_y(pt[1]));
            if x < left - 1.0 || x > right + 1.0 {
                continue;
            }
            let r = if lit_point(i) { 6.0 } else { 4.5 };
            let inside = pt[0] >= self.start && pt[0] <= self.end;
            sh = sh.rounded_rect([x - r - 2.0, y - r - 2.0, 2.0 * r + 4.0, 2.0 * r + 4.0], r + 2.0, p.bg).rounded_rect(
                [x - r, y - r, 2.0 * r, 2.0 * r],
                r,
                if inside { yellow } else { yellow.alpha(0.45) },
            );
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
        sh = sh.fill(
            vec![
                [x - half, foot],
                [x + half, foot],
                [x + half, foot - tall + half],
                [x, foot - tall],
                [x - half, foot - tall + half],
            ],
            knob,
        );
        // The knobs that set the fades, at the top corners of the cut, white like the knob of a
        // slider, with an arrow into the cut, over the playhead. One that is pointed at grows, and without a fade it
        // shows a faint one, so it is clear what dragging it does.
        let lit_fade = |side: Side| match (self.dragging, self.hover) {
            (Some(Grab::Fade(sd, _)), _) => sd == side,
            (None, Some(Zone::Fade(sd))) => sd == side,
            _ => false,
        };
        for side in [Side::Start, Side::End] {
            let x = self.fade_x(side);
            if x < left - 1.0 || x > right + 1.0 {
                continue;
            }
            let lit = lit_fade(side);
            let inward = if side == Side::Start { 1.0 } else { -1.0 };
            if lit && self.fade(side) <= 0.0 {
                let hint: Vec<[f32; 2]> = (0..=12)
                    .map(|i| {
                        let f = i as f32 / 12.0;
                        [x + inward * f * 48.0, top + (1.0 - soundboard::fade_curve(f)) * (low - top)]
                    })
                    .collect();
                sh = sh.stroke(hint, 2.0, p.faint);
            }
            let r = if lit { KNOB + 1.5 } else { KNOB };
            let (ky, a) = (KNOB_Y, 3.0);
            sh = sh
                .rounded_rect([x - r - 1.0, ky - r, 2.0 * r + 2.0, 2.0 * r + 2.0], r + 1.0, Color::BLACK.alpha(0.35))
                .rounded_rect([x - r, ky - r, 2.0 * r, 2.0 * r], r, Color::WHITE)
                .stroke(
                    vec![[x - inward * a * 0.6, ky - a], [x + inward * a * 0.6, ky], [x - inward * a * 0.6, ky + a]],
                    2.0,
                    p.accent,
                );
        }
        sh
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
    // The time of what is dragged or pointed at, over the waveform: where it is, and how high.
    let at = |time: f32| (tr.x(time), seconds(time), 6.0);
    let shown = match (tr.dragging, tr.hover) {
        (Some(Grab::Head), _) | (None, Some(Zone::Head)) => Some(at(tr.head)),
        (Some(Grab::Handle(side, _)), _) | (None, Some(Zone::Handle(side))) => Some(at(tr.time(side))),
        (Some(Grab::Fade(side, _)), _) | (None, Some(Zone::Fade(side))) => {
            let v = tr.fade(side);
            let label = match (side, v > 0.0) {
                (Side::Start, false) => t("Drag to fade in").to_string(),
                (Side::End, false) => t("Drag to fade out").to_string(),
                (Side::Start, true) => format!("{} {}", t("Fade in"), seconds(v)),
                (Side::End, true) => format!("{} {}", t("Fade out"), seconds(v)),
            };
            Some((tr.fade_x(side), label, KNOB_Y + KNOB + 10.0))
        }
        (None, Some(Zone::Inside | Zone::Ruler)) => Some(at(tr.aim())),
        // The volume of a point, or of the line at the pointer, under it or over it near the
        // bottom.
        (Some(Grab::Point(i, ..)), _) | (None, Some(Zone::Point(i))) => tr.line.get(i).map(|pt| {
            let y = level_y(pt[1]);
            (tr.x(pt[0]), percent(pt[1]), if y < WAVE - 40.0 { y + 12.0 } else { y - 34.0 })
        }),
        (Some(Grab::Segment(..) | Grab::Line(..)), _) | (None, Some(Zone::Line)) => {
            let (x, _) = tr.pointer;
            let v = soundboard::line_level(&tr.line, tr.t(x));
            let y = level_y(v);
            Some((x, percent(v), if y < WAVE - 40.0 { y + 12.0 } else { y - 34.0 }))
        }
        _ => None,
    };
    let cursor = match (tr.dragging, tr.hover) {
        (Some(Grab::Head | Grab::Fade(..) | Grab::Point(..) | Grab::Segment(..)), _) => Cursor::Grabbing,
        (Some(Grab::Handle(..)), _) | (None, Some(Zone::Handle(_))) => Cursor::ResizeEw,
        (Some(Grab::Line(..)), _) | (None, Some(Zone::Line)) => Cursor::ResizeNs,
        (None, Some(Zone::Head | Zone::Fade(_) | Zone::Point(_))) => Cursor::Grab,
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
                    tr.pointer = (x, y);
                    let zone = tr.zone(x, y);
                    // A double-click on the volume line adds a point, on a point removes it.
                    if d.clicks >= 2 && matches!(zone, Zone::Point(_) | Zone::Line) {
                        tr.remember();
                        match zone {
                            Zone::Point(i) => {
                                tr.line.remove(i);
                            }
                            _ => {
                                tr.add_point(tr.t(x));
                            }
                        }
                        tr.dragging = None;
                        tr.hover = Some(tr.zone(x, y));
                        return;
                    }
                    let grab = match zone {
                        Zone::Head | Zone::Inside | Zone::Ruler => Grab::Head,
                        Zone::Handle(side) => Grab::Handle(side, tr.x(tr.time(side)) - x),
                        Zone::Fade(side) => Grab::Fade(side, tr.fade_x(side) - x),
                        Zone::Point(i) => {
                            let pt = tr.line[i];
                            Grab::Point(i, tr.x(pt[0]) - x, level_y(pt[1]) - y)
                        }
                        Zone::Line => Grab::Line(x, y),
                        Zone::Outside => Grab::Handle(if x < tr.x(tr.start) { Side::Start } else { Side::End }, 0.0),
                    };
                    if !matches!(grab, Grab::Head) {
                        tr.remember();
                    }
                    tr.dragging = Some(grab);
                    match grab {
                        Grab::Head => tr.set_head(tr.stick(tr.t(x))),
                        Grab::Handle(side, offset) => tr.set(&st, side, tr.t(x + offset)),
                        Grab::Fade(side, offset) => tr.drag_fade(&st, side, x + offset),
                        _ => {}
                    }
                }
                Phase::Move => {
                    tr.pointer = (x, y);
                    // A press on the line that moves: the part between two points goes up or
                    // down, elsewhere a new point follows the pointer.
                    if let Some(Grab::Line(x0, y0)) = tr.dragging
                        && (x - x0).hypot(y - y0) > MOVED
                    {
                        let t = tr.t(x0);
                        let i = tr.line.partition_point(|pt| pt[0] <= t);
                        tr.dragging = Some(if i > 0 && i < tr.line.len() {
                            Grab::Segment(i - 1, i, y0, [tr.line[i - 1][1], tr.line[i][1]])
                        } else {
                            let j = tr.add_point(t);
                            Grab::Point(j, tr.x(tr.line[j][0]) - x0, level_y(tr.line[j][1]) - y0)
                        });
                    }
                    match tr.dragging {
                        Some(Grab::Head) => tr.set_head(tr.stick(tr.t(x))),
                        Some(Grab::Handle(side, offset)) => tr.set(&st, side, tr.t(x + offset)),
                        Some(Grab::Fade(side, offset)) => tr.drag_fade(&st, side, x + offset),
                        Some(Grab::Point(i, dx, dy)) => tr.move_point(&st, i, tr.t(x + dx), y_level(y + dy)),
                        Some(Grab::Segment(a, b, y0, was)) => tr.move_segment(&st, a, b, y0, y, was),
                        Some(Grab::Line(..)) | None => {}
                    }
                }
                Phase::Up => {
                    // A click on the line that did not drag moves the playhead, as in the cut.
                    if let Some(Grab::Line(..)) = tr.dragging {
                        tr.set_head(tr.stick(tr.t(x)));
                    }
                    let now = tr.edit();
                    if !matches!(tr.dragging, Some(Grab::Head) | None) && tr.undo.last() == Some(&now) {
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
    if let Some((x, label, y)) = shown {
        // About as wide as the label, so it stays in the box.
        let wide = label.chars().count() as f32 * 7.5 + 16.0;
        let x = (x - wide / 2.0).clamp(0.0, (w - wide).max(0.0));
        wave = wave.child(
            el().absolute(x, y)
                .h(22.0)
                .px(8.0)
                .center()
                .radius(8.0)
                .fill(p.popover)
                .border(1.0, p.line)
                .inert()
                .child(text(label).font(ty::NUMBER).color(p.text)),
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

    // A time to type: `get` reads it, `set` changes it.
    type Get = fn(&Trim) -> f32;
    type Set = fn(&mut Trim, &crate::state::St, f32);
    let field = |k: &str, title: &str, get: Get, set: Set| {
        let value = get(tr);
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
                        && (v - get(tr)).abs() > 1e-4
                    {
                        tr.remember();
                        set(tr, &st, v);
                    }
                },
            ),
        )
    };
    let start = field("trim-start", t("Start"), |tr| tr.start, |tr, st, v| tr.set(st, Side::Start, v));
    let fade_in = field("trim-fade-in", t("Fade in"), |tr| tr.fade_in, |tr, st, v| tr.set_fade(st, Side::Start, v));
    let fade_out = field("trim-fade-out", t("Fade out"), |tr| tr.fade_out, |tr, st, v| tr.set_fade(st, Side::End, v));
    let end = field("trim-end", t("End"), |tr| tr.end, |tr, st, v| tr.set(st, Side::End, v));
    let times = row()
        .w_full()
        .center_y()
        .child(row().grow(1.0).gap(16.0).child(start).child(fade_in))
        .child(
            col()
                .gap(2.0)
                .items_center()
                .child(text(t("Length").to_string()).font(ty::CAPTION).color(p.dim))
                .child(text(seconds((tr.end - tr.start) / tr.speed)).font(ty::NUMBER).color(p.text).h(28.0)),
        )
        .child(row().grow(1.0).gap(16.0).justify_end().child(fade_out).child(end));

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
    // How fast, backwards, and the volume line back to even. Speed goes from a quarter to four
    // times on a slider that has 1 in the middle.
    let (slow, fast) = soundboard::SPEEDS;
    let speed_at = move |f: f32| slow * (fast / slow).powf(f);
    let frac = (tr.speed / slow).ln() / (fast / slow).ln();
    let speed = row()
        .gap(10.0)
        .center_y()
        .child(icons::line("timer", 16.0, p.dim))
        .child(text(t("Speed").to_string()).font(ty::BODY).color(p.text))
        .child(
            widgets::slider(p, "trim-speed", t("Speed"), frac, &[0.5], move |s: &mut Ui, f, done, _tx: &mut Tx| {
                let st = s.st.clone();
                let Some(tr) = trim(s) else { return };
                if !tr.sliding {
                    tr.remember();
                    tr.sliding = true;
                }
                let v = speed_at(f);
                tr.set_speed(&st, if (v - 1.0).abs() < 0.06 { 1.0 } else { v });
                if done {
                    tr.sliding = false;
                    if tr.undo.last() == Some(&tr.edit()) {
                        tr.undo.pop();
                    }
                }
            })
            .w(170.0),
        )
        .child(
            settings::value_field(
                s,
                p,
                "trim-speed",
                format!("{:.2}×", tr.speed),
                format!("{:.2}", tr.speed),
                |text| super::typed_number(text, &["×", "x"]).map(|v| v as f32).filter(|v| v.is_finite()),
                |s: &mut Ui, v: f32| {
                    let st = s.st.clone();
                    if let Some(tr) = trim(s)
                        && (v - tr.speed).abs() > 1e-3
                    {
                        tr.remember();
                        tr.set_speed(&st, v);
                    }
                },
            )
            .w(settings::VALUE_W),
        );
    let backwards = row()
        .gap(10.0)
        .center_y()
        .child(widgets::switch(p, "trim-reverse", tr.reverse, t("Backwards")).on_press(|s: &mut Ui| {
            let st = s.st.clone();
            if let Some(tr) = trim(s) {
                tr.toggle_reverse(&st);
            }
        }))
        .child(text(t("Backwards").to_string()).font(ty::BODY).color(p.text));
    let flat = widgets::button(p, "trim-flat", Some("undo-2"), t("Reset volume"), Kind::Normal);
    let flat = if tr.line.is_empty() {
        flat.opacity(0.5).disabled(true)
    } else {
        flat.on_press(|s: &mut Ui| {
            let st = s.st.clone();
            if let Some(tr) = trim(s) {
                tr.remember();
                tr.line.clear();
                tr.stop(&st);
            }
        })
    };
    let tools = row().w_full().gap(28.0).center_y().child(speed).child(backwards).child(el().grow(1.0)).child(flat);
    let mut hints = row().gap(18.0).center();
    for (keys, what) in [
        (vec![t("Spacebar")], t("Listen")),
        (vec!["←", "→"], t("Move the playhead")),
        (vec!["I", "O"], t("Set start and end")),
        (vec![t("Double-click")], t("Add or remove a volume point")),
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
                .help(with_key(t("Save"), "S"))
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
        .child(tools)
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
                .child(text(t("Sound editor").to_string()).font(ty::TITLE).color(p.text))
                .child(text(tr.name.clone()).font(ty::SMALL).color(p.dim)),
        )
        .child(icons::line("audio-lines", 20.0, p.accent_text));
    // An edit that is not saved yet stays open on a click next to the dialog.
    widgets::dialog_frame(
        p,
        key,
        780.0,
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
