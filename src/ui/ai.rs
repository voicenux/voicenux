//! The one click for AI voices: a dialog that says what the voice needs, downloads it with its
//! progress and turns the voice on. The engine comes along the first time. The download goes on
//! when the dialog closes: then a small pill in the bottom bar shows it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use rune::{Color, Cx, El, col, el, row, text};

use super::dialogs::Dialog;
use super::theme::{Pal, ty};
use super::widgets::{self, Kind};
use super::{Ui, icons};
use crate::ai::{self, install};
use crate::i18n::{fill, t, t_dyn};
use crate::state::Change;
use crate::voice::Voice;

/// The download dialog of a voice.
pub struct Offer {
    pub voice: Voice,
    /// A voice found online: saved when the download starts, with the height picked.
    pub new: bool,
    /// One of `ai::HEIGHTS`, from 1.
    pub height: usize,
    /// How the last try ended, when it did not work.
    pub failed: Option<String>,
}

/// What the download thread says.
enum Step {
    /// A step of the engine, counted from 1, with its bytes done and in all.
    Engine(usize, u64, u64),
    Voice(f32),
    Done,
    Stopped,
    Failed(String),
    NoVoice,
}

/// The download that runs. One at a time.
struct Download {
    id: String,
    name: String,
    icon: String,
    voice: Voice,
    model: &'static ai::Model,
    fraction: f64,
    what: String,
    detail: String,
    /// Stop was pressed, and the parts are being cleared away.
    stopping: bool,
    /// A voice found online, saved when the download started.
    fresh: bool,
    /// The bytes of each part: the steps of the engine when it is needed, then the voice.
    parts: Vec<u64>,
    meter: Meter,
    rx: Receiver<Step>,
}

thread_local! {
    static RUNNING: RefCell<Option<Download>> = const { RefCell::new(None) };
}

/// A download runs: the window checks back often.
pub fn busy() -> bool {
    RUNNING.with_borrow(|r| r.is_some())
}

fn running_id() -> Option<String> {
    RUNNING.with_borrow(|r| r.as_ref().map(|d| d.id.clone()))
}

/// Shown when a voice found online is none.
fn no_voice() -> &'static str {
    t("There is no voice in this download that Voicenux can play.")
}

fn step_text(n: usize) -> &'static str {
    match n {
        1 => t("Getting the installer…"),
        2 => t("Getting Python…"),
        3 => t("Getting PyTorch. This is the big part…"),
        4 => t("Getting the voice converter…"),
        _ => t("Getting the speech models…"),
    }
}

/// What the AI does right now, for the voice panel. Empty when there is nothing to say.
pub fn status_text(model: &ai::Model) -> String {
    use ai::bridge::Status;
    if !ai::usable() {
        return t("AI voices need an NVIDIA or AMD graphics card, or Run on the processor in Settings.").into();
    }
    if !ai::ready(model) {
        return t("Not downloaded yet. Pick the voice to get it.").into();
    }
    match ai::bridge::status() {
        Status::Starting => t("Starting the AI…").into(),
        Status::Loading(name) => fill(t("Loading {}…"), &[&t_dyn(name)]),
        Status::Running(ms) if ai::on_cpu() => {
            fill(t("The AI runs on your processor. It adds about {} of delay."), &[&seconds(ms)])
        }
        Status::Running(ms) => {
            fill(t("The AI runs on your graphics card. It adds about {} of delay."), &[&seconds(ms)])
        }
        Status::Failed(e) => fill(t("The AI did not work: {}"), &[&e]),
        Status::Off | Status::Missing => String::new(),
    }
}

/// Turns bytes done into "37 % · 1.2 GB of 3.4 GB · about 2 min left". The time left comes from
/// the speed of the last seconds.
#[derive(Default)]
struct Meter {
    seen: VecDeque<(Instant, u64)>,
}

