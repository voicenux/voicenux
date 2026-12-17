//! The application: one instance, a window on demand, tray, shortcuts and the command line.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{App, AppHandle, AppSpec, Tx};

use crate::i18n::{fill, t, t_dyn};
use crate::instance::{Incoming, Reply};
use crate::state::{Change, St};
use crate::ui::{Page, Ui};
use crate::{shortcuts, tray};

pub const APP_ID: &str = "io.github.voicenux.Voicenux";

pub fn usage() -> String {
    [
        "Usage: voicenux [COMMAND]",
        "",
        "Without a command, Voicenux opens its window.",
        "",
        "Commands:",
        "  --background      Start without a window (for autostart)",
        "  voice NAME        Use a voice (see `voicenux list`)",
        "  on | off | toggle Turn the voice changer on or off",
        "  hear              Hear myself on or off",
        "  background        Background sounds on or off",
        "  mute              Mute or unmute the microphone",
        "  random            Pick a random voice",
        "  random-favorite   Pick a random favorite",
        "  next | previous   Next or previous voice",
        "  sound NAME        Play a sound from the soundboard",
        "  pause             Pause the sounds, or resume them",
        "  stop              Stop all sounds",
        "  list              List all voices",
        "  sounds            List all sounds",
        "  open PAGE         Open the window on voices, soundboard, voicelab, settings or advanced",
        "  --version         Show the version",
    ]
    .join("\n")
}

/// What the app adds to the window's state: the tray, the focus a command asks for, and
/// whether the window shows, for the meters.
#[derive(Default)]
pub struct AppParts {
    pub tray: Option<tray::Handle>,
    /// An element to focus once it shows.
    pub focus: Option<String>,
    pub visible: Arc<AtomicBool>,
    pub headless: bool,
}

/// Runs a named action from a shortcut, the tray, a key or the command line. `note` says what
/// happened in a short note.
pub fn run(s: &mut Ui, id: &str, note: bool) {
    let st = s.st.clone();
    let say = |s: &mut Ui, text: &str| {
        if note {
            s.toast(text.to_string());
        }
    };
    match id {
        "voice-toggle" => {
            let on = !st.config.borrow().voice_on;
            st.set_voice_on(on);
            say(s, if on { t("Voice changer on") } else { t("Voice changer off") });
        }
        "hear-toggle" => {
            let on = !st.config.borrow().hear_myself;
            st.set_hear_myself(on);
            say(s, if on { t("Hear myself on") } else { t("Hear myself off") });
        }
        "background-toggle" => {
            let on = !st.config.borrow().background;
            st.set_background(on);
            say(s, if on { t("Background on") } else { t("Background off") });
        }
        "mute-toggle" => {
            st.set_muted(!st.muted.get());
            say(s, if st.muted.get() { t("Microphone muted") } else { t("Microphone on") });
        }
        "random-voice" => {
            if st.random_voice(false) {
                voice_note(s);
            }
        }
        "random-favorite" => {
            if st.random_voice(true) {
                voice_note(s);
            } else {
                say(s, t("Star two voices or more first"));
            }
        }
        "next-voice" => {
            if st.step_voice(true) {
                voice_note(s);
            }
        }
        "previous-voice" => {
            if st.step_voice(false) {
                voice_note(s);
            }
        }
        "pause-sounds" => st.pause_sounds(!st.sounds_paused()),
        "stop-sounds" => st.stop_sounds(),
        other => {
            if let Some(v) = other.strip_prefix("voice:") {
                if st.set_voice(v) {
                    voice_note(s);
                }
            } else if let Some(snd) = other.strip_prefix("sound:") {
                st.play_sound(snd);
            }
        }
    }
}

/// The voice changed without a click: a sound in the headphones, and a note, or a desktop
/// notification while the window is away.
fn voice_note(s: &mut Ui) {
    s.st.voice_cue();
    let name = t_dyn(&s.st.current().name);
    let text = fill(t("Voice: {}"), &[&name]);
    if s.visible {
        s.toast(text);
    } else {
        rune_notify::post(&rune_notify::Notification::new("voice", "Voicenux").body(text));
    }
}

