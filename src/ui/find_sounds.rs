//! Finds sounds on MyInstants and adds them with one click. Before a search it shows the popular
//! ones. Listening plays them in the headphones only. The work runs on threads; their answers
//! come back through a channel that `poll` empties.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rune::{Color, Cx, El, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text, text_input};

use super::theme::{Pal, motion, ty};
use super::widgets::{self, At, Item};
use super::{Ui, icons};
use crate::i18n::{fill, t};
use crate::soundboard::online::{self, Found, Stats};
use crate::soundboard::{RATE, SoundData, decode_bytes, level};
use crate::state::St;

/// A downloaded sound: the file to keep and the audio to play.
type Audio = Arc<(Vec<u8>, Arc<SoundData>)>;

/// MyInstants shows 36 sounds a page. A page with fewer than this was the last one.
const FULL_PAGE: usize = 20;
/// Sounds load ahead, so they play at once: the top of the list, what scrolls into sight and the
/// one under the pointer, six at a time.
const AHEAD: usize = 10;
const PARALLEL: usize = 6;
/// The likes and views of each sound are on a page of their own: eight are read at a time.
const NUMBERS_PARALLEL: usize = 8;
/// How much audio stays in memory.
const KEEP_BYTES: usize = 100 << 20;
/// The pause after typing before it searches.
const TYPING: Duration = Duration::from_millis(250);

/// The ways to sort, with their names in the config.
const SORTS: [(&str, &str); 5] = [
    ("suggested", "Suggested"),
    ("views", "Most views"),
    ("likes", "Most likes"),
    ("newest", "Newest"),
    ("az", "A to Z"),
];

/// Answers from the threads.
enum Msg {
    Searched { no: u32, query: String, page: u32, result: Result<Vec<Found>, online::Error> },
    Stats { url: String, round: u32, result: Result<Stats, online::Error> },
    Audio { url: String, result: Result<Audio, online::Error> },
    Heard(Result<String, String>),
}

/// What waits for a download.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Listen(u32),
    Add,
}

enum Show {
    Loading,
    Results,
    Message(String),
}

pub struct Finder {
    pub query: TextEdit,
    /// When to search after typing.
    due: Option<Instant>,
    last: Option<String>,
    /// Counts searches, so an answer that comes late is dropped.
    search_no: u32,
    /// Found sounds by search words. The popular ones are under "".
    results: HashMap<String, Vec<Found>>,
    /// The search words of the list shown, "" for the popular sounds.
    shown: String,
    show: Show,
    heading: String,
    /// Where each page starts in the list shown. Each page stays a block of its own, sorted in
    /// itself: a sorted list that took in new sounds jumped around.
    blocks: Vec<usize>,
    /// Pages read for each search, and whether MyInstants has more.
    pages: HashMap<String, (u32, bool)>,
    loading_more: bool,
    stats: HashMap<String, Stats>,
    /// Sounds downloaded lately, by file, the last one used at the back.
    audio: VecDeque<(String, Audio)>,
    /// Downloads on their way, with what waits for them.
    pending: HashMap<String, Vec<Want>>,
    ahead: VecDeque<Found>,
    loading: usize,
    /// A new list starts a new round: what still loads for the old one takes no place from it.
    round: u32,
    numbers: VecDeque<Found>,
    reading: usize,
    /// The sound you hear, its listen number, and when it ends.
    playing: Option<(String, u32, Instant)>,
    listen_no: u32,
    added: HashSet<String>,
    sort: usize,
    /// Listening to you for a spoken search, and turning it into words.
    dictating: bool,
    transcribing: bool,
    opened: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for Finder {
    fn default() -> Self {
        let (tx, rx) = channel();
        Finder {
            query: TextEdit::new(""),
            due: None,
            last: None,
            search_no: 0,
            results: HashMap::new(),
            shown: String::new(),
            show: Show::Loading,
            heading: String::new(),
            blocks: vec![0],
            pages: HashMap::new(),
            loading_more: false,
            stats: HashMap::new(),
            audio: VecDeque::new(),
            pending: HashMap::new(),
            ahead: VecDeque::new(),
            loading: 0,
            round: 0,
            numbers: VecDeque::new(),
            reading: 0,
            playing: None,
            listen_no: 0,
            added: HashSet::new(),
            sort: 0,
            dictating: false,
            transcribing: false,
            opened: false,
            tx,
            rx,
        }
    }
}

/// Runs `work` on a thread and sends its answer back, waking the window.
fn off_thread(tx: &Sender<Msg>, work: impl FnOnce() -> Msg + Send + 'static) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        crate::exec::wake();
    });
}