impl Meter {
    fn text(&mut self, done: u64, all: u64) -> String {
        let now = Instant::now();
        self.seen.push_back((now, done));
        while self.seen.len() > 2 && now - self.seen[0].0 > Duration::from_secs(10) {
            self.seen.pop_front();
        }
        // Never 100 % before it is really done.
        let percent = (done as f64 * 100.0 / all.max(1) as f64).floor().min(99.0);
        let mut parts = vec![format!("{percent} %"), fill(t("{} of {}"), &[&size(done), &size(all)])];
        let (then, from) = self.seen[0];
        let (secs, got) = ((now - then).as_secs_f64(), done.saturating_sub(from));
        if secs >= 2.0 && got > 0 {
            parts.push(time_left(all.saturating_sub(done) as f64 * secs / got as f64));
        }
        parts.join("  ·  ")
    }
}

/// "850 MB" or "3.4 GB", with a comma where the language writes one.
pub fn size(bytes: u64) -> String {
    let text = if bytes < 1_000_000_000 {
        format!("{} MB", bytes / 1_000_000)
    } else {
        format!("{:.1} GB", bytes as f64 / 1e9)
    };
    crate::i18n::decimals(text)
}

/// "about 40 s left" or "about 3 min left", rounded up.
fn time_left(secs: f64) -> String {
    if secs < 60.0 {
        fill(t("about {} s left"), &[&((secs / 5.0).ceil().max(1.0) as u32 * 5).to_string()])
    } else {
        fill(t("about {} min left"), &[&((secs / 60.0).ceil() as u32).to_string()])
    }
}

/// "0.2 s", with a comma where the language writes one.
fn seconds(ms: u32) -> String {
    crate::i18n::decimals(format!("{:.1} s", ms as f32 / 1000.0))
}

fn dialog_open(s: &Ui) -> bool {
    s.dialogs.iter().any(|d| matches!(d, Dialog::Ai(_)))
}

/// Asks to download what the AI voice `id` needs, then turns it on. While a download runs, it
/// shows that one: one at a time.
pub fn offer(s: &mut Ui, id: &str) {
    let busy = RUNNING.with_borrow(|r| r.as_ref().map(|d| (d.stopping, d.voice.clone())));
    if busy.as_ref().is_some_and(|(stopping, _)| *stopping) || dialog_open(s) {
        return;
    }
    let Some(v) = busy.map(|(_, v)| v).or_else(|| s.st.voice(id)) else { return };
    s.open_dialog(Dialog::Ai(Offer { voice: v, new: false, height: 2, failed: None }));
}

/// Asks to add a voice found online, with how high it is, and downloads it. It is saved when the
/// download starts, so Cancel leaves nothing behind. While a download runs, it shows that one.
pub fn offer_found(s: &mut Ui, v: Voice) {
    match running_id() {
        Some(id) => offer(s, &id),
        None => {
            if !dialog_open(s) {
                s.open_dialog(Dialog::Ai(Offer { voice: v, new: true, height: 2, failed: None }));
            }
        }
    }
}

/// Starts the download of the voice in the dialog on top.
fn start(s: &mut Ui) {
    if busy() {
        return;
    }
    let Some(Dialog::Ai(o)) = s.dialogs.last_mut() else { return };
    let Some(model) = ai::model_of(&o.voice.block_values()) else { return };
    o.failed = None;
    // Saved now, with the pitch picked. A second try keeps it.
    let mut voice = o.voice.clone();
    let fresh = o.new;
    if o.new {
        if let Some(b) = voice.blocks.iter_mut().find(|b| b.kind == "ai") {
            b.set("height", o.height as f32);
        }
        o.new = false;
        o.voice = voice.clone();
        s.st.save_custom(voice.clone());
    }
    let engine = install::installed();
    let mut parts: Vec<u64> =
        if engine { Vec::new() } else { install::step_mb().iter().map(|mb| mb * 1_000_000).collect() };
    parts.push(model.mb as u64 * 1_000_000);
    let (tx, rx) = channel();
    install::begin();
    std::thread::spawn(move || {
        let send = |st: Step| {
            let _ = tx.send(st);
            crate::exec::wake();
        };
        let result = (|| {
            if !engine {
                install::install_engine(&|n, done, total| send(Step::Engine(n, done, total)))?;
            }
            if !model.downloaded() {
                install::download_model(model, &|f| send(Step::Voice(f)))?;
            }
            anyhow::Ok(())
        })();
        send(match result {
            Ok(()) => Step::Done,
            Err(e) if e.is::<install::Stopped>() => Step::Stopped,
            Err(e) if e.is::<install::NotAVoice>() => Step::NoVoice,
            Err(e) => {
                log::warn!("AI download: {e:#}");
                Step::Failed(e.to_string())
            }
        });
    });
    let d = Download {
        id: voice.id.clone(),
        name: t_dyn(&voice.name),
        icon: voice.icon.clone(),
        voice,
        model,
        fraction: 0.0,
        what: String::new(),
        detail: String::new(),
        stopping: false,
        fresh,
        parts,
        meter: Meter::default(),
        rx,
    };
    RUNNING.with_borrow_mut(|r| *r = Some(d));
}