/// Something changed in the state: the tray follows, and so do the window's looks.
pub fn changed(s: &mut Ui, c: &Change, tx: &mut Tx) {
    if matches!(
        c,
        Change::Toggles
            | Change::Voice
            | Change::Favorites
            | Change::Voices
            | Change::VoiceEdited(_)
            | Change::Settings
    ) && let Some(h) = &s.app.tray
    {
        tray::update(h, snapshot(&s.st));
    }
    if matches!(c, Change::Settings) {
        apply_appearance(s, tx);
    }
    if let Some(key) = s.app.focus.take() {
        tx.focus_when_shown(key, true);
    }
}

fn apply_appearance(s: &Ui, tx: &mut Tx) {
    let scheme = match s.st.config.borrow().appearance.as_str() {
        "light" => rune::ColorScheme::Light,
        "dark" => rune::ColorScheme::Dark,
        _ => rune::ColorScheme::System,
    };
    tx.set_color_scheme(scheme);
}

/// What the tray shows.
fn snapshot(st: &St) -> tray::Snapshot {
    let c = st.config.borrow();
    let voices = st.voices.borrow();
    tray::Snapshot {
        voice_on: c.voice_on,
        hear: c.hear_myself,
        muted: st.muted.get(),
        background: c.background,
        voice: voices.iter().find(|v| v.id == c.voice).map(|v| t_dyn(&v.name)).unwrap_or_default(),
        favorites: c
            .favorites
            .iter()
            .filter_map(|f| voices.iter().find(|v| &v.id == f))
            .map(|v| {
                (v.id.clone(), t_dyn(&v.name), crate::res::picture(&v.icon).map(<[u8]>::to_vec).unwrap_or_default())
            })
            .collect(),
        mono: c.tray_plain,
    }
}

/// Saves what has to survive, and quits.
pub fn quit(s: &mut Ui, tx: &mut Tx) {
    save(s);
    tx.quit();
}

fn save(s: &mut Ui) {
    if let Some((w, h, max)) = s.geometry {
        let mut c = s.st.config.borrow_mut();
        if !max && w > 0.0 && h > 0.0 {
            c.width = w.round() as i32;
            c.height = h.round() as i32;
        }
        c.maximized = max;
    }
    s.st.save_now();
}

/// A command from the command line, of this start or a later one.
pub fn command(s: &mut Ui, args: &[String], token: Option<String>) -> Reply {
    let st = s.st.clone();
    let arg = |i: usize| args.get(i).map(String::as_str);
    let show = |s: &mut Ui| {
        if let (Some(h), Some(tk)) = (&s.handle, &token) {
            h.activate(tk.clone());
        }
        s.present();
    };
    match arg(0) {
        None => show(s),
        Some("--background") => {}
        Some("open") => {
            show(s);
            let page = arg(1).unwrap_or("voices");
            match Page::from_id(page) {
                Some(p) => s.goto(p),
                None => return Reply::error(2, format!("No page called \"{page}\".\n")),
            }
        }
        Some("on") => st.set_voice_on(true),
        Some("off") => st.set_voice_on(false),
        Some("toggle") => run(s, "voice-toggle", true),
        Some("hear") => run(s, "hear-toggle", true),
        Some("background") => run(s, "background-toggle", true),
        Some("mute") => run(s, "mute-toggle", true),
        Some("random") => run(s, "random-voice", true),
        Some("random-favorite") => run(s, "random-favorite", true),
        Some("next") => run(s, "next-voice", true),
        Some("previous") => run(s, "previous-voice", true),
        Some("pause") => run(s, "pause-sounds", true),
        Some("stop") => run(s, "stop-sounds", true),
        Some("voice") => {
            let name = args[1..].join(" ").to_lowercase();
            let found = st
                .voices
                .borrow()
                .iter()
                .find(|v| v.id == name || v.name.to_lowercase() == name || t_dyn(&v.name).to_lowercase() == name)
                .map(|v| v.id.clone());
            match found {
                Some(id) => run(s, &format!("voice:{id}"), true),
                None => return Reply::error(1, format!("No voice called \"{name}\". See `voicenux list`.\n")),
            }
        }
        Some("sound") => {
            let name = args[1..].join(" ").to_lowercase();
            let found = st
                .library
                .borrow()
                .sound
                .iter()
                .find(|x| x.id == name || x.name.to_lowercase() == name || t_dyn(&x.name).to_lowercase() == name)
                .map(|x| x.id.clone());
            match found {
                Some(id) => st.play_sound(&id),
                None => return Reply::error(1, format!("No sound called \"{name}\". See `voicenux sounds`.\n")),
            }
        }
        Some("--dialog") => {
            show(s);
            if !open_dialog(s, arg(1).unwrap_or("")) {
                return Reply::error(2, "");
            }
        }
        Some(other) => return Reply::error(2, format!("Unknown command \"{other}\".\n\n{}\n", usage())),
    }
    Reply::default()
}