impl Finder {
    /// Something is on its way: the window checks back soon.
    pub fn busy(&self) -> bool {
        self.due.is_some()
            || self.playing.is_some()
            || !self.pending.is_empty()
            || self.reading > 0
            || self.loading_more
            || self.dictating
            || self.transcribing
            || matches!(self.show, Show::Loading) && self.opened
    }

    /// The panel opened: the popular sounds load the first time, not when the app starts.
    pub fn opened(&mut self, st: &St) {
        if !self.opened {
            self.opened = true;
            self.sort = SORTS.iter().position(|(id, _)| *id == st.config.borrow().sound_sort).unwrap_or(0);
        }
        self.query.focused = true;
        let q = self.query.text.clone();
        self.search(q);
    }

    /// Searches for these words, as if typed.
    pub fn search_for(&mut self, st: &St, words: &str) {
        self.query.replace_text(words);
        self.opened(st);
    }

    fn search(&mut self, text: String) {
        self.due = None;
        let query = text.trim().to_string();
        if self.last.as_deref() == Some(query.as_str()) {
            return;
        }
        self.last = Some(query.clone());
        self.search_no += 1;
        let no = self.search_no;
        // Without a search: the popular sounds.
        let query = if query.chars().count() < 2 { String::new() } else { query };
        if let Some(found) = self.results.get(&query).cloned() {
            self.list(&query, found);
            return;
        }
        self.loading_more = false;
        self.show = Show::Loading;
        let q = query.clone();
        off_thread(&self.tx, move || {
            let result = if q.is_empty() { online::popular(1) } else { online::search(&q, 1) };
            Msg::Searched { no, query: q, page: 1, result }
        });
    }

    fn stop_listen(&mut self, st: &St) {
        self.listen_no += 1;
        if self.playing.take().is_some() {
            st.stop_preview();
        }
    }

    /// Shows a new list.
    fn list(&mut self, query: &str, found: Vec<Found>) {
        self.playing = None;
        self.shown = query.to_string();
        self.loading_more = false;
        self.blocks = vec![0];
        if found.is_empty() {
            self.heading.clear();
            self.show = Show::Message(t("No sounds found. Try other words.").to_string());
            return;
        }
        self.heading = if query.is_empty() {
            t("Popular on MyInstants").to_string()
        } else {
            fill(t("{} sounds"), &[&found.len().to_string()])
        };
        self.show = Show::Results;
        // The sounds at the top load ahead, the first one first.
        self.ahead.clear();
        self.round += 1;
        self.loading = 0;
        let rows = self.rows();
        for f in rows.iter().take(AHEAD).rev() {
            self.load_ahead(f.clone());
        }
        self.numbers = rows.into_iter().filter(|f| !self.stats.contains_key(&f.url)).collect();
        self.reading = 0;
        self.next_stats();
    }

    /// The rows of the list shown, sorted: each page a block, sorted in itself.
    fn rows(&self) -> Vec<Found> {
        let Some(all) = self.results.get(&self.shown) else { return Vec::new() };
        let mut v: Vec<(usize, &Found)> = all.iter().enumerate().collect();
        let block = |i: usize| self.blocks.iter().rev().find(|start| **start <= i).copied().unwrap_or(0);
        let stats = &self.stats;
        let sort = SORTS[self.sort].0;
        v.sort_by(|(ia, fa), (ib, fb)| {
            use std::cmp::Ordering::Equal;
            let most = |of: fn(&Stats) -> u32| stats.get(&fb.url).map(of).cmp(&stats.get(&fa.url).map(of));
            let by = match sort {
                "views" => most(|s| s.views),
                "likes" => most(|s| s.likes),
                "newest" => fb.id.cmp(&fa.id),
                "az" => fa.title.to_lowercase().cmp(&fb.title.to_lowercase()),
                _ => Equal,
            };
            block(*ia).cmp(&block(*ib)).then(by).then(ia.cmp(ib))
        });
        v.into_iter().map(|(_, f)| f.clone()).collect()
    }