/// How a download ends.
enum End {
    Done,
    Stopped,
    Failed(String),
    NoVoice,
}

/// Takes in how the download is doing. Gives true when it changed.
pub fn poll(s: &mut Ui) -> bool {
    let mut end = None;
    let changed = RUNNING.with_borrow_mut(|r| {
        let Some(d) = r.as_mut() else { return false };
        let mut changed = false;
        let voice_part = d.parts.len() - 1;
        while let Ok(step) = d.rx.try_recv() {
            changed = true;
            let show = |d: &mut Download, part: usize, done: u64, total: u64| {
                if part >= d.parts.len() {
                    return;
                }
                if total > 0 {
                    d.parts[part] = total;
                }
                let all: u64 = d.parts.iter().sum();
                let done = d.parts[..part].iter().sum::<u64>() + done.min(d.parts[part]);
                d.fraction = d.fraction.max(done as f64 / all as f64);
                d.detail = d.meter.text(done, all);
            };
            match step {
                Step::Engine(n, done, total) if !d.stopping => {
                    d.what = step_text(n).into();
                    show(d, n.saturating_sub(1), done, total);
                }
                Step::Voice(f) if !d.stopping => {
                    d.what = fill(t("Getting {}…"), &[&d.name]);
                    let mb = d.model.mb as f64 * 1e6;
                    show(d, voice_part, (f as f64 * mb) as u64, 0);
                }
                Step::Engine(..) | Step::Voice(_) => {}
                Step::Done => end = Some(End::Done),
                Step::Stopped => end = Some(End::Stopped),
                Step::Failed(e) => end = Some(End::Failed(e)),
                Step::NoVoice => end = Some(End::NoVoice),
            }
        }
        changed
    });
    let Some(end) = end else { return changed };
    let Some(d) = RUNNING.with_borrow_mut(|r| r.take()) else { return true };
    if matches!(end, End::Done) {
        s.st.notify(Change::Voices);
    }
    // It would never play: away with the voice it came with.
    if matches!(end, End::NoVoice) && d.fresh {
        s.st.drop_voice(&d.id);
    }
    // An open dialog ends as it should. Without one, a note says how it went.
    let open = s.dialogs.iter().position(|x| matches!(x, Dialog::Ai(o) if o.voice.id == d.id));
    match (&end, open) {
        (End::Done, Some(i)) => {
            s.dialogs.remove(i);
            if s.st.voice(&d.id).is_some() {
                s.st.set_voice(&d.id);
            }
        }
        (End::Stopped, Some(i)) => {
            s.dialogs.remove(i);
        }
        (End::Failed(e), Some(i)) => {
            if let Dialog::Ai(o) = &mut s.dialogs[i] {
                o.failed = Some(fill(t("That did not work: {}"), &[e]));
            }
        }
        (End::NoVoice, Some(i)) => {
            if let Dialog::Ai(o) = &mut s.dialogs[i] {
                o.failed = Some(no_voice().to_string());
            }
        }
        _ => {}
    }
    match (&end, open.is_some()) {
        (End::Stopped, _) => s.toast(fill(t("Stopped downloading {}."), &[&d.name])),
        // Done in the background: the voice waits to be picked.
        (End::Done, false) if s.st.voice(&d.id).is_some() => {
            s.toast(fill(t("{} is ready. Pick it to use it."), &[&d.name]))
        }
        (End::NoVoice, false) => s.toast(fill(t("Could not get {}: {}"), &[&d.name, no_voice()])),
        (End::Failed(e), false) => {
            // A note has room for one line: the last one says most.
            let e = e.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
            s.toast(fill(t("Could not get {}: {}"), &[&d.name, e]));
        }
        _ => {}
    }
    true
}