/// For screenshots: opens a dialog, "keys", "about", "discord", "trim:SOUND" or "stack:SOUND", searches
/// MyInstants with "find:WORDS" or Hugging Face with "find-voices:WORDS", shows the tips of a
/// page from one on, like "tour:voices:2", or the welcome dialog at a step, like "welcome:5".
pub fn open_dialog(s: &mut Ui, what: &str) -> bool {
    use crate::ui::dialogs::Dialog;
    match what {
        "keys" => s.open_dialog(Dialog::Help),
        "about" => s.open_dialog(Dialog::About),
        "discord" => s.open_dialog(Dialog::Discord),
        other if other.starts_with("trim:") => crate::ui::trim::open(s, &other[5..]),
        other if other.starts_with("stack:") => {
            s.goto(Page::Soundboard);
            crate::ui::stack::open(s, &other[6..]);
        }
        other if other.starts_with("find:") => {
            s.goto(Page::Soundboard);
            crate::ui::soundboard::find_online(s, &other[5..]);
        }
        other if other.starts_with("find-voices:") => {
            s.goto(Page::Voices);
            crate::ui::find_voices::open(s, &other[12..]);
        }
        other if other.starts_with("tour:") => {
            let mut parts = other[5..].split(':');
            let page = Page::from_id(parts.next().unwrap_or("voices")).unwrap_or(Page::Voices);
            let from = parts.next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).max(1) - 1;
            s.goto(page);
            crate::ui::tour::show_from(s, page, from);
        }
        other if other.starts_with("welcome") => {
            let step = other.strip_prefix("welcome:").and_then(|n| n.parse::<u32>().ok()).unwrap_or(1);
            s.dialogs.retain(|d| !matches!(d, Dialog::Welcome(_)));
            s.open_dialog(Dialog::Welcome(crate::ui::onboarding::Welcome::new(step.max(1) - 1)));
        }
        _ => return false,
    }
    true
}

/// A named state for a screenshot.
type Scene = (&'static str, fn(&mut Ui));

/// Scenes for screenshots with Rune's `--snap`: `voicenux --snap out.png --scene soundboard`.
const SCENES: &[Scene] = &[
    ("voices", |s| s.goto(Page::Voices)),
    ("soundboard", |s| s.goto(Page::Soundboard)),
    ("voicelab", |s| s.goto(Page::Voicelab)),
    ("settings", |s| s.goto(Page::Settings)),
    ("advanced", |s| s.goto(Page::Advanced)),
    ("keys", |s| {
        open_dialog(s, "keys");
    }),
    ("about", |s| {
        open_dialog(s, "about");
    }),
    ("discord", |s| {
        open_dialog(s, "discord");
    }),
    ("welcome", |s| {
        open_dialog(s, "welcome:1");
    }),
    ("stack", |s| {
        // The first stack on the soundboard.
        let first = s.st.library.borrow().sound.iter().find(|x| x.is_stack()).map(|x| x.id.clone());
        if let Some(id) = first {
            open_dialog(s, &format!("stack:{id}"));
        }
    }),
    ("tips", |s| {
        open_dialog(s, "tour:soundboard:2");
    }),
    ("ask", |s| {
        // The OpenDeck plugin asks to control Voicenux, as on its first start.
        let file = "/home/me/.config/opendeck/plugins/de.felitendo.voicenux.sdPlugin/bin/x86_64-unknown-linux-gnu/voicenux-plugin";
        let name = fill(t("{} Plugin"), &["Voicenux"]);
        let peer = crate::api::Peer { key: file.into(), name, file: file.into() };
        s.open_dialog(crate::ui::dialogs::Dialog::ApiAsk(peer));
    }),
];

/// Rune's own flags, for screenshots and tests: they start a window of their own, without the
/// running Voicenux.
pub fn is_tooling(args: &[String]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--snap" | "--tree" | "--script" | "--trace" | "--strip" | "--video" | "--list-scenes" | "--html"
        )
    })
}