    /// Reads the next page of the list shown and puts its sounds at the end.
    fn load_more(&mut self) {
        let query = self.shown.clone();
        let Some((page, true)) = self.pages.get(&query).copied() else { return };
        if self.loading_more {
            return;
        }
        self.loading_more = true;
        let no = self.search_no;
        off_thread(&self.tx, move || {
            let result = if query.is_empty() { online::popular(page + 1) } else { online::search(&query, page + 1) };
            Msg::Searched { no, query, page: page + 1, result }
        });
    }

    fn next_stats(&mut self) {
        while self.reading < NUMBERS_PARALLEL {
            let Some(found) = self.numbers.pop_front() else { return };
            if self.stats.contains_key(&found.url) {
                continue;
            }
            self.reading += 1;
            let round = self.round;
            off_thread(&self.tx, move || Msg::Stats { url: found.url.clone(), round, result: online::stats(&found) });
        }
    }

    fn has(&self, url: &str) -> bool {
        self.audio.iter().any(|(u, _)| u == url)
    }

    fn cached(&mut self, url: &str) -> Option<Audio> {
        let at = self.audio.iter().position(|(u, _)| u == url)?;
        let item = self.audio.remove(at)?;
        let found = item.1.clone();
        self.audio.push_back(item);
        Some(found)
    }

    fn keep(&mut self, url: &str, a: Audio) {
        self.audio.retain(|(u, _)| u != url);
        self.audio.push_back((url.to_string(), a));
        let size = |a: &Audio| a.0.len() + a.1.frames.len() * std::mem::size_of::<[f32; 2]>();
        let mut total: usize = self.audio.iter().map(|(_, a)| size(a)).sum();
        while total > KEEP_BYTES && self.audio.len() > 1 {
            if let Some((_, gone)) = self.audio.pop_front() {
                total -= size(&gone);
            }
        }
    }

    /// Downloads a sound, unless it is on its way. `want` runs when it is here.
    fn fetch(&mut self, f: &Found, want: Option<Want>) {
        if let Some(w) = self.pending.get_mut(&f.url) {
            w.extend(want);
            return;
        }
        self.pending.insert(f.url.clone(), want.into_iter().collect());
        let found = f.clone();
        off_thread(&self.tx, move || {
            let result = (|| {
                let bytes = online::download(&found)?;
                let data = level(decode_bytes(bytes.clone(), &found.ext).map_err(|_| online::Error::Failed)?);
                Ok::<_, online::Error>(Arc::new((bytes, Arc::new(data))))
            })();
            Msg::Audio { url: found.url.clone(), result }
        });
    }

    fn load_ahead(&mut self, f: Found) {
        if self.has(&f.url) || self.pending.contains_key(&f.url) {
            return;
        }
        self.ahead.retain(|x| x.url != f.url);
        self.ahead.push_front(f);
        self.ahead.truncate(30);
        self.next_ahead();
    }

    fn next_ahead(&mut self) {
        while self.loading < PARALLEL {
            let Some(f) = self.ahead.pop_front() else { return };
            if self.has(&f.url) || self.pending.contains_key(&f.url) {
                continue;
            }
            self.loading += 1;
            self.fetch(&f, None);
        }
    }

    fn listen(&mut self, st: &St, f: &Found) {
        let was = self.playing.as_ref().map(|(u, ..)| u.clone());
        self.stop_listen(st);
        if was.as_deref() == Some(f.url.as_str()) {
            return;
        }
        let no = self.listen_no;
        match self.cached(&f.url) {
            Some(a) => self.play(st, &f.url, no, a),
            None => {
                self.playing = Some((f.url.clone(), no, Instant::now() + Duration::from_secs(60)));
                self.fetch(f, Some(Want::Listen(no)));
            }
        }
    }

    fn play(&mut self, st: &St, url: &str, no: u32, a: Audio) {
        st.preview(a.1.clone(), st.config.borrow().find_volume);
        let secs = a.1.frames.len() as f32 / RATE as f32;
        self.playing = Some((url.to_string(), no, Instant::now() + Duration::from_secs_f32(secs + 0.2)));
    }

