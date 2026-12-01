//! Finds more AI voices on Hugging Face and adds them with one click: the download dialog asks
//! how high the voice is, and the voice lands among your own.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rune::{Cx, El, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text, text_input};

use super::dialogs::Dialog;
use super::theme::{Pal, motion, ty};
use super::widgets;
use super::{Ui, icons};
use crate::ai::{self, hub};
use crate::i18n::{fill, t};
use crate::state::St;

/// The sizes of repos are read this many at a time, those at the top first.
const PARALLEL: usize = 6;
/// The pause after typing before it searches.
const TYPING: Duration = Duration::from_millis(400);

type Sizes = HashMap<String, u64>;

thread_local! {
    /// What was searched last, so the dialog opens again where you left it.
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
    static RESULTS: RefCell<HashMap<String, Vec<hub::Hit>>> = RefCell::default();
    /// The sizes of the files of each repo, by repo.
    static SIZES: RefCell<HashMap<String, Sizes>> = RefCell::default();
}

enum Msg {
    Found { no: u32, words: String, result: Result<Vec<hub::Hit>, hub::Error> },
    Sizes { repo: String, result: Result<Sizes, hub::Error> },
}

enum Show {
    Start,
    Loading,
    Results(Vec<hub::Hit>),
    Message(String),
}

pub struct FindVoices {
    pub search: TextEdit,
    due: Option<Instant>,
    last: String,
    search_no: u32,
    show: Show,
    /// Repos whose sizes are still to read, and how many are read right now.
    queue: VecDeque<(String, String)>,
    reading: usize,
    /// A hit to add as soon as its size is known.
    adding: Option<hub::Hit>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

/// Opens the dialog, with `words` searched when there are any.
pub fn open(s: &mut Ui, words: &str) {
    let words = if words.is_empty() { LAST.with_borrow(|l| l.clone()) } else { words.to_string() };
    let mut search = TextEdit::new(words.clone());
    search.focused = true;
    let (tx, rx) = channel();
    let mut f = FindVoices {
        search,
        due: None,
        // Not a search anyone types, so the first one always runs.
        last: "\u{0}".into(),
        search_no: 0,
        show: Show::Start,
        queue: VecDeque::new(),
        reading: 0,
        adding: None,
        tx,
        rx,
    };
    f.run(words);
    s.open_dialog(Dialog::FindVoices(Box::new(f)));
}

fn finder(s: &mut Ui) -> Option<&mut FindVoices> {
    s.dialogs.iter_mut().rev().find_map(|d| match d {
        Dialog::FindVoices(f) => Some(&mut **f),
        _ => None,
    })
}

fn search_edit(s: &mut Ui) -> &mut TextEdit {
    match s.dialogs.last_mut() {
        Some(Dialog::FindVoices(f)) => &mut f.search,
        _ => unreachable!("the voice search is on top"),
    }
}

fn off_thread(tx: &Sender<Msg>, work: impl FnOnce() -> Msg + Send + 'static) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        crate::exec::wake();
    });
}

impl FindVoices {
    fn run(&mut self, text: String) {
        self.due = None;
        let words = text.trim().to_string();
        if self.last == words {
            return;
        }
        self.last = words.clone();
        LAST.with_borrow_mut(|l| *l = words.clone());
        self.search_no += 1;
        let no = self.search_no;
        if words.chars().count() < 2 {
            self.show = Show::Start;
            return;
        }
        if let Some(hits) = RESULTS.with_borrow(|r| r.get(&words).cloned()) {
            self.list(hits);
            return;
        }
        self.show = Show::Loading;
        off_thread(&self.tx, move || Msg::Found { no, words: words.clone(), result: hub::search(&words) });
    }