/// While a download runs without its dialog: a small button for the bottom bar with the voice,
/// how far it is and a thin bar. A click opens the dialog again.
pub fn download_pill(s: &Ui, p: &Pal) -> Option<El> {
    if dialog_open(s) {
        return None;
    }
    RUNNING.with_borrow(|r| {
        let d = r.as_ref().filter(|d| !d.stopping)?;
        let id = d.id.clone();
        Some(
            row()
                .key("ai-pill")
                .role("button")
                .label(d.name.clone())
                .help(format!("{}\n{}", d.what, d.detail))
                .focusable(true)
                .h(40.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(14.0)
                .fill(p.card)
                .border(1.0, p.line)
                .hover_fill(p.card_hover)
                .child(s.pics.view(&d.icon, 24.0))
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text(format!("{}  {} %", d.name, (d.fraction * 100.0).floor().min(99.0)))
                                .font(ty::SMALL)
                                .color(p.text)
                                .truncate()
                                .max_w(180.0),
                        )
                        .child(
                            el().w(150.0)
                                .h(4.0)
                                .radius(2.0)
                                .fill(p.well)
                                .child(el().w_frac(d.fraction as f32).h_full().radius(2.0).fill(p.accent)),
                        ),
                )
                .on_press(move |s: &mut Ui| offer(s, &id)),
        )
    })
}