    fn add(&mut self, st: &St, f: &Found, notes: &mut Vec<String>) {
        if self.added.contains(&f.url) {
            return;
        }
        match self.cached(&f.url) {
            Some(a) => {
                let icon = picture(&f.title, self.stats.get(&f.url)).unwrap_or("loudspeaker");
                match st.add_found(&f.title, &f.ext, &a.0, icon, &f.url) {
                    Ok(()) => {
                        self.added.insert(f.url.clone());
                        notes.push(fill(t("{} is on your soundboard now"), &[&f.title]));
                    }
                    Err(e) => {
                        log::warn!("could not add {}: {e}", f.title);
                        notes.push(fill(t("Could not add {}"), &[&f.title]));
                    }
                }
            }
            None => self.fetch(f, Some(Want::Add)),
        }
    }

    fn found(&self, url: &str) -> Option<Found> {
        self.results.values().flatten().find(|f| f.url == url).cloned()
    }

    /// Takes in the answers of the threads, the search after typing, and the end of a preview.
    /// Gives true when the panel needs to show anew.
    pub fn poll(&mut self, st: &St) -> bool {
        let mut dirty = false;
        let mut notes = Vec::new();
        if self.due.is_some_and(|d| Instant::now() >= d) {
            let q = self.query.text.clone();
            self.search(q);
            dirty = true;
        }
        if let Some((_, _, until)) = &self.playing
            && Instant::now() >= *until
        {
            self.playing = None;
            dirty = true;
        }
        // Listening for a spoken search ended by itself.
        if self.dictating && !st.is_listening() {
            self.hear(st);
            dirty = true;
        }
        while let Ok(msg) = self.rx.try_recv() {
            dirty = true;
            match msg {
                Msg::Searched { no, query, page, result } => {
                    if no != self.search_no {
                        continue;
                    }
                    match (page, result) {
                        (1, Ok(found)) => {
                            self.pages.insert(query.clone(), (1, found.len() >= FULL_PAGE));
                            self.results.insert(query.clone(), found.clone());
                            self.list(&query, found);
                        }
                        (1, Err(e)) => {
                            // So the same words can be tried again.
                            self.last = None;
                            self.show = Show::Message(error_text(e).to_string());
                        }
                        (_, Ok(found)) => {
                            self.loading_more = false;
                            let full = found.len() >= FULL_PAGE;
                            let all = self.results.entry(query.clone()).or_default();
                            let new: Vec<Found> =
                                found.into_iter().filter(|f| !all.iter().any(|a| a.url == f.url)).collect();
                            let start = all.len();
                            all.extend(new.iter().cloned());
                            let total = all.len();
                            self.pages.insert(query.clone(), (page, full && !new.is_empty()));
                            self.blocks.push(start);
                            if !query.is_empty() {
                                self.heading = fill(t("{} sounds"), &[&total.to_string()]);
                            }
                            self.numbers.extend(new);
                            self.next_stats();
                        }
                        (_, Err(e)) => {
                            self.loading_more = false;
                            notes.push(error_text(e).to_string());
                        }
                    }
                }
                Msg::Stats { url, round, result } => {
                    if let Ok(s) = &result {
                        self.stats.insert(url, s.clone());
                    }
                    if round != self.round {
                        continue;
                    }
                    self.reading = self.reading.saturating_sub(1);
                    if matches!(result, Err(online::Error::TooMany)) {
                        self.numbers.clear();
                    }
                    self.next_stats();
                }
                Msg::Audio { url, result } => {
                    let wants = self.pending.remove(&url).unwrap_or_default();
                    self.loading = self.loading.saturating_sub(1);
                    match result {
                        Ok(a) => {
                            self.keep(&url, a.clone());
                            for w in wants {
                                match w {
                                    Want::Listen(no) if no == self.listen_no => self.play(st, &url, no, a.clone()),
                                    Want::Add => {
                                        if let Some(f) = self.found(&url) {
                                            self.add(st, &f, &mut notes);
                                        }
                                    }
                                    Want::Listen(_) => {}
                                }
                            }
                        }
                        Err(e) => {
                            if matches!(e, online::Error::TooMany) {
                                self.ahead.clear();
                            }
                            if self.playing.as_ref().is_some_and(|(u, ..)| *u == url) {
                                self.playing = None;
                            }
                            if !wants.is_empty() {
                                notes.push(error_text(e).to_string());
                            }
                        }
                    }
                    self.next_ahead();
                }
                Msg::Heard(r) => {
                    self.transcribing = false;
                    match r {
                        Ok(text) if !text.is_empty() => {
                            let clean =
                                text.trim_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace()).to_string();
                            self.query.replace_text(clean.clone());
                            self.search(clean);
                        }
                        Ok(_) => notes.push(t("Nothing heard. Try again.").to_string()),
                        Err(e) => {
                            log::warn!("dictate: {e}");
                            notes.push(t("Speech recognition did not work. Are you online?").to_string());
                        }
                    }
                }
            }
        }
        for n in notes {
            st.notify(crate::state::Change::Notice(n));
        }
        dirty
    }

    /// Starts listening for a spoken search, or stops and searches what was said.
    fn dictate(&mut self, st: &St) {
        if self.dictating {
            self.hear(st);
            return;
        }
        if st.is_listening() || self.transcribing {
            return;
        }
        self.dictating = true;
        st.listen();
    }

    fn hear(&mut self, st: &St) {
        self.dictating = false;
        let Some((heard, rate)) = st.stop_listening() else { return };
        self.transcribing = true;
        let expect = st.names_to_hear(false);
        off_thread(&self.tx, move || {
            let text = crate::speech::download()
                .and_then(|()| crate::speech::transcribe(&crate::speech::resample(&heard, rate), None, &expect))
                .map(|heard| match heard.len() {
                    2.. => match online::first_found(&heard) {
                        Ok(Some((words, _))) => words,
                        _ => heard[0].clone(),
                    },
                    _ => heard.into_iter().next().unwrap_or_default(),
                });
            Msg::Heard(text.map_err(|e| format!("{e:#}")))
        });
    }
}