    fn list(&mut self, hits: Vec<hub::Hit>) {
        self.queue.clear();
        if hits.is_empty() {
            self.show = Show::Message(t("No AI voices found. Try other words.").to_string());
            return;
        }
        let mut repos: Vec<(String, String)> = Vec::new();
        for hit in &hits {
            let key = (hit.source.repo.clone(), hit.source.commit.clone());
            if !repos.contains(&key) {
                repos.push(key);
            }
        }
        self.show = Show::Results(hits);
        self.queue = repos.into();
        self.next_sizes();
    }

    fn next_sizes(&mut self) {
        while self.reading < PARALLEL {
            let Some((repo, commit)) = self.queue.pop_front() else { return };
            if SIZES.with_borrow(|s| s.contains_key(&repo)) {
                continue;
            }
            self.reading += 1;
            off_thread(&self.tx, move || Msg::Sizes { result: hub::sizes(&repo, &commit), repo });
        }
    }
}

/// Takes in the answers of the threads, and searches after typing. Gives true when it changed.
pub fn poll(s: &mut Ui) -> bool {
    let st = s.st.clone();
    let mut add = None;
    let mut note = None;
    let Some(f) = finder(s) else { return false };
    let mut dirty = false;
    if f.due.is_some_and(|d| Instant::now() >= d) {
        let w = f.search.text.clone();
        f.run(w);
        dirty = true;
    }
    while let Ok(msg) = f.rx.try_recv() {
        dirty = true;
        match msg {
            Msg::Found { no, words, result } => {
                if no != f.search_no {
                    continue;
                }
                match result {
                    Ok(hits) => {
                        RESULTS.with_borrow_mut(|r| r.insert(words, hits.clone()));
                        f.list(hits);
                    }
                    Err(e) => {
                        // So the same words can be tried again.
                        f.last.clear();
                        f.show = Show::Message(error_text(e).to_string());
                    }
                }
            }
            Msg::Sizes { repo, result } => {
                f.reading = f.reading.saturating_sub(1);
                let ok = result.is_ok();
                if let Ok(sizes) = result {
                    SIZES.with_borrow_mut(|s| s.insert(repo.clone(), sizes));
                }
                if f.adding.as_ref().is_some_and(|h| h.source.repo == repo) {
                    let hit = f.adding.take();
                    match (ok, hit.and_then(sized)) {
                        (_, Some(h)) => add = Some(h),
                        (false, None) => note = Some(t("That did not work. Try again.").to_string()),
                        _ => {}
                    }
                }
                f.next_sizes();
            }
        }
    }
    if let Some(n) = note {
        s.toast(n);
    }
    if let Some(hit) = add {
        let v = st.found_voice(&hit.source, &picture(&st, &hit.source.name));
        super::ai::offer_found(s, v);
    }
    dirty
}

/// Something is on its way: the window checks back soon.
pub fn busy(s: &Ui) -> bool {
    s.dialogs.iter().any(
        |d| matches!(d, Dialog::FindVoices(f) if f.due.is_some() || f.reading > 0 || matches!(f.show, Show::Loading)),
    )
}

/// The hit with its size, once its repo's sizes are known. None when it is gone or too big.
fn sized(mut hit: hub::Hit) -> Option<hub::Hit> {
    let mb = SIZES.with_borrow(|s| s.get(&hit.source.repo).map(|sizes| hub::mb(&hit.source, sizes)))??;
    if mb as u64 * 1_000_000 > ai::install::MAX_FOUND {
        return None;
    }
    hit.source.mb = mb;
    Some(hit)
}

/// Asks to download a hit, as soon as its size is known.
fn add(s: &mut Ui, hit: &hub::Hit) {
    if !ai::usable() {
        return;
    }
    match sized(hit.clone()) {
        Some(h) => {
            let st = s.st.clone();
            let v = st.found_voice(&h.source, &picture(&st, &h.source.name));
            super::ai::offer_found(s, v);
        }
        None => {
            let Some(f) = finder(s) else { return };
            if SIZES.with_borrow(|x| x.contains_key(&hit.source.repo)) {
                return;
            }
            f.adding = Some(hit.clone());
            let (repo, commit) = (hit.source.repo.clone(), hit.source.commit.clone());
            f.reading += 1;
            off_thread(&f.tx, move || Msg::Sizes { result: hub::sizes(&repo, &commit), repo });
        }
    }
}