/// The dialog: what the voice needs, then how far the download is.
pub fn view(s: &Ui, _cx: &mut Cx<Ui>, p: &Pal, o: &Offer, key: &str) -> El {
    let v = &o.voice;
    let name = t_dyn(&v.name);
    let close = |s: &mut Ui| s.close_dialog();
    let running = RUNNING.with_borrow(|r| {
        r.as_ref().filter(|d| d.id == v.id).map(|d| (d.fraction, d.what.clone(), d.detail.clone(), d.stopping))
    });
    let mut body =
        col().w_full().px(24.0).pt(20.0).pb(22.0).gap(14.0).items_center().child(s.pics.view(&v.icon, 72.0)).child(
            text(fill(t("Download {}?"), &[&name])).font(ty::TITLE).color(p.text).wrap().align(rune::Align::Center),
        );
    match &running {
        None => {
            // What it takes, as a short list. A space that does not break keeps a size on one line.
            let mut facts: Vec<(&str, &str, String)> = Vec::new();
            if !install::installed() {
                let gb = format!("{}\u{a0}GB", install::engine_gb());
                facts.push(("package", t("AI engine"), fill(t("{}, once"), &[&gb])));
            }
            if let Some(model) = ai::model_of(&v.block_values()) {
                facts.push(("mic-vocal", t("Voice"), format!("{}\u{a0}MB", model.mb)));
            }
            let (on, delay) = match ai::card() {
                _ if ai::on_cpu() => (t("Processor"), t("about half a second")),
                Some(ai::Card::Amd(_)) => (t("AMD graphics card"), t("about 0.3 s")),
                _ => (t("NVIDIA graphics card"), t("about 0.3 s")),
            };
            facts.push(("cpu", t("Runs on"), on.into()));
            facts.push(("timer", t("Delay"), delay.into()));
            let mut list = col().w(320.0).gap(10.0);
            for (icon, k, value) in facts {
                list = list.child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .center_y()
                        .child(icons::line(icon, 16.0, p.dim))
                        .child(text(k.to_string()).font(ty::BODY).color(p.dim))
                        .child(el().grow(1.0))
                        .child(text(value).font(ty::LABEL).color(p.text)),
                );
            }
            body = body.child(widgets::glass(p, 16.0).padding(16.0).child(list));
            // A voice found online does not say how high it is. Your voice moves there.
            if o.new {
                let mut heights =
                    row().role("radiogroup").focus_group().padding(3.0).gap(2.0).radius(12.0).fill(p.well);
                for (i, h) in ai::HEIGHTS.iter().enumerate().skip(1) {
                    let on = o.height == i;
                    let mut b = el()
                        .key(format!("height-{i}"))
                        .role("radio")
                        .label(t_dyn(h))
                        .checked(on)
                        .focusable(true)
                        .h(34.0)
                        .px(14.0)
                        .center()
                        .radius(9.0)
                        .child(text(t_dyn(h)).font(ty::LABEL).color(if on { Color::WHITE } else { p.text }));
                    b = if on {
                        b.fill(p.accent).linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p))
                    } else {
                        b.hover_fill(p.card_hover)
                    };
                    heights = heights.child(b.on_press(move |s: &mut Ui| {
                        if let Some(Dialog::Ai(o)) = s.dialogs.last_mut() {
                            o.height = i;
                        }
                    }));
                }
                body = body.child(
                    col()
                        .gap(8.0)
                        .items_center()
                        .child(text(t("How high is the voice?").to_string()).font(ty::HEADING).color(p.text))
                        .child(heights),
                );
            }
            if let Some(f) = &o.failed {
                body = body.child(text(f.clone()).font(ty::BODY).color(p.danger).wrap().align(rune::Align::Center));
                body = body.child(
                    text(t("Check your connection and the free space, then try again.").to_string())
                        .font(ty::SMALL)
                        .color(p.dim)
                        .wrap()
                        .align(rune::Align::Center),
                );
            }
            body = body.child(
                row()
                    .w_full()
                    .gap(10.0)
                    .justify_end()
                    .mt(6.0)
                    .child(widgets::button(p, "ai-cancel", None, t("Cancel"), Kind::Normal).on_press(close))
                    .child(
                        widgets::button(
                            p,
                            "ai-go",
                            Some("download"),
                            if o.failed.is_some() { t("Try again") } else { t("Download") },
                            Kind::Primary,
                        )
                        .default_button()
                        .on_press(|s: &mut Ui| start(s)),
                    ),
            );
        }
        Some((fraction, what, detail, stopping)) => {
            body = body
                .child(
                    el().w_full().h(8.0).radius(4.0).fill(p.well).child(
                        el().w_frac(*fraction as f32)
                            .h_full()
                            .radius(4.0)
                            .fill(p.accent)
                            .linear_gradient(widgets::GRAD_ANGLE, widgets::grad(p)),
                    ),
                )
                .child(
                    text(if *stopping { t("Stopping…").to_string() } else { what.clone() })
                        .font(ty::SMALL)
                        .color(p.dim),
                )
                .child(text(if *stopping { String::new() } else { detail.clone() }).font(ty::NUMBER).color(p.dim));
            let mut stop = widgets::button(p, "ai-stop", Some("circle-stop"), t("Stop download"), Kind::Normal);
            let mut hide = widgets::button(p, "ai-hide", None, t("In the background"), Kind::Primary).default_button();
            if *stopping {
                stop = stop.opacity(0.5).disabled(true);
                hide = hide.opacity(0.5).disabled(true);
            } else {
                stop = stop.on_press(|_s: &mut Ui| {
                    install::stop();
                    RUNNING.with_borrow_mut(|r| {
                        if let Some(d) = r.as_mut() {
                            d.stopping = true;
                        }
                    });
                });
                hide = hide.on_press(close);
            }
            body = body.child(row().w_full().gap(10.0).justify_end().mt(6.0).child(stop).child(hide));
        }
    }
    // Closing only hides a download: it goes on, and the bottom bar shows it.
    widgets::dialog_frame(
        p,
        key,
        460.0,
        680.0,
        true,
        col()
            .w_full()
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .px(12.0)
                    .pt(12.0)
                    .child(widgets::icon_button(p, "ai-close", "x", t("Close")).on_press(close)),
            )
            .child(body),
        close,
    )
}