/// Starts the app: the window, or only the tray with `--background`.
pub fn start(args: Vec<String>) -> i32 {
    let tooling = is_tooling(&args);
    if !tooling && let Some(code) = crate::instance::forward(&args) {
        return code;
    }
    let _ = rune_notify::register(&rune_notify::Identity::new(APP_ID, "Voicenux"));
    let (w, h, maximized) = {
        let c = crate::config::Config::load();
        (c.width.max(980) as f32, c.height.max(620) as f32, c.maximized)
    };
    let mut spec = AppSpec::new("Voicenux", (w, h), || Ui::new(None), crate::ui::view);
    spec.min_size = Some((980.0, 620.0));
    spec.scenes = SCENES;
    spec.poll = Some(crate::ui::poll);
    spec.on_key = Some(crate::ui::on_key);
    spec.setup = Some(|s: &mut Ui, w: rune::Waker| s.pics.set_waker(w));
    // Commands like `voicenux toggle` on the first start need no window, like `--background`.
    let background = !tooling && args.first().is_some_and(|a| !matches!(a.as_str(), "open" | "--dialog"));
    let mut app = App::new(spec).app_id(APP_ID).maximized(maximized).keep_running();
    if background {
        app = app.windowless();
    }
    app = app
        .on_close(|s: &mut Ui, tx: &mut Tx| {
            save(s);
            if !s.st.runs_in_tray() {
                quit(s, tx);
            }
        })
        .on_quit(|s: &mut Ui, _tx: &mut Tx| {
            save(s);
            s.st.empty_trash();
            crate::instance::release();
        })
        .on_visibility(|s: &mut Ui, visible: bool, _tx: &mut Tx| {
            s.visible = visible;
            s.app.visible.store(visible, Ordering::Relaxed);
        })
        .on_window_geometry(|s: &mut Ui, g: rune::WindowGeometry, _tx: &mut Tx| {
            let scale = g.scale_factor.max(0.5) as f32;
            s.geometry = Some((g.physical_size.0 as f32 / scale, g.physical_size.1 as f32 / scale, g.maximized));
            false
        });
    if tooling {
        app = app.args(args.clone());
    } else {
        app = app.args(Vec::new());
    }
    let handle = app.handle();
    let first_args = args.clone();
    app = app.init(move || {
        let h = handle.clone();
        crate::exec::set_waker(Arc::new(move || h.wake()));
        let mut s = Ui::new(Some(handle.clone()));
        s.app.headless = tooling;
        s.app.visible.store(!background, Ordering::Relaxed);
        s.visible = !background;
        setup(&mut s, handle.clone(), tooling);
        if !tooling {
            let reply = command(&mut s, &first_args, None);
            if reply.code != 0 {
                eprint!("{}", reply.err);
            }
        }
        s
    });
    app.run();
    0
}

/// Starts what runs beside the window: the API, the tray, shortcuts, meters and the socket for
/// later starts.
fn setup(s: &mut Ui, handle: AppHandle<Ui>, headless: bool) {
    let st = s.st.clone();
    crate::ui::bottombar::start_meters(st.engine.meters.clone(), s.meters.clone(), s.app.visible.clone());
    if headless {
        return;
    }
    crate::api::start(&st);
    // The starter sounds, on the first start that is online.
    st.fetch_starters();

    // Tray.
    let (tx, rx) = async_channel::unbounded();
    s.app.tray = tray::spawn(tx, snapshot(&st));
    st.tray.set(s.app.tray.is_some());
    let h = handle.clone();
    crate::exec::spawn(async move {
        while let Ok(cmd) = rx.recv().await {
            h.update(move |s: &mut Ui, tx: &mut Tx| match cmd {
                tray::Cmd::Show => s.present(),
                tray::Cmd::Action(a) => run(s, a, false),
                tray::Cmd::Voice(v) => run(s, &format!("voice:{v}"), false),
                tray::Cmd::Quit => quit(s, tx),
            });
        }
    });

    // Shortcuts.
    let h = handle.clone();
    let runner: std::rc::Rc<dyn Fn(&str)> = std::rc::Rc::new(move |id: &str| {
        let id = id.to_string();
        h.update(move |s: &mut Ui, _tx: &mut Tx| run(s, &id, false));
    });
    shortcuts::start(&st, &st.keys, runner);

    // Later starts hand their commands over.
    let h = handle.clone();
    if let Err(e) = crate::instance::listen(move |inc: Incoming| {
        let Incoming { args, token, reply } = inc;
        h.update(move |s: &mut Ui, _tx: &mut Tx| {
            let r = command(s, &args, token);
            let _ = reply.send(r);
        });
    }) {
        log::warn!("no socket for later starts: {e}");
    }

    // Logging out sends SIGTERM: save and leave like a normal quit.
    let h = handle;
    std::thread::spawn(move || {
        if wait_for_signal() {
            h.update(|s: &mut Ui, tx: &mut Tx| quit(s, tx));
        }
    });
}

