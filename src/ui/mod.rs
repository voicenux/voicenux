//! The window and everything in it, drawn with Rune. `Ui` is the state Rune hands to the view and
//! to every handler; what the app knows and does lives in `State` (`st`).

pub mod advanced;
pub mod ai;
pub mod backup;
pub mod board;
pub mod bottombar;
pub mod dialogs;
pub mod emoji;
pub mod emoji_picker;
pub mod find_sounds;
pub mod find_voices;
pub mod help;
pub mod icons;
pub mod keys;
pub mod onboarding;
pub mod pics;
pub mod settings;
pub mod sidebar;
pub mod soundboard;
pub mod stack;
pub mod theme;
pub mod tour;
pub mod trim;
pub mod voicelab;
pub mod voices;
pub mod widgets;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use rune::{AppHandle, Color, Cx, El, Key, KeyEvent, Tx, col, el, row};

use crate::i18n::{fill, t, t_dyn};
use crate::state::{Change, St, State, all_paused};
use dialogs::Dialog;
use theme::Pal;
use widgets::Menu;

/// The pages: id, Lucide icon and title.
pub const PAGES: &[(&str, &str, &str)] = &[
    ("voices", "mic", "Voices"),
    ("soundboard", "volume-2", "Soundboard"),
    ("voicelab", "flask-conical", "Voicelab"),
    ("settings", "settings", "Settings"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Voices,
    Soundboard,
    Voicelab,
    Settings,
    /// Advanced settings, a page of Settings.
    Advanced,
}

impl Page {
    pub fn id(self) -> &'static str {
        match self {
            Page::Voices => "voices",
            Page::Soundboard => "soundboard",
            Page::Voicelab => "voicelab",
            Page::Settings => "settings",
            Page::Advanced => "advanced",
        }
    }

    pub fn from_id(id: &str) -> Option<Page> {
        Some(match id {
            "voices" => Page::Voices,
            "soundboard" | "sounds" => Page::Soundboard,
            "voicelab" | "lab" => Page::Voicelab,
            "settings" => Page::Settings,
            "advanced" => Page::Advanced,
            _ => return None,
        })
    }

    /// The page of the sidebar this one belongs to.
    pub fn top(self) -> Page {
        if self == Page::Advanced { Page::Settings } else { self }
    }
}

/// What a note can bring back.
#[derive(Clone, Debug)]
pub enum Undo {
    Sounds { token: u64, ids: Vec<String> },
    Voices { token: u64, ids: Vec<String> },
}

/// A short note at the bottom of the window.
#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub undo: Option<Undo>,
    /// Seconds on the poll clock when it goes.
    pub until: f64,
}

/// The pages you saw, for the back and forward buttons of the mouse, like in a browser.
#[derive(Default)]
pub struct History {
    back: Vec<Page>,
    forward: Vec<Page>,
}

/// The levels of the meters, moved by a thread of their own without building the view again.
#[derive(Clone)]
pub struct Meters {
    pub input: rune::Live<f32>,
    pub output: rune::Live<f32>,
    pub sounds: rune::Live<f32>,
    /// The lit part of the microphone meter.
    pub lit: bottombar::Lit,
    /// The scale of the rings around the selected voice: they breathe with your voice.
    pub orb: rune::Live<f32>,
}

impl Default for Meters {
    fn default() -> Self {
        Meters {
            input: rune::Live::new(0.0),
            output: rune::Live::new(0.0),
            sounds: rune::Live::new(0.0),
            lit: bottombar::Lit::default(),
            orb: rune::Live::new(1.0),
        }
    }
}