/// A picture for a found voice: the one of a built-in AI voice of the same character, one its
/// name fits, or a robot.
fn picture(st: &St, name: &str) -> String {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let me = plain(name);
    let voices = st.voices.borrow();
    let builtin = voices.iter().find(|v| v.builtin && v.category == "ai" && me.contains(&plain(&v.name)));
    builtin.map_or_else(|| super::emoji::guess(name).unwrap_or("robot").to_string(), |v| v.icon.clone())
}

fn error_text(e: hub::Error) -> &'static str {
    match e {
        hub::Error::Offline => t("Could not reach Hugging Face. Are you online?"),
        hub::Error::TooMany => t("Too many searches. Wait a minute and try again."),
    }
}

pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal, f: &FindVoices, key: &str, size: (f32, f32)) -> El {
    let close = |s: &mut Ui| s.close_dialog();
    let field = text_input(&f.search, ty::BODY)
        .key("fv-search")
        .single_line()
        .label(t("Search Hugging Face").to_string())
        .placeholder(t("Search Hugging Face").to_string(), p.faint)
        .color(p.text)
        .grow(1.0)
        .on_edit(search_edit)
        .on_input_change(|s: &mut Ui, _tx: &mut Tx| {
            if let Some(f) = finder(s) {
                f.due = Some(Instant::now() + TYPING);
            }
        })
        .on_submit(|s: &mut Ui, _tx: &mut Tx| {
            if let Some(f) = finder(s) {
                let w = f.search.text.clone();
                f.run(w);
            }
        })
        // Escape empties the search first, a second one closes the dialog.
        .on_input_key(|s: &mut Ui, ev: &rune::KeyEvent, _tx: &mut Tx| {
            if !matches!(ev.key, rune::Key::Escape) {
                return false;
            }
            match finder(s) {
                Some(f) if !f.search.text.is_empty() => {
                    f.search.replace_text("");
                    f.due = Some(Instant::now());
                }
                _ => s.close_dialog(),
            }
            true
        });
    let usable = ai::usable();
    let body = match &f.show {
        Show::Start => col()
            .w_full()
            .grow(1.0)
            .gap(10.0)
            .center()
            .child(s.pics.view("robot", 80.0))
            .child(text(t("Find more AI voices").to_string()).font(ty::TITLE).color(p.text))
            .child(
                text(t("Type the name of a character, like Mario or Shrek.").to_string()).font(ty::BODY).color(p.dim),
            ),
        Show::Loading => col()
            .w_full()
            .grow(1.0)
            .gap(12.0)
            .center()
            .child(widgets::spinner(p, 32.0))
            .child(text(t("Searching Hugging Face…").to_string()).font(ty::BODY).color(p.dim)),
        Show::Message(m) => col()
            .w_full()
            .grow(1.0)
            .px(24.0)
            .center()
            .child(text(m.clone()).font(ty::BODY).color(p.dim).wrap().align(rune::Align::Center)),
        Show::Results(hits) => {
            let mut list = col().key("fv-list").role("list").w_full().gap(2.0);
            for (i, hit) in hits.iter().enumerate() {
                let owner = hit.source.repo.split('/').next().unwrap_or_default().to_string();
                let sizes = SIZES.with_borrow(|x| x.get(&hit.source.repo).map(|sz| hub::mb(&hit.source, sz)));
                let about = match sizes {
                    None => owner,
                    Some(Some(mb)) if mb as u64 * 1_000_000 <= ai::install::MAX_FOUND => {
                        format!("{owner}  ·  {mb}\u{a0}MB")
                    }
                    // Gone since the search, or too big.
                    Some(_) => continue,
                };
                let mut under = row().gap(10.0).center_y().child(text(about).font(ty::SMALL).color(p.dim).truncate());
                if hit.likes > 0 {
                    under = under.child(
                        row()
                            .gap(4.0)
                            .center_y()
                            .help(fill(t("{} people like this on Hugging Face"), &[&hit.likes.to_string()]))
                            .child(icons::line("heart", 12.0, p.danger))
                            .child(text(hit.likes.to_string()).font(ty::SMALL).color(p.dim)),
                    );
                }
                let repo = hit.source.repo.clone();
                let (h1, h2) = (hit.clone(), hit.clone());
                let pending = f
                    .adding
                    .as_ref()
                    .is_some_and(|a| a.source.file == hit.source.file && a.source.repo == hit.source.repo);
                let mut add_b = el()
                    .key(format!("fv-add-{i}"))
                    .role("button")
                    .label(t("Add this voice").to_string())
                    .help(t("Add this voice").to_string())
                    .size(34.0, 34.0)
                    .radius(17.0)
                    .center()
                    .child(if pending {
                        widgets::spinner(p, 16.0)
                    } else {
                        icons::line("plus", 16.0, rune::Color::WHITE)
                    });
                add_b = if usable {
                    widgets::glow(add_b.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p)), p, 0.5)
                        .on_press(move |s: &mut Ui| add(s, &h1))
                } else {
                    add_b.fill(p.well).disabled(true)
                };
                let mut r = row()
                    .key(format!("fv-hit-{i}"))
                    .role("listitem")
                    .label(hit.source.name.clone())
                    .focusable(usable)
                    .w_full()
                    .min_h(58.0)
                    .px(8.0)
                    .gap(10.0)
                    .center_y()
                    .radius(12.0)
                    .hover_fill(p.card)
                    .child(s.pics.view(&picture(&s.st, &hit.source.name), 40.0))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(
                                text(hit.source.name.clone())
                                    .font(ty::LABEL)
                                    .color(p.text)
                                    .truncate()
                                    .help(format!("{}\n{}/{}", hit.source.name, hit.source.repo, hit.source.file)),
                            )
                            .child(under),
                    )
                    .child(
                        widgets::icon_button(p, format!("fv-page-{i}"), "globe", t("Open on Hugging Face"))
                            .on_press_tx(move |_s: &mut Ui, tx: &mut Tx| {
                                let _ = tx.open_url(&hub::page(&repo));
                            }),
                    )
                    .child(add_b);
                if usable {
                    r = r.on_press(move |s: &mut Ui| add(s, &h2));
                }
                list = list.child(
                    r.transition(Transition::offset(0.0, 12.0).combined(Transition::opacity()))
                        .transition_motion(motion::GLIDE, motion::SNAP_EXIT)
                        .enter_delay((i as f32 * 0.03).min(0.3)),
                );
            }
            col()
                .key("fv-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(12.0)
                .child(list)
        }
    };
    let mut c = col().w_full().h((size.1 * 0.85).min(640.0)).px(16.0).pb(12.0).gap(8.0).child(
        row()
            .w_full()
            .h(42.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .radius(12.0)
            .fill(p.well)
            .border(1.0, p.accent.alpha(0.6))
            .child(icons::line("search", 16.0, p.faint))
            .child(field),
    );
    // Without a graphics card for them, nothing here would play.
    if !usable {
        c = c.child(
            text(t("AI voices need an NVIDIA or AMD graphics card, or Run on the processor in Settings.").to_string())
                .font(ty::SMALL)
                .color(p.warn)
                .wrap(),
        );
    }
    c = c.child(body).child(
        text(t("Voices people made and shared on Hugging Face. Some sound great, some do not.").to_string())
            .font(ty::SMALL)
            .color(p.faint)
            .wrap()
            .align(rune::Align::Center)
            .w_full(),
    );
    widgets::dialog_frame(
        p,
        key,
        540.0,
        size.1 * 0.92,
        true,
        col().w_full().child(widgets::dialog_title(p, t("Find AI voices"), close)).child(c),
        close,
    )
}