/// Waits for SIGTERM or SIGINT. False when they can not be caught.
fn wait_for_signal() -> bool {
    // A pipe the handler writes to; this thread reads it.
    static PIPE: std::sync::OnceLock<(i32, i32)> = std::sync::OnceLock::new();
    extern "C" fn on_signal(_: libc::c_int) {
        if let Some((_, w)) = PIPE.get() {
            let b = 1u8;
            // SAFETY: write(2) is async-signal-safe; the pipe lives as long as the process.
            unsafe { libc::write(*w, (&b as *const u8).cast(), 1) };
        }
    }
    let mut fds = [0i32; 2];
    // SAFETY: a plain pipe(2) call into a two-int buffer.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return false;
    }
    let _ = PIPE.set((fds[0], fds[1]));
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only writes a byte to the pipe.
    unsafe {
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
    }
    let mut b = 0u8;
    // SAFETY: reading one byte into a local.
    unsafe { libc::read(fds[0], (&mut b as *mut u8).cast(), 1) > 0 }
}

/// Whether Voicenux runs as a Flatpak.
pub fn sandboxed() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
}

/// Starts Voicenux with the computer or not: the autostart entry and the setting. From Settings
/// and the welcome dialog.
pub fn set_autostart(st: &St, on: bool) {
    if sandboxed() {
        // A Flatpak can not reach the autostart folder: the desktop does it, and may say no.
        let st = st.clone();
        crate::exec::spawn(async move {
            let answer = async {
                ashpd::desktop::background::Background::request()
                    .reason(t("Start Voicenux with the computer"))
                    .auto_start(on)
                    .command(["voicenux", "--background"])
                    .send()
                    .await?
                    .response()
            }
            .await;
            let on = match answer {
                Ok(a) => on && a.auto_start(),
                Err(e) => {
                    log::error!("autostart: {e}");
                    false
                }
            };
            st.update(|c| c.autostart = on);
        });
        return;
    }
    if let Err(e) = write_autostart(on) {
        log::error!("autostart: {e}");
        st.update(|c| c.autostart = false);
        return;
    }
    st.update(|c| c.autostart = on);
}

/// Writes or removes the autostart entry.
fn write_autostart(on: bool) -> std::io::Result<()> {
    let dir = dirs::config_dir().unwrap_or_default().join("autostart");
    let path = dir.join(format!("{APP_ID}.desktop"));
    if !on {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    // An AppImage runs from a folder that goes away when it quits: start the AppImage itself.
    let exe = std::env::var_os("APPIMAGE").map(std::path::PathBuf::from).or_else(|| std::env::current_exe().ok());
    let exec = match &exe {
        Some(p) if !p.starts_with("/usr") => quote_exec(&p.display().to_string()),
        _ => "voicenux".to_string(),
    };
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        path,
        format!(
            "[Desktop Entry]\nType=Application\nName=Voicenux\nComment={}\nExec={exec} --background\nIcon={APP_ID}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
            t("Voice changer for Linux")
        ),
    )
}

/// Quotes a path for a desktop file's Exec line when it has spaces or special characters.
fn quote_exec(s: &str) -> String {
    if !s.contains([' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(', ')', '`'])
    {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if matches!(c, '\\' | '"' | '`' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}