pub struct Ui {
    pub st: St,
    pub handle: Option<AppHandle<Ui>>,
    /// Changes of `st` since the last turn.
    changes: Rc<RefCell<Vec<Change>>>,
    pub page: Page,
    pub pics: pics::Pics,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    /// Dialogs, the top one last.
    pub dialogs: Vec<Dialog>,
    pub menu: Option<Menu>,
    pub voices: voices::VoicesUi,
    pub sounds: soundboard::SoundsUi,
    pub lab: voicelab::LabUi,
    pub settings: settings::SettingsUi,
    pub advanced: advanced::AdvancedUi,
    pub tour: Option<tour::Tour>,
    pub confetti: Option<tour::Confetti>,
    pub history: History,
    pub meters: Meters,
    /// The engine stopped, with its message.
    pub banner: Option<String>,
    /// Seconds on the poll clock.
    pub now: f64,
    /// Files are dragged over the window.
    pub dropping: bool,
    /// The welcome dialog showed once in this run.
    pub welcomed: bool,
    pub app: crate::app::AppParts,
    /// The window is on screen.
    pub visible: bool,
    /// The size of the window in points and whether it is maximized, for the next start.
    pub geometry: Option<(f32, f32, bool)>,
    /// Sounds playing right now, with how far, from 0 to 1, and whether they are paused.
    pub playing: Vec<(String, f32, bool)>,
    /// The rings of the sounds that play, by id.
    pub rings: HashMap<String, Vec<soundboard::Ring>>,
    /// The slider being dragged, and where it is, before the value lands.
    pub sliding: Option<(String, f32)>,
    /// Dark colors, as the view found last.
    pub dark: std::cell::Cell<bool>,
    /// The value being typed into, by key, and its text.
    pub typing_key: Option<String>,
    pub typing_edit: rune::TextEdit,
    /// Cards grown under the pointer.
    pub lifts: widgets::Lifts,
    /// Where the last page came from: 1 from below in the sidebar, -1 from above.
    pub page_dir: f32,
}

impl Ui {
    pub fn new(handle: Option<AppHandle<Ui>>) -> Ui {
        let st = State::new();
        let changes: Rc<RefCell<Vec<Change>>> = Rc::default();
        st.subscribe({
            let changes = changes.clone();
            move |c| changes.borrow_mut().push(c.clone())
        });
        let page = Page::from_id(&st.config.borrow().page).unwrap_or(Page::Voices);
        let mut ui = Ui {
            voices: voices::VoicesUi::new(&st),
            sounds: soundboard::SoundsUi::new(&st),
            lab: voicelab::LabUi::default(),
            settings: settings::SettingsUi::default(),
            advanced: advanced::AdvancedUi::default(),
            st,
            handle,
            changes,
            page: Page::Voices,
            pics: pics::Pics::default(),
            toasts: Vec::new(),
            next_toast: 0,
            dialogs: Vec::new(),
            menu: None,
            tour: None,
            confetti: None,
            history: History::default(),
            meters: Meters::default(),
            banner: None,
            now: 0.0,
            dropping: false,
            welcomed: false,
            app: Default::default(),
            visible: true,
            geometry: None,
            playing: Vec::new(),
            rings: HashMap::new(),
            sliding: None,
            dark: std::cell::Cell::new(true),
            typing_key: None,
            typing_edit: rune::TextEdit::new(""),
            lifts: widgets::Lifts::default(),
            page_dir: 1.0,
        };
        ui.goto(page);
        ui.history = History::default();
        ui
    }

    /// Where a slider shows: where you drag it, else its value.
    pub fn slid(&self, key: &str, frac: f32) -> f32 {
        match &self.sliding {
            Some((k, f)) if k == key => *f,
            _ => frac,
        }
    }

    /// The colors, where no `Cx` is at hand, like in the rows of a list.
    pub fn pal_now(&self) -> Pal {
        Pal::new(self.dark.get())
    }

    pub fn pal(&self, cx: &Cx<Ui>) -> Pal {
        let dark = match self.st.config.borrow().appearance.as_str() {
            "light" => false,
            "dark" => true,
            _ => cx.system_dark(),
        };
        self.dark.set(dark);
        Pal::new(dark)
    }

    /// Shows a page. Voicelab opens on the voice you use, if it is one of yours.
    pub fn goto(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        self.history.back.push(self.page);
        self.history.forward.clear();
        self.show(page);
    }