/// The panel on the right of the soundboard.
pub fn panel(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal) -> El {
    let f = &s.sounds.find;
    let field = text_input(&f.query, ty::BODY)
        .key("find-field")
        .single_line()
        .label(t("Search MyInstants").to_string())
        .placeholder(t("Search MyInstants").to_string(), p.faint)
        .color(p.text)
        .grow(1.0)
        .min_w(0.0)
        .on_edit(|s: &mut Ui| &mut s.sounds.find.query)
        // Searches while typing, after a short pause. Enter searches at once.
        .on_input_change(|s: &mut Ui, _tx: &mut Tx| s.sounds.find.due = Some(Instant::now() + TYPING))
        .on_submit(|s: &mut Ui, _tx: &mut Tx| {
            let q = s.sounds.find.query.text.clone();
            s.sounds.find.last = None;
            s.sounds.find.search(q);
        })
        // Escape empties the search, a second one closes the panel.
        .on_input_key(|s: &mut Ui, ev: &rune::KeyEvent, _tx: &mut Tx| {
            if !matches!(ev.key, rune::Key::Escape) {
                return false;
            }
            if s.sounds.find.query.text.is_empty() {
                s.sounds.find_open = false;
                let st = s.st.clone();
                s.sounds.find.stop_listen(&st);
            } else {
                s.sounds.find.query.replace_text("");
                s.sounds.find.due = Some(Instant::now());
            }
            true
        });
    let listening = f.dictating;
    let dictate = el()
        .key("find-dictate")
        .role("button")
        .label(if listening { t("Stop and search") } else { t("Say what to search") }.to_string())
        .help(if listening { t("Stop and search") } else { t("Say what to search") }.to_string())
        .size(40.0, 40.0)
        .radius(20.0)
        .center()
        .fill(if listening { p.danger.alpha(0.2) } else { p.card })
        .border(1.0, if listening { p.danger.alpha(0.6) } else { p.line })
        .hover_fill(p.card_hover)
        .press_scale(0.92)
        .child(if f.transcribing {
            widgets::spinner(p, 18.0)
        } else {
            icons::line("mic", 16.0, if listening { p.danger } else { p.dim })
        })
        .on_press(|s: &mut Ui| {
            let st = s.st.clone();
            s.sounds.find.dictate(&st);
        });
    let top = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .h(42.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .radius(14.0)
                .fill(p.well)
                .border(1.0, if f.query.focused { p.accent.alpha(0.7) } else { p.line })
                .child(icons::line("search", 16.0, p.faint))
                .child(field),
        )
        .child(dictate);
    let sort_name = t(SORTS[f.sort].1);
    let bar = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text(f.heading.clone()).font(ty::HEADING).color(p.text).grow(1.0).truncate())
        .child(widgets::dropdown(p, "find-sort", sort_name).help(t("Sort").to_string()).on_press(|s: &mut Ui| {
            let cur = s.sounds.find.sort;
            let items = SORTS
                .iter()
                .enumerate()
                .map(|(i, (_, name))| {
                    Item::new("check", t(name), move |s, _| {
                        s.sounds.find.sort = i;
                        s.st.config.borrow_mut().sound_sort = SORTS[i].0.into();
                        s.st.save_later();
                    })
                    .checked(i == cur)
                })
                .collect();
            widgets::open_menu(s, At::Below("find-sort".into()), items);
        }));
    let body = match &f.show {
        Show::Loading => col()
            .w_full()
            .grow(1.0)
            .gap(12.0)
            .center()
            .child(widgets::spinner(p, 32.0))
            .child(text(t("Searching MyInstants…").to_string()).font(ty::BODY).color(p.dim)),
        Show::Message(m) => col()
            .w_full()
            .grow(1.0)
            .px(24.0)
            .center()
            .child(text(m.clone()).font(ty::BODY).color(p.dim).wrap().align(rune::Align::Center)),
        Show::Results => {
            let mut list = col().key("find-list").role("list").w_full().gap(2.0);
            for (i, found) in f.rows().into_iter().enumerate() {
                list = list.child(row_view(s, p, &found).enter_delay((i as f32 * 0.03).min(0.3)));
            }
            let more = f.pages.get(&f.shown).is_some_and(|(_, more)| *more);
            if more {
                list = list.child(
                    el().key("find-more").w_full().h(48.0).center().child(widgets::spinner(p, 22.0)).on_visible(
                        |s: &mut Ui, shown: bool, _tx: &mut Tx| {
                            if shown {
                                s.sounds.find.load_more();
                            }
                        },
                    ),
                );
            }
            col()
                .key("find-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(12.0)
                .child(list)
        }
    };
    let volume = super::soundboard::volume_slider(
        s,
        p,
        "find-volume",
        s.st.config.borrow().find_volume,
        1.0,
        |s: &mut Ui, v: f32| s.st.set_find_volume(v),
    )
    .help(t("Volume of the sounds here").to_string());
    col()
        .key("find-panel")
        .w(350.0)
        .h_full()
        .mr(12.0)
        .mb(12.0)
        .padding(12.0)
        .gap(10.0)
        .radius(22.0)
        .fill(p.panel)
        .border(1.0, p.line)
        .clip_rounded(22.0)
        .child(top)
        .child(bar)
        .child(body)
        .child(volume)
        .child(text(t("Sounds from MyInstants").to_string()).font(ty::SMALL).color(p.faint).self_center())
        .transition(Transition::offset(40.0, 0.0).combined(Transition::opacity()))
        .transition_motion(motion::POP, motion::SNAP_EXIT)
}