    fn show(&mut self, page: Page) {
        if page == Page::Voicelab {
            let v = self.st.current();
            if !v.builtin {
                self.lab.open(&self.st, &v.id);
            }
        }
        let place = |p: Page| {
            PAGES.iter().position(|(id, ..)| *id == p.top().id()).unwrap_or(0) * 2 + (p == Page::Advanced) as usize
        };
        self.page_dir = if place(page) >= place(self.page) { 1.0 } else { -1.0 };
        self.page = page;
        self.menu = None;
        let id = page.top().id();
        if self.st.config.borrow().page != id {
            self.st.config.borrow_mut().page = id.to_string();
            self.st.save_later();
        }
        tour::on_visit(self, page);
    }

    /// Back or forward through the pages you saw. Back goes up first: out of a folder, or from
    /// Advanced to Settings.
    pub fn step_history(&mut self, back: bool) {
        if !self.dialogs.is_empty() {
            return;
        }
        if back {
            if self.page == Page::Voices && self.voices.board.folder.is_some() {
                self.voices.board.open(None);
                return;
            }
            if self.page == Page::Soundboard && self.sounds.board.folder.is_some() {
                self.sounds.board.open(None);
                return;
            }
            if self.page == Page::Advanced {
                self.show(Page::Settings);
                return;
            }
        }
        let h = &mut self.history;
        let (from, to) = if back { (&mut h.back, &mut h.forward) } else { (&mut h.forward, &mut h.back) };
        if let Some(page) = from.pop() {
            to.push(self.page);
            self.show(page);
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.add_toast(text.into(), None, 2.5);
    }

    fn add_toast(&mut self, text: String, undo: Option<Undo>, secs: f64) {
        self.next_toast += 1;
        // Only three at a time: the oldest goes, and its Undo with it.
        while self.toasts.len() >= 3 {
            let old = self.toasts.remove(0);
            self.forget(&old);
        }
        self.toasts.push(Toast { id: self.next_toast, text, undo, until: self.now + secs });
    }

    /// A note is gone: what it could bring back goes for good.
    fn forget(&self, toast: &Toast) {
        match &toast.undo {
            Some(Undo::Sounds { token, ids }) => ids.iter().for_each(|id| self.st.forget_removed(*token, id)),
            Some(Undo::Voices { token, ids }) => ids.iter().for_each(|id| self.st.forget_voice(*token, id)),
            None => {}
        }
    }

    pub fn dismiss_toast(&mut self, id: u64) {
        if let Some(i) = self.toasts.iter().position(|t| t.id == id) {
            let t = self.toasts.remove(i);
            self.forget(&t);
        }
    }

    /// Undo in a note: back in the other order, so each one finds its old place again.
    pub fn undo_toast(&mut self, id: u64) {
        let Some(i) = self.toasts.iter().position(|t| t.id == id) else { return };
        let t = self.toasts.remove(i);
        match t.undo {
            Some(Undo::Sounds { token, ids }) => ids.iter().rev().for_each(|id| self.st.undo_remove(token, id)),
            Some(Undo::Voices { token, ids }) => ids.iter().rev().for_each(|id| self.st.undo_delete_voice(token, id)),
            None => {}
        }
    }

    pub fn open_dialog(&mut self, d: Dialog) {
        self.menu = None;
        self.dialogs.push(d);
    }

    pub fn close_dialog(&mut self) {
        if let Some(d) = self.dialogs.pop() {
            dialogs::closed(self, d);
        }
    }

    /// The window comes to the front.
    pub fn present(&mut self) {
        if let Some(h) = &self.handle {
            h.open();
        }
        if !self.st.config.borrow().onboarded && !self.welcomed {
            self.welcomed = true;
            self.open_dialog(Dialog::Welcome(onboarding::Welcome::new(0)));
        }
    }

    /// Takes in what changed in `st`. Gives true when the view needs to run again.
    fn take_changes(&mut self, tx: &mut Tx) -> bool {
        let list: Vec<Change> = std::mem::take(&mut *self.changes.borrow_mut());
        if list.is_empty() {
            return false;
        }
        for c in &list {
            match c {
                Change::Notice(text) => {
                    if self.visible {
                        self.toast(text.clone());
                    }
                }
                Change::SoundRemoved { token, ids, title } => {
                    self.add_toast(title.clone(), Some(Undo::Sounds { token: *token, ids: ids.clone() }), 6.0);
                }
                Change::VoicesRemoved { token, ids, title } => {
                    self.add_toast(title.clone(), Some(Undo::Voices { token: *token, ids: ids.clone() }), 6.0);
                }
                // New voices from files open in Voicelab, where you see what they are.
                Change::VoicesImported(ids) => {
                    if let Some(last) = ids.last().cloned() {
                        self.goto(Page::Voicelab);
                        self.lab.open(&self.st, &last);
                        let text = match ids.as_slice() {
                            [id] => fill(t("Added {}"), &[&self.st.voice(id).map(|v| v.name).unwrap_or_default()]),
                            _ => fill(t("Added {} voices"), &[&ids.len().to_string()]),
                        };
                        self.toast(text);
                    }
                }
                Change::Engine(err) => {
                    self.banner =
                        err.as_ref().map(|e| fill(t("The audio engine stopped: {}. Is PipeWire running?"), &[e]));
                }
                // An app wants to control Voicenux: ask, even from the tray.
                Change::ApiAsk(peer) => {
                    self.present();
                    self.open_dialog(Dialog::ApiAsk(peer.clone()));
                }
                // An AI voice needs a download: offer it, even from the tray.
                Change::AiMissing(id) => {
                    self.present();
                    ai::offer(self, id);
                }
                Change::Voices => {
                    self.voices.board.keep(|id| self.st.voice(id).is_some());
                }
                Change::Voice => {
                    self.voices.ripple = (self.voices.ripple.0 + 1, self.now);
                }
                Change::Sounds => {
                    let lib = self.st.library.borrow();
                    self.sounds.board.keep(|id| lib.find(id).is_some());
                }
                _ => {}
            }
            crate::app::changed(self, c, tx);
        }
        true
    }
}

/// Runs every turn: background work, changes, notes that time out, playing sounds.
pub fn poll(s: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    s.now = clock;
    // Background work tells what it changed through `st`'s changes, so its running alone draws
    // nothing.
    let (_, next) = crate::exec::run();
    let mut dirty = s.take_changes(tx);
    // Notes that ran out.
    let gone: Vec<u64> = s.toasts.iter().filter(|t| t.until <= clock).map(|t| t.id).collect();
    for id in gone {
        s.dismiss_toast(id);
        dirty = true;
    }
    if s.confetti.as_ref().is_some_and(|c| c.until <= clock) {
        s.confetti = None;
        dirty = true;
    }
    let mut wake = next;
    if let Some(c) = &s.confetti {
        let d = Duration::from_secs_f64((c.until - clock).max(0.05));
        wake = Some(wake.map_or(d, |w| w.min(d)));
    }
    if let Some(soonest) = s.toasts.iter().map(|t| t.until - clock).reduce(f64::min) {
        let d = Duration::from_secs_f64(soonest.max(0.05));
        wake = Some(wake.map_or(d, |w| w.min(d)));
    }
    // Sounds that play: their rings run on their own, the view changes only when one starts,
    // starts again, pauses or ends. Looked at ten times a second while the window shows.
    if s.visible {
        let playing = s.st.playing_progress();
        dirty |= soundboard::follow_rings(s, &playing, clock);
        dirty |= all_paused(&playing) != all_paused(&s.playing);
        s.playing = playing;
        let downloading = s.page == Page::Settings && crate::speech::progress().is_some();
        dirty |= downloading;
        if !s.playing.is_empty()
            || s.sounds.find.busy()
            || ai::busy()
            || find_voices::busy(s)
            || trim::busy(s)
            || stack::busy(s)
            || downloading
        {
            let d = Duration::from_millis(100);
            wake = Some(wake.map_or(d, |w| w.min(d)));
        }
    }
    dirty |= s.sounds.find.poll(&s.st);
    dirty |= ai::poll(s);
    dirty |= trim::poll(s);
    dirty |= stack::poll(s);
    // The editor of Voicelab shows a voice of your own, with its name in the field.
    if s.page == Page::Voicelab {
        let st = s.st.clone();
        let before = s.lab.open.clone();
        s.lab.shown(&st);
        dirty |= before != s.lab.open;
    }
    dirty |= find_voices::poll(s);
    if let Some(w) = wake {
        tx.wake_after(w);
    }
    // What changed from outside (a shortcut, the tray, a download, a note running out) moves as
    // smoothly as a click would.
    if dirty {
        tx.animated();
    }
    dirty
}

/// Keys that work on every page. Menus, dialogs and fields keep their own keys.
pub fn on_key(s: &mut Ui, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.menu.is_some() && matches!(ev.key, Key::Escape) {
        s.menu = None;
        return true;
    }
    if !s.dialogs.is_empty() {
        return dialogs::on_key(s, ev, tx);
    }
    let m = ev.mods;
    if matches!(ev.key, Key::Function(1)) && !m.ctrl {
        s.open_dialog(Dialog::Help);
        return true;
    }
    if let Key::Command(c) = ev.key {
        if m.alt {
            return false;
        }
        let st = s.st.clone();
        match c.to_ascii_lowercase() {
            'f' => match s.page {
                Page::Soundboard => s.sounds.search.focused = true,
                Page::Advanced => s.advanced.search.focused = true,
                _ => {
                    s.goto(Page::Voices);
                    s.voices.search.focused = true;
                }
            },
            '1' => s.goto(Page::Voices),
            '2' => s.goto(Page::Soundboard),
            '3' => s.goto(Page::Voicelab),
            '4' | ',' => s.goto(Page::Settings),
            't' => crate::app::run(s, "voice-toggle", true),
            'h' => crate::app::run(s, "hear-toggle", true),
            'b' => crate::app::run(s, "background-toggle", true),
            'm' => crate::app::run(s, "mute-toggle", true),
            'p' => crate::app::run(s, "pause-sounds", true),
            'r' => {
                let favorites = m.shift;
                if st.random_voice(favorites) {
                    s.toast(fill(t("Voice: {}"), &[&t_dyn(&st.current().name)]));
                } else if favorites {
                    s.toast(t("Star two voices or more first"));
                }
            }
            'o' => {
                s.goto(Page::Soundboard);
                soundboard::add_files(tx);
            }
            'n' => {
                s.goto(Page::Voicelab);
                voicelab::new_voice(s);
            }
            '?' | '/' => s.open_dialog(Dialog::Help),
            // Brings back the sound or voice removed last, while its note is up.
            'z' if tx.focused().is_none() => {
                let done = match s.page {
                    Page::Soundboard => st.undo_last_remove(),
                    Page::Voices | Page::Voicelab => st.undo_last_voice_delete(),
                    _ => false,
                };
                if !done {
                    return false;
                }
            }
            'a' if tx.focused().is_none() => match s.page {
                Page::Voices => voices::pick_all(s),
                Page::Soundboard => soundboard::pick_all(s),
                _ => return false,
            },
            'w' => tx.close_window(),
            'q' => crate::app::quit(s, tx),
            _ => return false,
        }
        return true;
    }
    match &ev.key {
        Key::Escape => {
            if s.tour.is_some() {
                s.tour = None;
                return true;
            }
            match s.page {
                Page::Voices if !s.voices.board.picks.is_empty() => s.voices.board.picks.clear(),
                Page::Soundboard if !s.sounds.board.picks.is_empty() => s.sounds.board.picks.clear(),
                Page::Soundboard => s.st.stop_sounds(),
                Page::Advanced => s.show(Page::Settings),
                _ => return false,
            }
            true
        }
        // Backspace goes up out of a folder.
        Key::Backspace if tx.focused().is_none() => match s.page {
            Page::Voices if s.voices.board.folder.is_some() => {
                s.voices.board.open(None);
                true
            }
            Page::Soundboard if s.sounds.board.folder.is_some() => {
                s.sounds.board.open(None);
                true
            }
            _ => false,
        },
        Key::Left if m.alt => {
            s.step_history(true);
            true
        }
        Key::Right if m.alt => {
            s.step_history(false);
            true
        }
        Key::Delete if tx.focused().is_none() => match s.page {
            Page::Voices => voices::delete_picks(s),
            Page::Soundboard => soundboard::delete_picks(s),
            _ => false,
        },
        // Typing anywhere on the voice page searches voices.
        Key::Text(typed)
            if s.page == Page::Voices
                && tx.focused().is_none()
                && !m.ctrl
                && !m.alt
                && typed.chars().all(|c| !c.is_control())
                && !typed.trim().is_empty() =>
        {
            s.voices.search.replace_text(format!("{}{typed}", s.voices.search.text));
            s.voices.search.focused = true;
            true
        }
        _ => false,
    }
}

/// The whole window.
pub fn view(s: &Ui, cx: &mut Cx<Ui>) -> El {
    let p = s.pal(cx);
    cx.press_cursor(rune::Cursor::Pointer);
    cx.help_look(theme::help_look(&p));
    let size = cx.layout_size("vn-root").map(|[w, h]| (w, h)).unwrap_or((1180.0, 760.0));
    let page = match s.page {
        Page::Voices => voices::view(s, cx, &p),
        Page::Soundboard => soundboard::view(s, cx, &p),
        Page::Voicelab => voicelab::view(s, cx, &p),
        Page::Settings => settings::view(s, cx, &p),
        Page::Advanced => advanced::view(s, cx, &p),
    };
    let content = col()
        .key("vn-content")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .children(s.banner.as_ref().map(|b| widgets::banner(&p, b)))
        .child(
            el().key(format!("vn-page-{}", s.page.id()))
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .transition(theme::motion::page(s.page_dir))
                .transition_motion(theme::motion::GLIDE, theme::motion::SNAP_EXIT)
                .child(page),
        )
        .child(bottombar::view(s, cx, &p, size.0));

    let mut root = row()
        .key("vn-root")
        .w_full()
        .h_full()
        .fill(p.bg)
        .hover_motion_within(theme::motion::HOVER_IN, theme::motion::HOVER_OUT)
        .child(ambient(&p))
        .child(sidebar::view(s, cx, &p))
        .child(content)
        .on_drop_files(|s: &mut Ui, files: &[std::path::PathBuf], _tx: &mut Tx| {
            s.dropping = false;
            let files = files.to_vec();
            if files.iter().any(|p| !crate::voice::is_voice_file(p)) {
                s.goto(Page::Soundboard);
            }
            s.st.import_files(files);
        })
        .on_drop_hover(|s: &mut Ui, over: bool, _tx: &mut Tx| s.dropping = over)
        .on_button(|s: &mut Ui, b: rune::PointerButton, _tx: &mut Tx| match b {
            rune::PointerButton::Back => {
                s.step_history(true);
                true
            }
            rune::PointerButton::Forward => {
                s.step_history(false);
                true
            }
            _ => false,
        })
        .on_any_press(|s: &mut Ui, _b: rune::PointerButton, p: rune::PointerEvent, _tx: &mut Tx| {
            // A click next to a menu closes it and still does what it hits.
            if let Some(m) = &s.menu
                && !m.contains(p.window_x, p.window_y)
            {
                s.menu = None;
            }
        });
    if s.dropping {
        root = root.child(widgets::drop_mark(&p));
    }
    // A dragged tile goes on top of everything, so it can leave its page, in window points,
    // and the line where it lands under it.
    let drag = match s.page {
        Page::Voices => s.voices.board.drag.as_ref(),
        Page::Soundboard => s.sounds.board.drag.as_ref(),
        _ => None,
    };
    root = root.children(drag.and_then(|d| board::drop_line(&p, d)));
    root = root.children(match s.page {
        Page::Voices => voices::ghost(s, &p),
        Page::Soundboard => soundboard::ghost(s, &p),
        _ => None,
    });
    if let Some(tour) = &s.tour {
        root = root.children(tour::view(s, cx, &p, tour, size));
    }
    if let Some(c) = &s.confetti {
        root = root.child(tour::confetti(&p, c));
    }
    root = root.child(widgets::toasts(&p, &s.toasts));
    if let Some(m) = &s.menu {
        root = root.child(widgets::menu_view(&p, cx, m, size));
    }
    for (i, d) in s.dialogs.iter().enumerate() {
        root = root.child(widgets::scrim(&p, i)).child(dialogs::view(s, cx, &p, d, i, size));
    }
    // The caret of the focused field, on top: ours, so it can fade in and out.
    if let Some(at) = cx.caret("vn-root") {
        root = root.child(widgets::caret(&p, at));
    }
    root
}

/// The soft light in the corners of the window.
fn ambient(p: &Pal) -> El {
    let glow = |center: [f32; 2], r: [f32; 2], c: Color| {
        el().absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radial_gradient(center, r, [(0.0, c), (1.0, c.alpha(0.0))])
            .inert()
            .a11y_hidden()
    };
    el().key("vn-ambient")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .inert()
        .a11y_hidden()
        .child(glow([0.85, -0.1], [760.0, 460.0], p.ambient[0]))
        .child(glow([-0.05, 1.05], [600.0, 380.0], p.ambient[1]))
        .child(glow([0.4, 1.15], [700.0, 300.0], p.ambient[2]))
}

/// Peak level to a meter position, 0 at -60 dBFS and 1 at 0 dBFS.
pub fn meter(peak: f32) -> f32 {
    ((20.0 * peak.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// A tooltip with its key, like "Random voice (Ctrl+R)".
pub fn with_key(tip: &str, key: &str) -> String {
    format!("{tip} ({}+{key})", t("Ctrl"))
}

/// A number someone typed: "1,5", "+3 dB", "80 %". `units` are cut off the end first.
pub fn typed_number(text: &str, units: &[&str]) -> Option<f64> {
    let mut t = text.trim().replace(',', ".").to_lowercase();
    for u in units {
        if let Some(rest) = t.strip_suffix(u) {
            t = rest.trim().to_string();
        }
    }
    t.trim_start_matches('+').parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Lower case and without accents, so "mause" finds "Mäuse" and "cafe" finds "Café".
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ß' => out.push_str("ss"),
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ą' => out.push('a'),
            'ç' | 'ć' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' | 'ę' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ı' => out.push('i'),
            'ñ' | 'ń' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ğ' => out.push('g'),
            'ł' => out.push('l'),
            'ś' | 'ş' => out.push('s'),
            'ź' | 'ż' => out.push('z'),
            'ё' => out.push('е'),
            // A combining accent, as in "e" and "\u{301}".
            '\u{300}'..='\u{36f}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meters_span_sixty_db() {
        assert_eq!(meter(1.0), 1.0);
        assert_eq!(meter(0.0), 0.0);
        assert!((meter(0.001) - 0.0).abs() < 1e-4);
    }

    #[test]
    fn folding_drops_accents() {
        assert_eq!(fold("Mäuse Café"), "mause cafe");
        assert_eq!(typed_number("+3 dB", &["db"]), Some(3.0));
        assert_eq!(typed_number("1,5", &[]), Some(1.5));
    }

    #[test]
    fn pages_have_ids() {
        for (id, ..) in PAGES {
            assert_eq!(Page::from_id(id).map(Page::id), Some(*id));
        }
        let _ = row();
    }
}