/// One found sound: listen, its name and numbers, and add.
fn row_view(s: &Ui, p: &Pal, found: &Found) -> El {
    let f = &s.sounds.find;
    let playing = f.playing.as_ref().is_some_and(|(u, ..)| *u == found.url);
    let waiting = f.pending.get(&found.url).is_some_and(|w| w.iter().any(|x| matches!(x, Want::Listen(_))));
    let adding = f.pending.get(&found.url).is_some_and(|w| w.contains(&Want::Add));
    let added = f.added.contains(&found.url) || s.st.sound_from(&found.url).is_some();
    let stats = f.stats.get(&found.url);
    let key = format!("found-{}", found.url);
    let mut numbers = row().gap(12.0).center_y();
    match stats {
        Some(st) => {
            numbers = numbers
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .help(fill(t("{} people like this on MyInstants"), &[&st.likes.to_string()]))
                        .child(icons::line("heart", 12.0, p.danger))
                        .child(text(short_count(st.likes)).font(ty::SMALL).color(p.dim)),
                )
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .help(fill(t("{} views on MyInstants"), &[&st.views.to_string()]))
                        .child(icons::line("eye", 12.0, p.faint))
                        .child(text(short_count(st.views)).font(ty::SMALL).color(p.dim)),
                );
        }
        None => numbers = numbers.child(el().w(80.0).h(10.0).radius(5.0).fill(p.well)),
    }
    let (f1, f2, f3, f4) = (found.clone(), found.clone(), found.clone(), found.clone());
    let play = el()
        .key("play")
        .role("button")
        .label(t("Listen").to_string())
        .help(t("Listen").to_string())
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .hover_fill(p.card_hover)
        .child(if waiting {
            widgets::spinner(p, 16.0)
        } else {
            icons::line(if playing { "square" } else { "play" }, 15.0, if playing { p.accent_text } else { p.text })
        })
        .on_press(move |s: &mut Ui| {
            let st = s.st.clone();
            s.sounds.find.listen(&st, &f1);
        });
    let add = el()
        .key("add")
        .role("button")
        .label(if added { t("Added") } else { t("Add to soundboard") }.to_string())
        .help(if added { t("Added") } else { t("Add to soundboard") }.to_string())
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .press_scale(0.9)
        .child(if adding {
            widgets::spinner(p, 16.0)
        } else {
            icons::line(if added { "check" } else { "download" }, 15.0, Color::WHITE)
        });
    let add = if added {
        add.fill(p.good.alpha(0.6))
    } else {
        widgets::glow(add.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p)), p, 0.5).on_press(
            move |s: &mut Ui| {
                let st = s.st.clone();
                let mut notes = Vec::new();
                s.sounds.find.add(&st, &f2, &mut notes);
                for n in notes {
                    s.toast(n);
                }
            },
        )
    };
    row()
        .key(key)
        .role("listitem")
        .label(found.title.clone())
        .focusable(true)
        .w_full()
        .min_h(54.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(12.0)
        .hover_fill(p.card)
        .fill(if playing { p.accent.alpha(0.1) } else { Color::TRANSPARENT })
        .child(play)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(found.title.clone())
                        .font(ty::LABEL)
                        .color(p.text)
                        .truncate()
                        .help_when_truncated(found.title.clone()),
                )
                .child(numbers),
        )
        .child(add)
        // A click on the row listens, Enter too.
        .on_press(move |s: &mut Ui| {
            let st = s.st.clone();
            s.sounds.find.listen(&st, &f3);
        })
        // What shows loads ahead.
        .on_visible(move |s: &mut Ui, shown: bool, _tx: &mut Tx| {
            if shown {
                s.sounds.find.load_ahead(f4.clone());
            }
        })
        .transition(Transition::offset(0.0, 12.0).combined(Transition::opacity()))
        .transition_motion(motion::GLIDE, motion::SNAP_EXIT)
}

fn short_count(n: u32) -> String {
    crate::i18n::decimals(short_count_en(n))
}

fn short_count_en(n: u32) -> String {
    let short = |v: f64, unit: &str| {
        let text = if v < 10.0 { format!("{v:.1}") } else { format!("{}", v.floor()) };
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => short((n / 100) as f64 / 10.0, "K"),
        _ => short((n / 100_000) as f64 / 10.0, "M"),
    }
}

fn error_text(e: online::Error) -> &'static str {
    match e {
        online::Error::Offline => t("Could not reach the sound search. Are you online?"),
        online::Error::TooMany => t("Too many searches. Wait a minute and try again."),
        online::Error::Failed => t("That did not work. Try again."),
    }
}

/// A picture for a sound found online: by its name, else what its page says about it.
pub fn picture(title: &str, stats: Option<&Stats>) -> Option<&'static str> {
    super::emoji::guess(title).or_else(|| {
        let stats = stats?;
        super::emoji::guess(&stats.about).or(match stats.category.as_str() {
            "anime & manga" => Some("fish-cake-with-swirl"),
            "games" => Some("video-game"),
            "memes" => Some("joy"),
            "movies" => Some("clapper-board"),
            "music" => Some("musical-note"),
            "politics" => Some("classical-building"),
            "pranks" => Some("clown"),
            "reactions" => Some("astonished-face"),
            "sports" => Some("soccer-ball"),
            "television" => Some("television"),
            "tiktok trends" => Some("mobile-phone"),
            "viral" => Some("fire"),
            "whatsapp audios" => Some("speech-balloon"),
            _ => None,
        })
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_get_short() {
        let short = super::short_count_en;
        assert_eq!(short(0), "0");
        assert_eq!(short(950), "950");
        assert_eq!(short(1000), "1K");
        assert_eq!(short(3276), "3.2K");
        assert_eq!(short(12_345), "12K");
        assert_eq!(short(999_999), "999K");
        assert_eq!(short(1_250_000), "1.2M");
    }
}
